use std::process::Command;

use crate::harness::{Launch, Session};
use crate::system::System;

fn env(system: &System) -> Vec<(String, String)> {
    system
        .env()
        .into_iter()
        .filter(|(key, _)| key != "TRIGMARK_REDUCED_MOTION")
        .collect()
}

fn review(session: &Session) {
    session.wait_for("interactive file tree", |s| {
        s.contains("looknfeel.lua") && s.contains("[ ]") && !s.contains("NAME")
    });
}

#[test]
fn the_splash_draws_the_wordmark_tree_and_scanline_then_opens_the_review() {
    let system = System::world();
    let mut session = system.launch_with_env(&[], (120, 36), env(&system));
    session.wait_for_text("████");
    session.wait_for("unfolding tree", |s| {
        s.contains("NAME") && s.contains(".config/") && !s.contains("Preview")
    });
    session.wait_for("scanline", |s| s.contains("▓") && s.contains("Tree"));
    session.wait_for_text("Preview");
    review(&session);
    session.press("q");
    assert_eq!(session.wait_exit(), 0);
}

#[test]
fn graphite_finishes_the_splash_reveal_before_painting_the_review() {
    let system = System::world();
    let mut vars = env(&system);
    vars.push(("LUNATUI_MODE".into(), "graphite".into()));
    let mut session = system.launch_with_env(&[], (120, 36), vars);
    session.wait_for_raster((940, 140));
    session.wait_for_text("Preview");
    assert!(!session.has_raster((720, 20)));
    session.wait_for_raster((720, 20));
    session.press("q");
    assert_eq!(session.wait_exit(), 0);
}

#[test]
fn first_graphite_launch_uses_the_migrated_splash_setting() {
    let system = System::world();
    system.put("home/.config/drift/config.toml", "splash = false\n");
    let mut vars = env(&system);
    vars.push(("LUNATUI_MODE".into(), "graphite".into()));
    let mut session = system.launch_with_env(&[], (120, 36), vars);
    session.wait_for_raster((720, 20));
    assert!(!session.has_raster((940, 140)));
    assert_eq!(
        system.home().join(".config/drift").read_link().unwrap(),
        std::path::Path::new("trigmark")
    );
    session.press("q");
    assert_eq!(session.wait_exit(), 0);
}

#[test]
fn a_key_skips_the_splash_without_running_its_review_action() {
    let system = System::world();
    system.put(
        "home/.local/state/omarchy/current/theme/colors.toml",
        "background = '#101321'\naccent = '#afbbdd'\nbright_magenta = '#da7fed'\n",
    );
    let mut session = system.launch_with_env(&[], (120, 36), env(&system));
    session.wait_for_colors("wordmark in the active theme", |screen| {
        screen.cell(12, 13).is_some_and(|cell| {
            cell.contents() == "█"
                && cell.fgcolor() == vt100::Color::Rgb(175, 187, 221)
                && cell.bgcolor() == vt100::Color::Rgb(16, 19, 33)
        })
    });
    session.press("q");
    review(&session);
    assert!(!session
        .frames_since(0)
        .iter()
        .any(|s| s.contains("Preview")));
    session.press("q");
    assert_eq!(session.wait_exit(), 0);
}

#[test]
fn reduced_motion_no_color_and_config_each_open_directly_to_review() {
    let system = System::world();
    for option in ["NO_COLOR", "TRIGMARK_REDUCED_MOTION", "config"] {
        let mut vars = env(&system);
        if option == "config" {
            system.put("home/.config/trigmark/config.toml", "splash = false\n");
        } else {
            vars.push((option.into(), "1".into()));
        }
        let mut session = system.launch_with_env(&[], (120, 36), vars);
        review(&session);
        assert!(!session
            .frames_since(0)
            .iter()
            .any(|s| s.contains("█") || s.contains("Preview")));
        session.press("q");
        assert_eq!(session.wait_exit(), 0);
    }
}

#[test]
fn pipes_help_version_and_subcommands_skip_the_splash() {
    let system = System::world();
    for args in [&[][..], &["--help"], &["--version"], &["status", "--json"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_trigmark"))
            .args(args)
            .env_clear()
            .envs(env(&system))
            .output()
            .unwrap();
        assert!(!output.stdout.contains(&0x1b));
        assert!(!String::from_utf8_lossy(&output.stdout).contains('█'));
        if args.is_empty() {
            assert!(String::from_utf8_lossy(&output.stderr).contains("interactive terminal"));
        } else {
            let mut session = system.launch_with_env(args, (120, 36), env(&system));
            let code = session.wait_exit();
            assert!(code == 0 || (args[0] == "status" && code == 1));
            assert!(!session.frames_since(0).iter().any(|s| s.contains("█")));
        }
    }
}

#[test]
fn piped_stdin_with_terminal_stdout_opens_directly_to_review() {
    let system = System::world();
    let mut session = Session::start_with_piped_stdin(Launch {
        program: env!("CARGO_BIN_EXE_trigmark"),
        args: Vec::new(),
        env: env(&system),
        size: (120, 36),
    });
    review(&session);
    assert!(!session
        .frames_since(0)
        .iter()
        .any(|frame| frame.contains("█") || frame.contains("Preview")));
    session.press("q");
    assert_eq!(session.wait_exit(), 0);
}
