use crate::harness::*;
use crate::system::System;
use crate::view::*;

fn opened() -> (System, Session) {
    let system = System::world();
    let session = system.open();
    session.wait_for_text("looknfeel.lua");
    (system, session)
}

#[test]
fn q_quits_and_exits_cleanly() {
    let (_system, mut session) = opened();
    session.press("q");
    assert_eq!(session.wait_exit(), 0);
}

#[test]
fn clicking_the_quit_hint_quits() {
    let (_system, mut session) = opened();
    session.click_text("[Q] Quit");
    assert_eq!(session.wait_exit(), 0);
}

#[test]
fn j_and_down_move_the_selection_down() {
    let (_system, mut session) = opened();
    assert!(selected_is(&session.screen(), ".config/"));
    session.press("j");
    session.wait_for("hypr/ selected", |screen| selected_is(screen, "hypr/"));
    session.press(DOWN);
    session.wait_for("autostart selected", |screen| {
        selected_is(screen, "autostart.lua")
    });
}

#[test]
fn k_and_up_move_the_selection_up() {
    let (_system, mut session) = opened();
    for _ in 0..3 {
        session.press("j");
    }
    session.wait_for("bindings selected", |screen| {
        selected_is(screen, "bindings.lua")
    });
    session.press("k");
    session.wait_for("autostart selected", |screen| {
        selected_is(screen, "autostart.lua")
    });
    session.press(UP);
    session.wait_for("hypr/ selected", |screen| selected_is(screen, "hypr/"));
}

#[test]
fn h_and_left_collapse_a_folder_and_l_and_right_expand_it() {
    let (_system, mut session) = opened();
    session.press("j");
    session.wait_for("hypr/ selected", |screen| selected_is(screen, "hypr/"));
    session.press("h");
    let collapsed = session.wait_for("hypr collapsed", |screen| !has_row(screen, "autostart.lua"));
    assert!(has_row(&collapsed, "▸ [ ] hypr/"));
    session.press("l");
    session.wait_for("hypr expanded", |screen| has_row(screen, "autostart.lua"));
    session.press(LEFT);
    session.wait_for("hypr collapsed again", |screen| {
        !has_row(screen, "autostart.lua")
    });
    session.press(RIGHT);
    session.wait_for("hypr expanded again", |screen| {
        has_row(screen, "autostart.lua")
    });
}

#[test]
fn h_on_a_file_goes_to_its_folder_and_l_on_an_open_folder_goes_to_its_first_child() {
    let (_system, mut session) = opened();
    for _ in 0..3 {
        session.press("j");
    }
    session.wait_for("bindings selected", |screen| {
        selected_is(screen, "bindings.lua")
    });
    session.press("h");
    session.wait_for("hypr/ selected", |screen| selected_is(screen, "hypr/"));
    session.press("l");
    session.wait_for("first child selected", |screen| {
        selected_is(screen, "autostart.lua")
    });
}

#[test]
fn g_and_home_jump_to_the_first_row_and_capital_g_and_end_to_the_last() {
    let (_system, mut session) = opened();
    session.press("G");
    session.wait_for("last row selected", |screen| selected_is(screen, "waybar/"));
    session.press("g");
    session.wait_for("first row selected", |screen| {
        selected_is(screen, ".config/")
    });
    session.press(END);
    session.wait_for("last row selected by End", |screen| {
        selected_is(screen, "waybar/")
    });
    session.press(HOME);
    session.wait_for("first row selected by Home", |screen| {
        selected_is(screen, ".config/")
    });
}

#[test]
fn page_down_and_page_up_move_by_half_the_tree_pane() {
    for (height, step) in [(12_u16, 4), (16, 6), (20, 8)] {
        let system = System::world();
        let mut session = system.launch(&[], (120, height));
        session.wait_for_text("looknfeel.lua");
        let rows = [
            "hypr/",
            "autostart.lua",
            "bindings.lua",
            "input.lua",
            "looknfeel.lua",
            "mine.lua",
            "monitors.lua",
            "windows.lua",
            "waybar/",
        ];
        session.press(PAGE_DOWN);
        let target = rows[step - 1];
        session.wait_for(
            &format!("{target} after one page at height {height}"),
            |screen| selected_is(screen, target),
        );
        session.press(PAGE_UP);
        session.wait_for(
            &format!("the first row after paging back at height {height}"),
            |screen| selected_is(screen, ".config/"),
        );
    }
}

#[test]
fn enter_opens_the_diff_of_a_file_and_toggles_a_folder() {
    let (_system, mut session) = opened();
    session.press("j");
    session.wait_for("hypr/ selected", |screen| selected_is(screen, "hypr/"));
    session.press(ENTER);
    session.wait_for("hypr collapsed", |screen| !has_row(screen, "autostart.lua"));
    session.press(ENTER);
    session.wait_for("hypr expanded", |screen| has_row(screen, "autostart.lua"));
    session.press("j");
    session.press(ENTER);
    let diff = session.wait_for("the diff", |screen| screen.first().contains("Diff"));
    assert!(diff.contains("autostart.lua"));
}

#[test]
fn double_clicking_a_file_opens_its_diff() {
    let (_system, mut session) = opened();
    session.double_click_text("bindings.lua");
    let diff = session.wait_for("the diff", |screen| screen.first().contains("Diff"));
    assert!(diff.first().contains("bindings.lua"));
}

#[test]
fn clicking_a_row_selects_it_and_clicking_the_caret_toggles_the_folder() {
    let (_system, mut session) = opened();
    session.click_text("bindings.lua");
    session.wait_for("bindings selected", |screen| {
        selected_is(screen, "bindings.lua")
    });
    let screen = session.screen();
    let (column, row) = screen.position("▾ [ ] hypr/").unwrap();
    session.click(column, row);
    session.wait_for("hypr collapsed", |screen| !has_row(screen, "autostart.lua"));
}

#[test]
fn r_rescans_and_keeps_the_list_the_selection_and_the_marks() {
    let (system, mut session) = opened();
    for _ in 0..3 {
        session.press("j");
    }
    session.press(SPACE);
    session.press("j");
    session.wait_for("bindings marked and input selected", |screen| {
        mark_of(screen, "bindings.lua") == Some('x') && selected_is(screen, "input.lua")
    });
    system.write(
        "home/.config/hypr/looknfeel.lua",
        "gaps = 8\nrounding = 2\n",
    );
    system.write("home/.config/hypr/aaa.lua", "-- new, above everything\n");
    let mark = session.mark();
    session.press("r");
    let scanned = session.wait_for(
        "the rescan to show the new file and looknfeel unchanged",
        |screen| {
            has_row(screen, "aaa.lua")
                && screen
                    .rows()
                    .iter()
                    .any(|row| row.contains("✓ unchanged") && row.contains("looknfeel.lua"))
        },
    );
    assert!(selected_is(&scanned, "input.lua"), "{}", scanned.text());
    assert_eq!(mark_of(&scanned, "bindings.lua"), Some('x'));
    assert!(scanned.contains("1 marked"));
    for frame in session.frames_since(mark) {
        assert!(
            has_row(&frame, "bindings.lua") && has_row(&frame, "monitors.lua"),
            "the list collapsed or flashed:\n{}",
            frame.text()
        );
    }
}

#[test]
fn graphite_tree_and_diff_footer_hit_the_same_actions_as_cells() {
    let system = System::builder()
        .template(&crate::system::TWO_CONFLICTS)
        .build();
    let open = |mode: &str| {
        let mut env = system.env();
        env.push(("LUNATUI_MODE".into(), mode.into()));
        system.launch_with_env(&[], (120, 36), env)
    };
    let mut cell = open("cell");
    let tree = cell.wait_for_text("rules.lua");
    let file = tree.position("rules.lua").unwrap();
    let open_hint = tree.position("[Enter] Open").unwrap();
    cell.click(file.0, file.1);
    cell.click(open_hint.0, open_hint.1);
    let diff = cell.wait_for_text("a-theirs");
    assert!(diff.contains("ours") && diff.contains("result"));
    let help = diff.position("[?] Help").unwrap();
    cell.click(help.0, help.1);
    let help_screen = cell.wait_for("diff help", |s| s.first().contains("Help"));
    assert!(help_screen.contains("hunk"));

    let mut graphite = open("graphite");
    graphite.wait_for_raster((720, 20)); // Tree row occupies 72 columns.
    graphite.click(file.0, file.1);
    graphite.click(open_hint.0, open_hint.1);
    graphite.wait_for_raster((590, 20)); // The left code pane occupies 59 columns.
    graphite.click(help.0, help.1);
    graphite.wait_for("diff help from the Graphite footer", |s| {
        s.first().contains("Help") && s.contains("hunk")
    });
}
