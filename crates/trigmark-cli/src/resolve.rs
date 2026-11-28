use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::time::Duration;

use trigmark_apply::{add_ignored, execute, pending_prune, HyprlandCheck, Roots};
use trigmark_core::{prepare, Action, PlanView, Prepared, RelPath};
use trigmark_source::{load_resolve_inputs, read_ignored, ScanPaths};

use crate::diff::live_path;
use crate::environment::utc_timestamp;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Confirm,
    Yes,
    DryRun,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolveArgs {
    pub paths: Vec<String>,
    pub action: Action,
    pub mode: Mode,
}

const USAGE: &str =
    "usage: trigmark resolve <path>... --keep | --upstream | --merge [--yes | --dry-run]";

pub fn parse(args: &[String]) -> Result<ResolveArgs, String> {
    let mut paths = Vec::new();
    let mut action = None;
    let mut mode = Mode::Confirm;
    for arg in args {
        let chosen = match arg.as_str() {
            "--keep" => Some(Action::KeepMine),
            "--upstream" => Some(Action::TakeUpstream),
            "--merge" => Some(Action::Merge),
            _ => None,
        };
        if let Some(next) = chosen {
            if action.is_some_and(|current| current != next) {
                return Err(format!(
                    "choose one of --keep, --upstream and --merge; {USAGE}"
                ));
            }
            action = Some(next);
            continue;
        }
        let next_mode = match arg.as_str() {
            "--yes" | "-y" => Some(Mode::Yes),
            "--dry-run" => Some(Mode::DryRun),
            _ => None,
        };
        if let Some(next) = next_mode {
            if mode != Mode::Confirm && mode != next {
                return Err(format!("--yes and --dry-run cannot be combined; {USAGE}"));
            }
            mode = next;
            continue;
        }
        if arg.starts_with('-') {
            return Err(format!("unexpected argument '{arg}'; {USAGE}"));
        }
        if !paths.contains(arg) {
            paths.push(arg.clone());
        }
    }
    if paths.is_empty() {
        return Err(USAGE.to_string());
    }
    let Some(action) = action else {
        return Err(format!("choose --keep, --upstream or --merge; {USAGE}"));
    };
    Ok(ResolveArgs {
        paths,
        action,
        mode,
    })
}

pub struct Environment<'a> {
    pub paths: &'a ScanPaths,
    pub roots: &'a Roots,
    pub state_display: &'a str,
    pub checker: &'a dyn HyprlandCheck,
}

pub fn roots_for(paths: &ScanPaths, runtime: PathBuf) -> Roots {
    Roots {
        live: paths.source.home.clone(),
        state: paths.resolve.state.clone(),
        omarchy_lock: runtime.join("omarchy-update.lock"),
        pacman_lock: trigmark_source::system_path("/var/lib/pacman/db.lck"),
    }
}

fn say(writer: &mut dyn Write, text: &str) -> Result<(), String> {
    writer
        .write_all(text.as_bytes())
        .and_then(|()| writer.flush())
        .map_err(|error| error.to_string())
}

fn confirmed(input: &mut dyn BufRead, interactive: bool) -> bool {
    let mut line = String::new();
    interactive && input.read_line(&mut line).is_ok() && matches!(line.trim(), "y" | "Y" | "yes")
}

fn prepare_for(
    env: &Environment<'_>,
    args: &ResolveArgs,
    elapsed: Duration,
    err: &mut dyn Write,
) -> Result<(Prepared, String), String> {
    let mut targets: Vec<RelPath> = Vec::new();
    for given in &args.paths {
        targets.push(live_path(env.paths, given)?);
    }
    let registry = crate::scan::registry(env.paths)?;
    let loaded = load_resolve_inputs(
        &registry,
        env.paths,
        &read_ignored(&env.paths.resolve.state),
        &targets,
    )
    .map_err(|error| error.to_string())?;
    if !loaded.unknown.is_empty() {
        for path in &loaded.unknown {
            say(err, &format!("trigmark: unknown tracked path '{path}'\n"))?;
        }
        return Err("nothing was written".to_string());
    }
    let id = format!("resolve-{}", elapsed.as_millis());
    let prune = pending_prune(&env.roots.state).map_err(|error| error.to_string())?;
    let prune_refs: Vec<&str> = prune.iter().map(String::as_str).collect();
    let prepared = prepare(
        args.action,
        &loaded.inputs,
        &id,
        &utc_timestamp(elapsed.as_secs()),
        &loaded.package_version,
        &prune_refs,
    )
    .map_err(|error| error.to_string())?;
    for skip in &prepared.skipped {
        say(
            err,
            &format!("skipped {}: {}\n", skip.path, skip.reason.label()),
        )?;
    }
    Ok((prepared, id))
}

pub fn run(
    env: &Environment<'_>,
    args: &ResolveArgs,
    elapsed: Duration,
    interactive: bool,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, String> {
    let (prepared, id) = prepare_for(env, args, elapsed, err)?;
    let Some(plan) = prepared.plan.as_ref() else {
        crate::environment::report_update_lock(env.roots, err)?;
        return Err("nothing to do".to_string());
    };
    let view = PlanView::build(plan, env.state_display, &prepared.contents);
    match args.mode {
        Mode::DryRun => {
            say(out, &view.render_text())?;
            return Ok(0);
        }
        Mode::Confirm => {
            say(out, &view.render_body())?;
            say(out, "\nApply this plan? [y/N] ")?;
            if !confirmed(input, interactive) {
                say(out, "Nothing was written.\n")?;
                if !interactive {
                    say(
                        err,
                        "trigmark: not a terminal, so nothing was written; pass --yes to apply\n",
                    )?;
                }
                return Ok(0);
            }
        }
        Mode::Yes => say(out, &view.render_body())?,
    }
    let done = execute(env.roots, &env.paths.resolve.share, &prepared, env.checker)
        .map_err(|error| error.describe())?;
    say(
        out,
        &format!(
            "\nApplied {} file(s) as transaction {id}; {} reviewed base(s) recorded.\n",
            done.checked.report.applied.len(),
            done.recorded.len()
        ),
    )?;
    for failed in &done.unrecorded {
        say(
            err,
            &format!("trigmark: could not record the reviewed base for {failed}\n"),
        )?;
    }
    if let Some(alert) = done.checked.followup.alert() {
        say(err, &format!("{alert}\n"))?;
    }
    Ok(0)
}

pub struct LiveResolver {
    paths: ScanPaths,
    roots: Roots,
    checker: Box<dyn HyprlandCheck>,
    registry: trigmark_core::Registry,
}

impl LiveResolver {
    pub fn new(
        paths: ScanPaths,
        roots: Roots,
        checker: Box<dyn HyprlandCheck>,
        registry: trigmark_core::Registry,
    ) -> Self {
        Self {
            paths,
            roots,
            checker,
            registry,
        }
    }
    fn proposal(
        &self,
        prepared: Prepared,
        id: String,
        package_version: String,
    ) -> trigmark_tui::Proposal {
        let skipped = prepared
            .skipped
            .iter()
            .map(|skip| format!("{} {}", skip.path, skip.reason.label()))
            .collect();
        let state = self.roots.state.display().to_string();
        let view = match prepared.plan.as_ref() {
            Some(plan) => PlanView::build(plan, &state, &prepared.contents),
            None => PlanView {
                id,
                time: String::new(),
                package_version,
                files: Vec::new(),
                prune: Vec::new(),
            },
        };
        trigmark_tui::Proposal {
            prepared,
            view,
            skipped,
        }
    }
}

fn now_millis() -> Duration {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
}

impl trigmark_tui::Resolver for LiveResolver {
    fn propose(
        &mut self,
        action: Action,
        paths: &[String],
    ) -> Result<trigmark_tui::Proposal, String> {
        let mut targets: Vec<RelPath> = Vec::new();
        for given in paths {
            targets.push(live_path(&self.paths, given)?);
        }
        let loaded = load_resolve_inputs(
            &self.registry,
            &self.paths,
            &read_ignored(&self.paths.resolve.state),
            &targets,
        )
        .map_err(|error| error.to_string())?;
        if let Some(path) = loaded.unknown.first() {
            return Err(format!("unknown tracked path '{path}'"));
        }
        let elapsed = now_millis();
        let id = format!("resolve-{}", elapsed.as_millis());
        let prune = pending_prune(&self.roots.state).map_err(|error| error.to_string())?;
        let prune_refs: Vec<&str> = prune.iter().map(String::as_str).collect();
        let prepared = prepare(
            action,
            &loaded.inputs,
            &id,
            &utc_timestamp(elapsed.as_secs()),
            &loaded.package_version,
            &prune_refs,
        )
        .map_err(|error| error.to_string())?;
        Ok(self.proposal(prepared, id, loaded.package_version))
    }

    fn propose_result(
        &mut self,
        file: &trigmark_tui::EditedFile,
    ) -> Result<trigmark_tui::Proposal, String> {
        let target = live_path(&self.paths, &file.path)?;
        let loaded = load_resolve_inputs(
            &self.registry,
            &self.paths,
            &read_ignored(&self.paths.resolve.state),
            &[target],
        )
        .map_err(|error| error.to_string())?;
        let input = loaded
            .inputs
            .first()
            .ok_or_else(|| format!("unknown tracked path '{}'", file.path))?;
        if input.ours != file.before || input.theirs != file.template {
            return Err("File or template changed since this diff was opened. Rescan and review it again. Nothing was written.".to_string());
        }
        let elapsed = now_millis();
        let id = format!("resolve-{}", elapsed.as_millis());
        let prune = pending_prune(&self.roots.state).map_err(|error| error.to_string())?;
        let refs: Vec<&str> = prune.iter().map(String::as_str).collect();
        let prepared = trigmark_core::prepare_result(
            input,
            &file.result,
            &id,
            &utc_timestamp(elapsed.as_secs()),
            &loaded.package_version,
            &refs,
        )
        .map_err(|error| error.to_string())?;
        Ok(self.proposal(prepared, id, loaded.package_version))
    }

    fn ignore(&mut self, paths: &[String]) -> Result<String, String> {
        let mut targets: Vec<RelPath> = Vec::new();
        for given in paths {
            targets.push(live_path(&self.paths, given)?);
        }
        let loaded = load_resolve_inputs(
            &self.registry,
            &self.paths,
            &read_ignored(&self.paths.resolve.state),
            &targets,
        )
        .map_err(|error| error.to_string())?;
        if let Some(path) = loaded.unknown.first() {
            return Err(format!("unknown tracked path '{path}'"));
        }
        let added =
            add_ignored(&self.paths.resolve.state, &targets).map_err(|error| error.to_string())?;
        Ok(format!(
            "Ignored {added} file(s). They are left out of the list; remove the line from the ignored file in Trigmark's state folder to bring one back."
        ))
    }

    fn apply(&mut self, proposal: &trigmark_tui::Proposal) -> Result<String, String> {
        let done = execute(
            &self.roots,
            &self.paths.resolve.share,
            &proposal.prepared,
            self.checker.as_ref(),
        )
        .map_err(|error| {
            let label = if error.applied.is_empty() {
                "NOT APPLIED"
            } else {
                "PARTLY APPLIED"
            };
            let mut message = format!("{label}: {}", error.describe());
            if !error.applied.is_empty() {
                message.push_str(&format!(" Changed files: {}.", error.applied.join(", ")));
            }
            if let Some(diagnostic) =
                trigmark_apply::update_lock_diagnostic(&self.roots.omarchy_lock)
            {
                message.push(' ');
                message.push_str(&diagnostic);
            }
            message
        })?;
        let mut message = format!(
            "Applied {} file(s) as transaction {}; {} reviewed base(s) recorded.",
            done.checked.report.applied.len(),
            proposal.view.id,
            done.recorded.len()
        );
        if !done.unrecorded.is_empty() {
            message.push_str(&format!(
                " Could not record: {}.",
                done.unrecorded.join(", ")
            ));
        }
        if let Some(alert) = done.checked.followup.alert() {
            message.push(' ');
            message.push_str(&alert.replace('\n', " "));
        }
        if let Some(diagnostic) = trigmark_apply::update_lock_diagnostic(&self.roots.omarchy_lock) {
            message.push(' ');
            message.push_str(&diagnostic);
        }
        Ok(message)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;

    use flate2::write::GzEncoder;
    use flate2::Compression;
    use sha2::{Digest, Sha256};
    use trigmark_apply::{HyprlandStatus, Roots};
    use trigmark_fixtures::{hash_tree, MaterializedRoot, RootBuilder};
    use trigmark_source::{ReadPaths, ResolvePaths, SourcePaths};

    use super::*;

    pub(crate) fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|item| item.to_string()).collect()
    }

    pub(crate) fn sha(text: &str) -> String {
        Sha256::digest(text.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    pub(crate) fn world(files: &[(&str, &str, Option<&str>, Option<&str>)]) -> MaterializedRoot {
        let mut builder = RootBuilder::new();
        for keep in [
            "state/.keep",
            "runtime/.keep",
            "home/.local/share/.keep",
            "home/.local/state/.keep",
        ] {
            builder.file(keep, b"").unwrap();
        }
        let mut listed = String::from("%FILES%\nusr/share/omarchy/config/\n");
        let mut mtree = String::from("#mtree\n/set type=file uid=0 gid=0 mode=644\n");
        for (rel, theirs, ours, base) in files {
            listed.push_str(&format!("usr/share/omarchy/config/{rel}\n"));
            mtree.push_str(&format!(
                "./usr/share/omarchy/config/{rel} time=1.0 size=1 sha256digest={}\n",
                sha(theirs)
            ));
            builder
                .file(format!("usr/share/omarchy/config/{rel}"), theirs)
                .unwrap();
            if let Some(ours) = ours {
                builder.file(format!("home/.config/{rel}"), ours).unwrap();
            }
            if let Some(base) = base {
                builder
                    .file(
                        format!("home/.local/share/trigmark/bases/config/{rel}"),
                        base,
                    )
                    .unwrap();
            }
        }
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(mtree.as_bytes()).unwrap();
        let dir = "var/lib/pacman/local/omarchy-settings-4.5.0-3";
        builder
            .file(
                format!("{dir}/desc"),
                "%NAME%\nomarchy-settings\n\n%VERSION%\n4.5.0-3\n",
            )
            .unwrap()
            .file(format!("{dir}/files"), listed)
            .unwrap()
            .file(format!("{dir}/mtree"), encoder.finish().unwrap())
            .unwrap();
        builder.materialize().unwrap()
    }

    pub(crate) fn scan_paths(root: &MaterializedRoot) -> ScanPaths {
        let base = root.path().to_path_buf();
        ScanPaths {
            user_config: base.join("home/.config/trigmark/config.toml"),
            source: SourcePaths::new(
                ReadPaths::new(&base, base.join("usr/share/omarchy")),
                base.join("home"),
                base.join("skel"),
            ),
            resolve: ResolvePaths {
                share: base.join("home/.local/share/trigmark"),
                state: base.join("state"),
                snapshots: base.join("snap"),
                cache: base.join("cache"),
                log: base.join("log"),
            },
        }
    }

    pub(crate) struct Checker(pub(crate) HyprlandStatus);

    impl HyprlandCheck for Checker {
        fn config_errors(&self) -> HyprlandStatus {
            self.0.clone()
        }
    }

    pub(crate) struct Run {
        pub(crate) result: Result<u8, String>,
        pub(crate) out: String,
        pub(crate) err: String,
    }

    pub(crate) fn go(
        root: &MaterializedRoot,
        list: &[&str],
        interactive: bool,
        typed: &str,
        checker: &Checker,
    ) -> Run {
        go_at(root, list, interactive, typed, checker, 1_800_000_000_123)
    }

    pub(crate) fn go_at(
        root: &MaterializedRoot,
        list: &[&str],
        interactive: bool,
        typed: &str,
        checker: &Checker,
        millis: u64,
    ) -> Run {
        let paths = scan_paths(root);
        let roots: Roots = roots_for(&paths, root.path().join("runtime"));
        let env = Environment {
            paths: &paths,
            roots: &roots,
            state_display: "STATE",
            checker,
        };
        let parsed = parse(&args(list)).unwrap();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let result = run(
            &env,
            &parsed,
            Duration::from_millis(millis),
            interactive,
            &mut typed.as_bytes(),
            &mut out,
            &mut err,
        );
        Run {
            result,
            out: String::from_utf8(out).unwrap(),
            err: String::from_utf8(err).unwrap(),
        }
    }

    pub(crate) fn clean() -> Checker {
        Checker(HyprlandStatus::Clean)
    }

    pub(crate) fn read(root: &MaterializedRoot, rel: &str) -> String {
        fs::read_to_string(root.path().join(rel)).unwrap()
    }

    pub(crate) fn transactions(root: &MaterializedRoot) -> usize {
        fs::read_dir(root.path().join("state/backups"))
            .map(|dir| dir.count())
            .unwrap_or(0)
    }

    #[test]
    fn the_command_line_names_paths_one_action_and_at_most_one_mode() {
        let parsed = parse(&args(&[".config/a", ".config/b", "--keep", "--yes"])).unwrap();
        assert_eq!(parsed.paths, [".config/a", ".config/b"]);
        assert_eq!(parsed.action, Action::KeepMine);
        assert_eq!(parsed.mode, Mode::Yes);
        assert_eq!(
            parse(&args(&["a", "--upstream", "-y", "--yes"]))
                .unwrap()
                .mode,
            Mode::Yes
        );
        assert_eq!(
            parse(&args(&["a", "--merge", "--dry-run"])).unwrap().mode,
            Mode::DryRun
        );
        assert_eq!(parse(&args(&["a", "a", "--merge"])).unwrap().paths, ["a"]);
        assert_eq!(parse(&args(&["a", "--merge"])).unwrap().mode, Mode::Confirm);
        for invalid in [
            vec![],
            vec!["--keep"],
            vec!["a"],
            vec!["a", "--keep", "--upstream"],
            vec!["a", "--keep", "--yes", "--dry-run"],
            vec!["a", "--keep", "--dry-run", "--yes"],
            vec!["a", "--keep", "--bogus"],
        ] {
            assert!(parse(&args(&invalid)).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn a_dry_run_prints_the_plan_and_writes_nothing() {
        let root = world(&[("hypr/a.lua", "new\n", Some("mine\n"), Some("old\n"))]);
        let before = hash_tree(root.path()).unwrap();
        let ran = go(
            &root,
            &[".config/hypr/a.lua", "--upstream", "--dry-run"],
            false,
            "",
            &clean(),
        );
        assert_eq!(ran.result, Ok(0));
        assert!(
            ran.out
                .contains("take upstream  .config/hypr/a.lua  (+1 -1)"),
            "{}",
            ran.out
        );
        assert!(
            ran.out
                .contains("backup  STATE/backups/resolve-1800000000123/.config/hypr/a.lua"),
            "{}",
            ran.out
        );
        assert!(ran.out.contains("package 4.5.0-3\n"), "{}", ran.out);
        assert!(
            ran.out.ends_with("Dry run: nothing was written.\n"),
            "{}",
            ran.out
        );
        assert_eq!(hash_tree(root.path()).unwrap(), before);
    }

    #[test]
    fn without_a_terminal_and_without_yes_nothing_is_written() {
        let root = world(&[("hypr/a.lua", "new\n", Some("mine\n"), Some("old\n"))]);
        let before = hash_tree(root.path()).unwrap();
        let ran = go(
            &root,
            &[".config/hypr/a.lua", "--upstream"],
            false,
            "y\n",
            &clean(),
        );
        assert_eq!(ran.result, Ok(0));
        assert!(ran.out.contains("Nothing was written."), "{}", ran.out);
        assert!(ran.err.contains("pass --yes"), "{}", ran.err);
        assert_eq!(hash_tree(root.path()).unwrap(), before);
    }

    #[test]
    fn at_a_terminal_only_a_yes_answer_applies() {
        let answers = ["n\n", "\n", "maybe\n", ""];
        for answer in answers {
            let root = world(&[("hypr/a.lua", "new\n", Some("mine\n"), Some("old\n"))]);
            let before = hash_tree(root.path()).unwrap();
            let ran = go(
                &root,
                &[".config/hypr/a.lua", "--upstream"],
                true,
                answer,
                &clean(),
            );
            assert_eq!(ran.result, Ok(0));
            assert!(ran.out.contains("Apply this plan? [y/N]"), "{}", ran.out);
            assert_eq!(hash_tree(root.path()).unwrap(), before, "{answer:?}");
        }
        for answer in ["y\n", "Y\n", "yes\n"] {
            let root = world(&[("hypr/a.lua", "new\n", Some("mine\n"), Some("old\n"))]);
            let ran = go(
                &root,
                &[".config/hypr/a.lua", "--upstream"],
                true,
                answer,
                &clean(),
            );
            assert_eq!(ran.result, Ok(0));
            assert_eq!(
                read(&root, "home/.config/hypr/a.lua"),
                "new\n",
                "{answer:?}"
            );
        }
    }

    #[test]
    fn keep_take_and_merge_with_yes_do_what_they_say_in_one_transaction() {
        let root = world(&[
            ("hypr/a.lua", "new\n", Some("mine\n"), Some("old\n")),
            (
                "hypr/b.lua",
                "one\ntwo\nTHREE\n",
                Some("ONE\ntwo\nthree\n"),
                Some("one\ntwo\nthree\n"),
            ),
            ("hypr/c.lua", "c new\n", Some("c mine\n"), Some("c old\n")),
        ]);
        let ran = go(
            &root,
            &[
                ".config/hypr/a.lua",
                ".config/hypr/c.lua",
                "--upstream",
                "--yes",
            ],
            false,
            "",
            &clean(),
        );
        assert_eq!(ran.result, Ok(0), "{}", ran.err);
        assert!(ran.out.contains("Applied 2 file(s) as transaction resolve-1800000000123; 2 reviewed base(s) recorded."), "{}", ran.out);
        assert_eq!(read(&root, "home/.config/hypr/a.lua"), "new\n");
        assert_eq!(read(&root, "home/.config/hypr/c.lua"), "c new\n");
        assert_eq!(transactions(&root), 1);

        let ran = go_at(
            &root,
            &[".config/hypr/b.lua", "--merge", "--yes"],
            false,
            "",
            &clean(),
            1_800_000_000_999,
        );
        assert_eq!(ran.result, Ok(0), "{}", ran.err);
        assert_eq!(read(&root, "home/.config/hypr/b.lua"), "ONE\ntwo\nTHREE\n");
    }

    #[test]
    fn keep_mine_leaves_the_file_and_records_the_template_as_reviewed() {
        let root = world(&[("hypr/a.lua", "new\n", Some("mine\n"), Some("old\n"))]);
        let ran = go(
            &root,
            &[".config/hypr/a.lua", "--keep", "--yes"],
            false,
            "",
            &clean(),
        );
        assert_eq!(ran.result, Ok(0), "{}", ran.err);
        assert_eq!(read(&root, "home/.config/hypr/a.lua"), "mine\n");
        assert_eq!(
            read(&root, "home/.local/share/trigmark/bases/config/hypr/a.lua"),
            "new\n"
        );
    }

    #[test]
    fn absolute_paths_under_home_work_and_outside_ones_do_not() {
        let root = world(&[("hypr/a.lua", "new\n", Some("mine\n"), Some("old\n"))]);
        let absolute = root.path().join("home/.config/hypr/a.lua");
        let ran = go(
            &root,
            &[absolute.to_str().unwrap(), "--upstream", "--yes"],
            false,
            "",
            &clean(),
        );
        assert_eq!(ran.result, Ok(0), "{}", ran.err);
        let ran = go(
            &root,
            &["/etc/passwd", "--upstream", "--yes"],
            false,
            "",
            &clean(),
        );
        assert!(ran
            .result
            .unwrap_err()
            .contains("outside the home directory"));
    }

    #[test]
    fn an_unknown_path_stops_everything_and_names_it() {
        let root = world(&[("hypr/a.lua", "new\n", Some("mine\n"), Some("old\n"))]);
        let before = hash_tree(root.path()).unwrap();
        let ran = go(
            &root,
            &[
                ".config/hypr/a.lua",
                ".config/hypr/none.lua",
                "--upstream",
                "--yes",
            ],
            false,
            "",
            &clean(),
        );
        assert!(ran.result.is_err());
        assert!(
            ran.err
                .contains("unknown tracked path '.config/hypr/none.lua'"),
            "{}",
            ran.err
        );
        assert_eq!(hash_tree(root.path()).unwrap(), before);
    }

    #[test]
    fn files_that_cannot_be_acted_on_are_named_and_nothing_to_do_is_an_error() {
        let root = world(&[("hypr/a.lua", "x\n", Some("x\n"), None)]);
        let before = hash_tree(root.path()).unwrap();
        let ran = go(
            &root,
            &[".config/hypr/a.lua", "--upstream", "--yes"],
            false,
            "",
            &clean(),
        );
        assert_eq!(ran.result, Err("nothing to do".to_string()));
        assert!(
            ran.err
                .contains("skipped .config/hypr/a.lua: nothing to do"),
            "{}",
            ran.err
        );
        assert_eq!(hash_tree(root.path()).unwrap(), before);
    }

    #[test]
    fn some_skipped_files_do_not_stop_the_rest() {
        let root = world(&[
            ("hypr/a.lua", "new\n", Some("mine\n"), Some("old\n")),
            ("hypr/b.lua", "same\n", Some("same\n"), None),
        ]);
        let ran = go(
            &root,
            &[
                ".config/hypr/a.lua",
                ".config/hypr/b.lua",
                "--upstream",
                "--yes",
            ],
            false,
            "",
            &clean(),
        );
        assert_eq!(ran.result, Ok(0));
        assert!(
            ran.err
                .contains("skipped .config/hypr/b.lua: nothing to do"),
            "{}",
            ran.err
        );
        assert_eq!(read(&root, "home/.config/hypr/a.lua"), "new\n");
    }

    #[test]
    fn a_hyprland_error_after_a_write_prints_the_undo_alert() {
        let root = world(&[("hypr/a.lua", "new\n", Some("mine\n"), Some("old\n"))]);
        let broken = Checker(HyprlandStatus::Errors("line 3: bad".to_string()));
        let ran = go(
            &root,
            &[".config/hypr/a.lua", "--upstream", "--yes"],
            false,
            "",
            &broken,
        );
        assert_eq!(ran.result, Ok(0));
        assert!(
            ran.err.contains(
                "Hyprland reported config errors after transaction resolve-1800000000123"
            ),
            "{}",
            ran.err
        );
        assert!(ran.err.contains("line 3: bad"), "{}", ran.err);
    }

    #[test]
    fn a_held_update_lock_refuses_the_write() {
        let root = world(&[("hypr/a.lua", "new\n", Some("mine\n"), Some("old\n"))]);
        let paths = scan_paths(&root);
        let mut roots = roots_for(&paths, root.path().join("runtime"));
        roots.omarchy_lock = root.path().join("home/.config/hypr/a.lua");
        let held = std::fs::File::open(&roots.omarchy_lock).unwrap();
        use std::os::fd::AsRawFd;
        assert_eq!(
            unsafe { libc::flock(held.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) },
            0
        );
        let env = Environment {
            paths: &paths,
            roots: &roots,
            state_display: "STATE",
            checker: &clean(),
        };
        let parsed = parse(&args(&[".config/hypr/a.lua", "--upstream", "--yes"])).unwrap();
        let result = run(
            &env,
            &parsed,
            Duration::from_millis(1),
            false,
            &mut "".as_bytes(),
            &mut Vec::new(),
            &mut Vec::new(),
        );
        let error = result.unwrap_err();
        assert!(error.contains("omarchy update lock is held"), "{error}");
        assert!(
            error.contains(&roots.omarchy_lock.display().to_string()),
            "{error}"
        );
        assert!(error.ends_with(": .config/hypr/a.lua"), "{error}");
        assert_eq!(read(&root, "home/.config/hypr/a.lua"), "mine\n");
    }

    fn live(root: &MaterializedRoot, status: HyprlandStatus) -> LiveResolver {
        let paths = scan_paths(root);
        let roots = roots_for(&paths, root.path().join("runtime"));
        LiveResolver::new(
            paths,
            roots,
            Box::new(Checker(status)),
            trigmark_core::Registry::v1(),
        )
    }

    fn capture_screen(screen: &mut trigmark_tui::Screen, name: &str) -> String {
        let (grid, clusters) = lunatui::render_once(screen, 120, 36);
        let text = grid.display_text(&clusters);
        if std::env::var_os("TRIGMARK_CAPTURE").is_some() {
            let colors: Vec<Vec<String>> = (0..36)
                .map(|y| {
                    (0..120)
                        .map(|x| {
                            let style = grid.get(x, y).unwrap().style();
                            format!("{:?} {:?}", style.fg, style.bg)
                        })
                        .collect()
                })
                .collect();
            println!(
                "TRIGMARK_FRAME {}",
                serde_json::json!({"name": name, "text": text, "colors": colors})
            );
        }
        text
    }

    #[test]
    fn real_apply_and_undo_outcomes_survive_the_worker_rescan_and_update_the_row() {
        use lunatui::App;
        use lunatui_term::{Event, KeyCode, KeyEvent};
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            mpsc, Arc,
        };
        let root = world(&[
            (
                "hypr/a.lua",
                "upstream\n",
                Some("mine\n"),
                Some("upstream\n"),
            ),
            ("hypr/z.lua", "new\n", Some("old\n"), Some("old\n")),
        ]);
        let paths = scan_paths(&root);
        let (permit, gate) = mpsc::channel();
        let runs = Arc::new(AtomicUsize::new(0));
        let scans = Arc::clone(&runs);
        let worker = trigmark_tui::spawn_scan(move || {
            if scans.fetch_add(1, Ordering::SeqCst) > 0 {
                let _ = gate.recv();
            }
            trigmark_source::build_report(
                &trigmark_core::Registry::v1(),
                &paths,
                &std::collections::BTreeSet::new(),
            )
            .map_err(|e| e.to_string())
        });
        let history_paths = scan_paths(&root);
        let history_roots = roots_for(&history_paths, root.path().join("runtime"));
        let mut screen = trigmark_tui::Screen::with_worker(worker)
            .with_resolver(Box::new(live(&root, HyprlandStatus::Clean)))
            .with_historian(Box::new(crate::history::LiveHistorian::new(
                history_paths,
                history_roots,
                crate::history::system_clock,
            )));
        let gate_permit = permit;
        let wait = |screen: &mut trigmark_tui::Screen,
                    ready: &dyn Fn(&trigmark_tui::Screen) -> bool| {
            let deadline = std::time::Instant::now() + Duration::from_secs(30);
            loop {
                let _ = lunatui::render_once(screen, 120, 36);
                if ready(screen) {
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "worker did not produce the expected report"
                );
                std::thread::yield_now();
            }
        };
        let press = |screen: &mut trigmark_tui::Screen, code| {
            screen.update(&Event::Key(KeyEvent::press(code)));
        };
        wait(&mut screen, &|s| {
            s.review().is_some() && !s.needs_animation_frames()
        });
        for _ in 0..8 {
            if screen
                .review()
                .unwrap()
                .view()
                .selected_entry()
                .is_some_and(|e| e.path == ".config/hypr/a.lua")
            {
                break;
            }
            press(&mut screen, KeyCode::Down);
        }
        press(&mut screen, KeyCode::Char(' '));
        press(&mut screen, KeyCode::Char('t'));
        press(&mut screen, KeyCode::Char('y'));
        assert!(screen.needs_animation_frames());
        let during = capture_screen(&mut screen, "04-applied-during-scan");
        assert!(
            during.contains("APPLIED: take upstream") && during.contains("a.lua"),
            "{during}"
        );
        assert_eq!(screen.review().unwrap().view().marked_count(), 1);
        assert_eq!(read(&root, "home/.config/hypr/a.lua"), "upstream\n");
        gate_permit.send(()).unwrap();
        wait(&mut screen, &|s| !s.needs_animation_frames());
        assert_eq!(
            screen
                .review()
                .unwrap()
                .view()
                .selected_entry()
                .unwrap()
                .path,
            ".config/hypr/a.lua"
        );
        assert_eq!(
            screen
                .review()
                .unwrap()
                .view()
                .selected_entry()
                .unwrap()
                .status,
            trigmark_core::Status::Unchanged
        );
        assert_eq!(screen.review().unwrap().view().marked_count(), 1);
        let after = capture_screen(&mut screen, "05-real-refreshed-row");
        assert!(after.contains("APPLIED: take upstream"));
        press(&mut screen, KeyCode::Char('H'));
        press(&mut screen, KeyCode::Enter);
        press(&mut screen, KeyCode::Esc);
        assert!(screen
            .history()
            .unwrap()
            .notice()
            .unwrap()
            .contains("NOT APPLIED: Cancelled"));
        assert_eq!(read(&root, "home/.config/hypr/a.lua"), "upstream\n");
        capture_screen(&mut screen, "06-history-cancelled");
        press(&mut screen, KeyCode::Enter);
        press(&mut screen, KeyCode::Char('y'));
        assert!(screen.needs_animation_frames());
        assert_eq!(read(&root, "home/.config/hypr/a.lua"), "mine\n");
        let undoing = capture_screen(&mut screen, "07-undo-during-scan");
        assert!(undoing.contains("UNDONE:"), "{undoing}");
        gate_permit.send(()).unwrap();
        wait(&mut screen, &|s| !s.needs_animation_frames());
        press(&mut screen, KeyCode::Esc);
        assert_eq!(
            screen
                .review()
                .unwrap()
                .view()
                .selected_entry()
                .unwrap()
                .status,
            trigmark_core::Status::LocalOverride
        );
        let restored = capture_screen(&mut screen, "08-real-undo-row");
        assert!(restored.contains("UNDONE:"), "{restored}");
        assert!(runs.load(Ordering::SeqCst) >= 3);
    }

    #[test]
    fn refused_take_is_visible_in_the_tree_and_diff_then_unlock_allows_apply() {
        use lunatui::App;
        use lunatui_term::{Event, KeyCode, KeyEvent};
        use std::os::fd::AsRawFd;
        let root = world(&[
            (
                "hypr/a.lua",
                "upstream\n",
                Some("mine\n"),
                Some("upstream\n"),
            ),
            ("hypr/z.lua", "new\n", Some("old\n"), Some("old\n")),
        ]);
        let paths = scan_paths(&root);
        let report = trigmark_source::build_report(
            &trigmark_core::Registry::v1(),
            &paths,
            &std::collections::BTreeSet::new(),
        )
        .unwrap();
        let mut resolver = live(&root, HyprlandStatus::Clean);
        resolver.roots.omarchy_lock = root.path().join("home/.config/hypr/a.lua");
        let held = std::fs::File::open(&resolver.roots.omarchy_lock).unwrap();
        assert_eq!(
            unsafe { libc::flock(held.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) },
            0
        );
        let mut screen = trigmark_tui::Screen::with_report(&report)
            .with_resolver(Box::new(resolver))
            .with_differ(Box::new(crate::diff::LiveDiffer::new(
                scan_paths(&root),
                trigmark_core::Registry::v1(),
            )));
        let press = |screen: &mut trigmark_tui::Screen, code| {
            screen.update(&Event::Key(KeyEvent::press(code)));
        };
        for _ in 0..8 {
            if screen.review().unwrap().view().selected_entry().is_some() {
                break;
            }
            press(&mut screen, KeyCode::Down);
        }
        press(&mut screen, KeyCode::Char('t'));
        press(&mut screen, KeyCode::Char('y'));
        let refused = capture_screen(&mut screen, "01-refused-tree");
        assert!(refused.contains("NOT APPLIED:"), "{refused}");
        let notice = screen.review().unwrap().notice().unwrap();
        assert!(notice.contains("actually held"), "{notice}");
        assert_eq!(read(&root, "home/.config/hypr/a.lua"), "mine\n");
        assert!(!root.path().join("state/backups").exists());
        press(&mut screen, KeyCode::Enter);
        let diff = capture_screen(&mut screen, "02-refused-diff");
        assert!(
            diff.contains("NOT APPLIED:") && diff.contains("[preview]"),
            "{diff}"
        );
        assert!(screen
            .diff()
            .unwrap()
            .notice()
            .unwrap()
            .contains("actually held"));
        press(&mut screen, KeyCode::Esc);
        drop(held);
        press(&mut screen, KeyCode::Char('t'));
        press(&mut screen, KeyCode::Char('y'));
        let applied = capture_screen(&mut screen, "03-applied");
        assert!(applied.contains("APPLIED: take upstream"), "{applied}");
        assert!(screen
            .review()
            .unwrap()
            .notice()
            .unwrap()
            .contains("unlocked"));
        assert_eq!(read(&root, "home/.config/hypr/a.lua"), "upstream\n");
        assert_eq!(
            trigmark_apply::history(&root.path().join("state"))
                .unwrap()
                .entries
                .len(),
            1
        );
    }

    #[test]
    fn merging_one_line_json_preserves_local_escapes_and_backs_up_the_exact_original() {
        let base = r#"{"a":"—","n":1}"#;
        let ours = r#"{"a":"\u2014","n":1}"#;
        let theirs = r#"{"a":"—","n":2}"#;
        let expected = r#"{"a":"\u2014","n":2}"#;
        let root = world(&[("waybar/config.jsonc", theirs, Some(ours), Some(base))]);
        let ran = go(
            &root,
            &[".config/waybar/config.jsonc", "--merge", "--yes"],
            false,
            "",
            &clean(),
        );
        assert_eq!(ran.result, Ok(0), "{}", ran.err);
        assert_eq!(read(&root, "home/.config/waybar/config.jsonc"), expected);
        assert_eq!(
            read(
                &root,
                "state/backups/resolve-1800000000123/.config/waybar/config.jsonc"
            ),
            ours
        );
        let report = trigmark_source::build_report(
            &trigmark_core::Registry::v1(),
            &scan_paths(&root),
            &std::collections::BTreeSet::new(),
        )
        .unwrap();
        assert_eq!(report.entries[0].status, trigmark_core::Status::Unchanged);
    }

    #[test]
    fn diff_write_uses_the_real_plan_and_backs_up_the_existing_file_before_apply() {
        use lunatui::App;
        use lunatui_term::{Event, KeyCode, KeyEvent};
        let theirs = "family = \"Monospace\"\nstyle = \"Regular\"\n";
        let mine = "family = \"My font\"\n";
        let root = world(&[
            ("alacritty/alacritty.toml", theirs, Some(mine), Some(theirs)),
            ("hypr/other.lua", "upstream\n", Some("old\n"), Some("old\n")),
        ]);
        let paths = scan_paths(&root);
        let report = trigmark_source::build_report(
            &trigmark_core::Registry::v1(),
            &paths,
            &std::collections::BTreeSet::new(),
        )
        .unwrap();
        let mut screen = trigmark_tui::Screen::with_report(&report)
            .with_resolver(Box::new(live(&root, HyprlandStatus::Clean)))
            .with_differ(Box::new(crate::diff::LiveDiffer::new(
                scan_paths(&root),
                trigmark_core::Registry::v1(),
            )));
        let press = |screen: &mut trigmark_tui::Screen, code| {
            screen.update(&Event::Key(KeyEvent::press(code)));
        };
        for _ in 0..8 {
            if screen
                .review()
                .unwrap()
                .view()
                .selected_entry()
                .is_some_and(|e| e.path == ".config/alacritty/alacritty.toml")
            {
                break;
            }
            press(&mut screen, KeyCode::Down);
        }
        press(&mut screen, KeyCode::Enter);
        assert!(screen.diff().is_some());
        press(&mut screen, KeyCode::Char('t'));
        assert_eq!(screen.diff().unwrap().result_text().unwrap(), theirs);
        capture_screen(&mut screen, "01-theirs");
        press(&mut screen, KeyCode::Char('w'));
        let preview = capture_screen(&mut screen, "02-real-plan");
        assert!(
            preview.contains(".config/alacritty/alacritty.toml"),
            "{preview}"
        );
        assert!(!preview.contains("none (new file)"), "{preview}");
        assert_eq!(read(&root, "home/.config/alacritty/alacritty.toml"), mine);
        assert!(!root.path().join("state/backups").exists());
        press(&mut screen, KeyCode::Char('y'));
        assert_eq!(read(&root, "home/.config/alacritty/alacritty.toml"), theirs);
        let rows = trigmark_apply::history(&root.path().join("state")).unwrap();
        let id = rows.entries[0].id().to_string();
        assert_eq!(
            read(
                &root,
                &format!("state/backups/{id}/.config/alacritty/alacritty.toml")
            ),
            mine
        );
        let paths = scan_paths(&root);
        let roots = roots_for(&paths, root.path().join("runtime"));
        trigmark_apply::undo_with_bases(
            &roots,
            &paths.resolve.share,
            &trigmark_apply::UndoRequest {
                target: &id,
                id: "undo-diff",
                time: "2026-11-14T00:00:00Z",
                package_version: "4.5.0-3",
                restore_anyway: &[],
                fail_at: None,
            },
        )
        .unwrap();
        assert_eq!(read(&root, "home/.config/alacritty/alacritty.toml"), mine);
        press(&mut screen, KeyCode::Char('?'));
        let help = capture_screen(&mut screen, "03-help");
        assert!(help.contains("Trigmark  Help"), "{help}");
        press(&mut screen, KeyCode::Esc);
        press(&mut screen, KeyCode::Char(':'));
        let palette = capture_screen(&mut screen, "04-palette");
        assert!(palette.contains("Command palette"), "{palette}");
        for glyph in ['╭', '╮', '╰', '╯', '─', '│'] {
            assert!(palette.contains(glyph), "missing {glyph}: {palette}");
        }
    }

    #[test]
    fn edited_results_refuse_changed_live_or_template_bytes_and_show_real_new_files() {
        use trigmark_tui::{EditedFile, Resolver};
        let root = world(&[(
            "alacritty/alacritty.toml",
            "shipped\n",
            Some("mine\n"),
            Some("old\n"),
        )]);
        let mut resolver = live(&root, HyprlandStatus::Clean);
        let mut file = EditedFile {
            path: ".config/alacritty/alacritty.toml".into(),
            before: Some(b"outdated\n".to_vec()),
            template: Some(b"shipped\n".to_vec()),
            result: b"resolved\n".to_vec(),
        };
        assert!(resolver
            .propose_result(&file)
            .unwrap_err()
            .contains("changed"));
        file.before = Some(b"mine\n".to_vec());
        file.template = Some(b"outdated\n".to_vec());
        assert!(resolver
            .propose_result(&file)
            .unwrap_err()
            .contains("changed"));
        file.template = Some(b"shipped\n".to_vec());
        let proposal = resolver.propose_result(&file).unwrap();
        assert!(proposal.view.files[0].backup.contains("backups/"));
        root.overwrite(
            "home/.config/alacritty/alacritty.toml",
            b"external change\n",
        )
        .unwrap();
        assert!(resolver.apply(&proposal).is_err());
        assert_eq!(
            read(&root, "home/.config/alacritty/alacritty.toml"),
            "external change\n"
        );
        let fresh = world(&[("alacritty/alacritty.toml", "shipped\n", None, None)]);
        let mut resolver = live(&fresh, HyprlandStatus::Clean);
        let file = EditedFile {
            before: None,
            template: Some(b"shipped\n".to_vec()),
            ..file
        };
        let proposal = resolver.propose_result(&file).unwrap();
        assert_eq!(proposal.view.files[0].backup, "none (new file)");
        resolver.apply(&proposal).unwrap();
        assert_eq!(
            read(&fresh, "home/.config/alacritty/alacritty.toml"),
            "resolved\n"
        );
    }

    #[test]
    fn the_review_screen_resolver_proposes_applies_and_reports_in_one_transaction() {
        use trigmark_tui::Resolver as _;
        let root = world(&[
            ("hypr/a.lua", "new\n", Some("mine\n"), Some("old\n")),
            ("hypr/b.lua", "new b\n", Some("mine b\n"), Some("old b\n")),
        ]);
        let mut resolver = live(&root, HyprlandStatus::Clean);
        let before = hash_tree(root.path()).unwrap();
        let proposal = resolver
            .propose(
                Action::TakeUpstream,
                &[
                    ".config/hypr/a.lua".to_string(),
                    ".config/hypr/b.lua".to_string(),
                ],
            )
            .unwrap();
        assert_eq!(proposal.view.files.len(), 2);
        assert!(proposal.skipped.is_empty());
        assert_eq!(hash_tree(root.path()).unwrap(), before);
        let message = resolver.apply(&proposal).unwrap();
        assert!(
            message.starts_with("Applied 2 file(s) as transaction resolve-"),
            "{message}"
        );
        assert!(
            message.contains("2 reviewed base(s) recorded."),
            "{message}"
        );
        assert_eq!(read(&root, "home/.config/hypr/a.lua"), "new\n");
        assert_eq!(read(&root, "home/.config/hypr/b.lua"), "new b\n");
        assert_eq!(transactions(&root), 1);
    }

    #[test]
    fn ignoring_a_file_removes_it_from_the_scan_and_persists_in_the_state_folder() {
        use trigmark_tui::Resolver as _;
        let root = world(&[
            ("hypr/a.lua", "new\n", Some("mine\n"), Some("old\n")),
            ("hypr/b.lua", "new b\n", Some("mine b\n"), Some("old b\n")),
        ]);
        let mut resolver = live(&root, HyprlandStatus::Clean);
        let listed = |root: &MaterializedRoot| {
            let report = crate::scan::build(&scan_paths(root)).unwrap();
            let names: Vec<String> = report
                .entries
                .iter()
                .map(|entry| entry.path.clone())
                .collect();
            (names, report.ignored)
        };
        let (before, none) = listed(&root);
        assert!(
            before.contains(&".config/hypr/a.lua".to_string()),
            "{before:?}"
        );
        assert_eq!(none, 0);
        let message = resolver
            .ignore(&[".config/hypr/a.lua".to_string()])
            .unwrap();
        assert!(message.starts_with("Ignored 1 file(s)."), "{message}");
        let (after, ignored) = listed(&root);
        assert!(
            !after.contains(&".config/hypr/a.lua".to_string()),
            "{after:?}"
        );
        assert!(
            after.contains(&".config/hypr/b.lua".to_string()),
            "{after:?}"
        );
        assert_eq!(ignored, 1);
        assert_eq!(read(&root, "state/ignored"), ".config/hypr/a.lua\n");
        assert_eq!(read(&root, "home/.config/hypr/a.lua"), "mine\n");
        assert_eq!(transactions(&root), 0);
        let again = resolver
            .ignore(&[".config/hypr/a.lua".to_string()])
            .unwrap_err();
        assert!(again.contains("unknown tracked path"), "{again}");
        let error = resolver
            .ignore(&[".config/hypr/nope.lua".to_string()])
            .unwrap_err();
        assert!(error.contains("unknown tracked path"), "{error}");
        assert_eq!(read(&root, "state/ignored"), ".config/hypr/a.lua\n");
    }

    #[test]
    fn the_resolver_names_skipped_files_unknown_paths_and_nothing_to_do() {
        use trigmark_tui::Resolver as _;
        let root = world(&[("hypr/a.lua", "same\n", Some("same\n"), None)]);
        let mut resolver = live(&root, HyprlandStatus::Clean);
        let proposal = resolver
            .propose(Action::TakeUpstream, &[".config/hypr/a.lua".to_string()])
            .unwrap();
        assert!(proposal.prepared.plan.is_none());
        assert_eq!(proposal.skipped, [".config/hypr/a.lua nothing to do"]);
        assert!(proposal.view.files.is_empty());
        let error = resolver
            .propose(Action::KeepMine, &[".config/hypr/none.lua".to_string()])
            .unwrap_err();
        assert!(error.contains("unknown tracked path"), "{error}");
        let error = resolver
            .propose(Action::KeepMine, &["/etc/passwd".to_string()])
            .unwrap_err();
        assert!(error.contains("outside the home directory"), "{error}");
        assert!(resolver.apply(&proposal).is_err());
        assert_eq!(transactions(&root), 0);
    }

    #[test]
    fn the_resolver_message_carries_the_hyprland_undo_offer() {
        use trigmark_tui::Resolver as _;
        let root = world(&[("hypr/a.lua", "new\n", Some("mine\n"), Some("old\n"))]);
        let mut resolver = live(&root, HyprlandStatus::Errors("line 3: bad".to_string()));
        let proposal = resolver
            .propose(Action::TakeUpstream, &[".config/hypr/a.lua".to_string()])
            .unwrap();
        let message = resolver.apply(&proposal).unwrap();
        assert!(
            message.contains("Hyprland reported config errors after transaction resolve-"),
            "{message}"
        );
        assert!(message.contains("line 3: bad"), "{message}");
        assert!(!message.contains('\n'), "{message}");
    }
}
