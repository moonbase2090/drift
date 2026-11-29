use std::os::unix::fs::PermissionsExt;

use crate::harness::*;
use crate::system::System;

const MENU: &str = "home/.config/omarchy/extensions/omarchy-menu.jsonc";
const HOOK: &str = "home/.config/omarchy/hooks/post-update.d/trigmark";

fn run(system: &System, args: &[&str]) -> (i32, String) {
    let mut session = system.launch(args, (110, 30));
    let code = session.wait_exit();
    (code, session.screen().text())
}

fn path(system: &System, rel: &str) -> std::path::PathBuf {
    system.root().join(rel)
}

#[test]
fn integrate_writes_the_menu_row_and_an_executable_hook() {
    let system = System::world();
    let (code, shown) = run(&system, &["integrate", "--yes"]);
    assert_eq!(code, 0, "{shown}");
    assert!(shown.contains("Integrated 2 file(s) as transaction integrate-"));
    let hook = std::fs::metadata(path(&system, HOOK)).unwrap();
    assert_eq!(hook.permissions().mode() & 0o777, 0o755);
    let menu = std::fs::read_to_string(path(&system, MENU)).unwrap();
    assert!(menu.contains("\"update.trigmark\""), "{menu}");
    let (code, shown) = run(&system, &["integrate", "--yes"]);
    assert_eq!(code, 0, "{shown}");
    assert!(shown.contains("already integrated"), "{shown}");
}

#[test]
fn undo_after_integrate_removes_what_integrate_added() {
    let system = System::world();
    assert_eq!(run(&system, &["integrate", "--yes"]).0, 0);
    assert!(path(&system, HOOK).exists());
    assert!(path(&system, MENU).exists());
    let (code, shown) = run(&system, &["undo", "--yes"]);
    assert_eq!(code, 0, "{shown}");
    assert!(!path(&system, HOOK).exists(), "{shown}");
    assert!(!path(&system, MENU).exists(), "{shown}");
}

#[test]
fn the_history_lists_an_integrate_transaction_and_its_undo_plan_names_the_files() {
    let system = System::world();
    assert_eq!(run(&system, &["integrate", "--yes"]).0, 0);
    let mut session = system.open();
    session.wait_for_text("looknfeel.lua");
    session.press("H");
    session.wait_for("the integrate transaction", |screen| {
        screen.contains("integrate-") && screen.contains("Undo and force")
    });
    session.press(ENTER);
    let plan = session.wait_for("the undo plan", |screen| {
        screen.contains("Apply plan undo-")
    });
    let flat = plan.text().split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        flat.contains(".config/omarchy/hooks/post-update.d/trigmark"),
        "{}",
        plan.text()
    );
    assert!(
        flat.contains(".config/omarchy/extensions/omarchy-menu.jsonc"),
        "{}",
        plan.text()
    );
    session.press("y");
    session.wait_for("the undo applied", |screen| {
        !screen.contains("Apply plan") && screen.contains("UNDONE: Undid integrate-")
    });
    assert!(!path(&system, HOOK).exists());
    assert!(!path(&system, MENU).exists());
}

#[test]
fn snapshot_uses_the_renamed_root_and_store_with_legacy_fallbacks() {
    use crate::system::{UNCHANGED, VERSION};

    for use_new_names in [false, true] {
        let system = System::builder().template(&UNCHANGED).build();
        let store = system.root().join("selected");
        let wrong = system.root().join("unused");
        let mut env = system.env();
        env.retain(|(key, _)| key != "TRIGMARK_ROOT");
        for (suffix, value) in [("ROOT", system.root()), ("SNAPSHOT_DIR", store.as_path())] {
            let legacy = if use_new_names { &wrong } else { value };
            env.push((format!("DRIFT_{suffix}"), legacy.display().to_string()));
            if use_new_names {
                env.push((format!("TRIGMARK_{suffix}"), value.display().to_string()));
            }
        }
        let mut run = system.launch_with_env(&["snapshot", "--pre"], (120, 36), env);
        assert_eq!(run.wait_exit(), 0, "{}", run.screen().text());
        let saved = store.join(VERSION).join("config").join(UNCHANGED.rel);
        assert_eq!(std::fs::read_to_string(saved).unwrap(), UNCHANGED.theirs);
        assert!(!wrong.exists());
    }
}

#[test]
fn migrate_previews_and_confirms_the_directory_moves_and_undo_reads_both_legacy_manifests() {
    let system = System::builder().build();
    let before = "original\n";
    let after = "updated\n";
    use sha2::{Digest, Sha256};
    let digest = |text: &str| format!("{:x}", Sha256::digest(text.as_bytes()));
    let fixtures = [
        (
            "resolve-1",
            ".config/hypr/input.lua",
            ".config/hypr/input.lua",
        ),
        (
            "integrate-2",
            "extensions/omarchy-menu.jsonc",
            ".config/omarchy/extensions/omarchy-menu.jsonc",
        ),
    ];
    for (id, rel, live) in fixtures {
        system.put(&format!("home/{live}"), after);
        let mode = std::fs::metadata(system.home().join(live))
            .unwrap()
            .permissions()
            .mode()
            & 0o7777;
        let backup = format!("backups/{id}/{rel}");
        let manifest = serde_json::json!({"id":id,"time":"2026-01-01T00:00:00Z","package_version":"0.1.4","files":[{
            "path":rel,"action":"take upstream","sha256_before":digest(before),"sha256_after":digest(after),"mode":mode,"backup":backup
        }],"prune":[]});
        system.put(
            &format!("home/.local/state/drift/backups/{id}/manifest.json"),
            manifest.to_string(),
        );
        system.put(&format!("home/.local/state/drift/{backup}"), before);
    }
    system.put("home/.local/share/drift/reviewed-version", "4.5");
    system.put("home/.config/drift/config.toml", "");
    let dirs = [".local/state", ".local/share", ".config"];
    assert_eq!(run(&system, &["migrate", "--dry-run"]).0, 0);
    for parent in dirs {
        assert!(!system.home().join(parent).join("trigmark").exists());
    }
    let mut session = system.launch(&["migrate"], (120, 36));
    session.wait_for_text("Migrate these directories?");
    session.press("n\n");
    assert_eq!(session.wait_exit(), 0);
    assert!(!system.home().join(".local/state/trigmark").exists());
    let mut session = system.launch(&["migrate"], (120, 36));
    session.wait_for_text("Migrate these directories?");
    session.press("y\n");
    assert_eq!(session.wait_exit(), 0);
    for parent in dirs {
        let old = system.home().join(parent).join("drift");
        assert_eq!(old.read_link().unwrap(), std::path::Path::new("trigmark"));
    }
    assert_eq!(run(&system, &["migrate"]).0, 0);
    for (id, _, live) in fixtures {
        let (code, shown) = run(&system, &["undo", id, "--yes"]);
        assert_eq!(code, 0, "{shown}");
        assert_eq!(
            std::fs::read_to_string(system.home().join(live)).unwrap(),
            before
        );
    }
}

#[test]
fn migrate_refuses_conflicting_directories_before_moving_state() {
    let system = System::builder().build();
    system.put("home/.local/state/drift/keep", "state");
    system.put("home/.config/drift/keep", "old");
    system.put("home/.config/trigmark/keep", "new");
    let (code, message) = run(&system, &["migrate", "--dry-run"]);
    assert_ne!(code, 0);
    assert!(
        message.contains("Both") && message.contains("exist"),
        "{message}"
    );
    assert!(!system.home().join(".local/state/trigmark").exists());
}

#[test]
fn first_run_migrates_state_and_integrate_replaces_the_legacy_entries_in_one_undoable_plan() {
    let system = System::world();
    system.put("home/.local/state/drift/keep", "old state");
    let old_hook = "home/.config/omarchy/hooks/post-update.d/drift";
    let old_menu = r#"{"update.drift": {"icon": "\uf0ec", "label": "Drift", "description": "Review configuration drift after an update", "action": "omarchy-launch-or-focus-tui --app-id=TUI.float drift"}}"#;
    system.put(MENU, old_menu);
    system.put(old_hook, "#!/bin/bash\ndrift notify\n");
    let mut session = system.launch(&["integrate"], (120, 36));
    session.wait_for_text("Apply these changes?");
    assert!(session.screen().text().contains("post-update.d/drift"));
    session.press("y\n");
    assert_eq!(session.wait_exit(), 0);
    assert!(system.home().join(".local/state/drift").is_symlink());
    assert!(!path(&system, old_hook).exists());
    assert!(path(&system, HOOK).exists());
    assert!(!std::fs::read_to_string(path(&system, MENU))
        .unwrap()
        .contains("update.drift"));
    let (code, shown) = run(&system, &["undo", "--yes"]);
    assert_eq!(code, 0, "{shown}");
    assert_eq!(
        std::fs::read_to_string(path(&system, MENU)).unwrap(),
        old_menu
    );
    assert_eq!(
        std::fs::read_to_string(path(&system, old_hook)).unwrap(),
        "#!/bin/bash\ndrift notify\n"
    );
    assert!(!path(&system, HOOK).exists());
}

#[test]
fn migrate_offers_to_switch_the_enabled_notification_unit() {
    let system = System::builder().build();
    system.put(
        "home/.config/systemd/user/default.target.wants/drift-notify.path",
        "",
    );
    system.write(
        "bin/systemctl",
        r#"#!/bin/sh
printf '%s\n' "$*" >> "$TRIGMARK_ROOT/unit-calls"
"#,
    );
    let (_, preview) = run(&system, &["migrate", "--dry-run"]);
    assert!(
        preview.contains("disable --now drift-notify.path")
            && preview.contains("enable --now trigmark-notify.path")
    );
    let mut session = system.launch(&["migrate"], (120, 36));
    session.wait_for_text("Switch notification units now?");
    session.press("n\n");
    assert_eq!(session.wait_exit(), 0);
    let calls = system.root().join("unit-calls");
    assert!(!calls.exists());
    let mut session = system.launch(&["migrate"], (120, 36));
    session.wait_for_text("Switch notification units now?");
    session.press("y\n");
    assert_eq!(session.wait_exit(), 0);
    assert_eq!(
        std::fs::read_to_string(calls).unwrap(),
        "--user enable --now trigmark-notify.path\n--user disable --now drift-notify.path\n"
    );
}
