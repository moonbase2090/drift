use crate::{environment, scan, widget, Action};
use std::io::{self, IsTerminal, Write};
use std::process::{Command, Stdio};
use trigmark_apply::{IntegrateMode, WidgetMode};

fn directories(dry_run: bool, out: &mut dyn Write) -> Result<bool, String> {
    if std::env::var_os("HOME").is_none_or(|value| value.is_empty()) {
        return Ok(false);
    }
    let paths = scan::paths_from_env();
    let config = paths
        .user_config
        .parent()
        .ok_or("missing config directory")?;
    trigmark_apply::migrate_dirs(
        &paths.resolve.state,
        config,
        &paths.resolve.share,
        dry_run,
        out,
    )
}

fn confirm(prompt: &str) -> Result<bool, String> {
    eprint!("{prompt} [y/N] ");
    io::stderr().flush().map_err(|e| e.to_string())?;
    let mut response = String::new();
    io::stdin()
        .read_line(&mut response)
        .map_err(|e| e.to_string())?;
    Ok(matches!(response.trim(), "y" | "Y" | "yes"))
}

pub(crate) fn first_run(action: &Action) -> Result<(), String> {
    if matches!(
        action,
        Action::Text(_) | Action::Snapshot { .. } | Action::PreSnapshot | Action::Migrate(_)
    ) {
        return Ok(());
    }
    let preview = matches!(action, Action::Integrate(IntegrateMode::DryRun))
        || matches!(action,Action::Resolve(args) if args.mode == crate::resolve::Mode::DryRun)
        || matches!(action,Action::Undo(args) if args.mode == crate::resolve::Mode::DryRun)
        || matches!(action,Action::Widget(args) if args.options.mode == WidgetMode::DryRun);
    if directories(true, &mut io::sink())? {
        if preview {
            return Err("Legacy Drift directories found. Run trigmark migrate --dry-run to preview the migration.".into());
        }
        directories(false, &mut io::stderr())?;
        eprintln!("Run trigmark migrate to review the menu, hook, widget and notification unit.");
    }
    Ok(())
}

fn legacy_unit() -> bool {
    if let Ok(config) = environment::omarchy_config_from_env() {
        if std::fs::symlink_metadata(
            config
                .with_file_name("systemd")
                .join("user/default.target.wants/drift-notify.path"),
        )
        .is_ok()
        {
            return true;
        }
    }
    Command::new("systemctl")
        .args(["--user", "is-enabled", "--quiet", "drift-notify.path"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

pub(crate) fn run(dry_run: bool) -> Result<u8, String> {
    let interactive = io::stdin().is_terminal();
    let pending = directories(true, &mut io::stdout())?;
    if pending && !dry_run {
        if interactive && !confirm("Migrate these directories?")? {
            println!("Nothing was written.");
            return Ok(0);
        }
        directories(false, &mut io::sink())?;
    }
    let roots = environment::roots_from_env()?;
    let config = roots.live.join(".config/omarchy");
    let menu = config.join(trigmark_core::MENU_PATH);
    let old_hook = config.join("hooks/post-update.d/drift");
    let mut changes = pending;
    if old_hook.symlink_metadata().is_ok()
        || std::fs::read_to_string(menu).is_ok_and(|text| text.contains("update.drift"))
    {
        changes = true;
        crate::integrate_now(if dry_run {
            IntegrateMode::DryRun
        } else {
            IntegrateMode::Confirm
        })?;
    }
    if environment::omarchy_config_from_env()?
        .join("plugins/drift.status")
        .symlink_metadata()
        .is_ok()
    {
        changes = true;
        let args = widget::WidgetArgs {
            verb: widget::Verb::Sync,
            options: trigmark_apply::WidgetOptions {
                mode: if dry_run {
                    WidgetMode::DryRun
                } else {
                    WidgetMode::Confirm
                },
                force: false,
                place: true,
            },
            source: None,
        };
        let code = widget::run_now(&args)?;
        if code != 0 {
            return Ok(code);
        }
    }
    if legacy_unit() {
        changes = true;
        println!("Switch the notification unit:\n  systemctl --user disable --now drift-notify.path\n  systemctl --user enable --now trigmark-notify.path");
        if !dry_run && interactive && confirm("Switch notification units now?")? {
            for (verb, unit) in [
                ("enable", "trigmark-notify.path"),
                ("disable", "drift-notify.path"),
            ] {
                let status = Command::new("systemctl")
                    .args(["--user", verb, "--now", unit])
                    .status()
                    .map_err(|e| e.to_string())?;
                if !status.success() {
                    return Err(format!("systemctl --user {verb} {unit} failed"));
                }
            }
        }
    }
    if dry_run {
        println!("Dry run: nothing was written.");
    } else if !changes {
        println!("No legacy Drift installation to migrate.");
    }
    Ok(0)
}
