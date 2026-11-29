use crate::harness::*;
use crate::system::{System, CONFLICT, TWO_CONFLICTS};
use crate::view::*;

fn rules() -> System {
    System::builder().template(&TWO_CONFLICTS).build()
}

fn bindings() -> System {
    System::builder().template(&CONFLICT).build()
}

fn open_diff(system: &System, name: &str, size: (u16, u16)) -> Session {
    let mut session = system.launch(&[], size);
    session.wait_for_text(name);
    session.click_text(name);
    session.wait_for("the file selected", |screen| {
        selected(screen).contains(name)
    });
    session.press(ENTER);
    session.wait_for("the diff", |screen| screen.first().starts_with("Diff"));
    session
}

fn is_four(screen: &Screen) -> bool {
    screen.rows().get(1).is_some_and(|row| {
        row.contains("hunks")
            && row.contains("base")
            && row.contains("ours")
            && row.contains("theirs")
            && row.contains("result")
    })
}

fn is_two(screen: &Screen) -> bool {
    screen.rows().get(1).is_some_and(|row| {
        row.contains("ours")
            && row.contains("theirs")
            && !row.contains("base")
            && !row.contains("hunks")
    }) && screen.contains("result")
}

fn is_stacked(screen: &Screen) -> bool {
    screen.contains("stacked") && screen.contains("< ours") && screen.contains("> theirs")
}

#[test]
fn from_200_columns_the_diff_opens_in_five_columns() {
    let system = rules();
    let session = open_diff(&system, "rules.lua", (220, 24));
    let screen = session.wait_for("five columns", is_four);
    assert!(screen.contains("1 conflict"));
    assert!(screen.contains("2 conflict"));
    assert!(screen.contains("rule = a-ours"));
    assert!(screen.contains("rule = a-theirs"));
}

#[test]
fn from_100_columns_the_diff_opens_with_ours_and_theirs_side_by_side_and_the_result_below() {
    let system = rules();
    let session = open_diff(&system, "rules.lua", (120, 24));
    let screen = session.wait_for("two panes", is_two);
    assert!(!is_four(&screen));
    assert!(screen.contains("rule = a-ours"));
    assert!(screen.contains("rule = a-theirs"));
}

#[test]
fn below_100_columns_the_diff_stacks_in_one_column() {
    let system = rules();
    let session = open_diff(&system, "rules.lua", (80, 24));
    let screen = session.wait_for("a stacked column", is_stacked);
    assert!(screen.contains("- rule = a"));
    assert!(screen.contains("< ours rule = a-ours"));
}

#[test]
fn v_cycles_five_columns_two_panes_and_the_stacked_column() {
    let system = rules();
    let mut session = open_diff(&system, "rules.lua", (220, 24));
    session.wait_for("five columns", is_four);
    session.press("v");
    session.wait_for("two panes", is_two);
    session.press("v");
    session.wait_for("a stacked column", is_stacked);
    session.press("v");
    session.wait_for("five columns again", is_four);
}

#[test]
fn clicking_the_layout_hint_cycles_the_layout() {
    let system = rules();
    let mut session = open_diff(&system, "rules.lua", (220, 24));
    session.wait_for("five columns", is_four);
    session.click_text("[V] Layout");
    session.wait_for("two panes", is_two);
}

#[test]
fn resizing_across_a_width_boundary_follows_the_width_and_keeps_the_hunk() {
    let system = rules();
    let mut session = open_diff(&system, "rules.lua", (120, 24));
    session.wait_for("two panes", is_two);
    session.press("n");
    session.wait_for("the second hunk", |screen| {
        screen.contains("2 conflict") || screen.contains("z-ours")
    });
    session.resize(220, 24);
    let wide = session.wait_for("five columns after widening", is_four);
    assert_eq!(current_hunk(&wide), Some(2), "{}", wide.text());
    session.resize(80, 24);
    session.wait_for("a stacked column after narrowing", is_stacked);
    session.resize(220, 24);
    let again = session.wait_for("five columns again", is_four);
    assert_eq!(current_hunk(&again), Some(2));
}

fn layout_at(columns: u16) -> (System, Session) {
    let system = rules();
    let session = open_diff(&system, "rules.lua", (columns, 24));
    (system, session)
}

#[test]
fn the_layout_edges_are_at_exactly_200_and_100_columns() {
    let at_200 = layout_at(200);
    at_200.1.wait_for("five columns at 200", is_four);
    let at_199 = layout_at(199);
    at_199.1.wait_for("two panes at 199", is_two);
    let at_100 = layout_at(100);
    at_100.1.wait_for("two panes at 100", is_two);
    let at_99 = layout_at(99);
    at_99.1.wait_for("a stacked column at 99", is_stacked);
}

#[test]
fn n_and_p_select_the_next_and_the_previous_hunk() {
    let system = rules();
    let mut session = open_diff(&system, "rules.lua", (220, 24));
    let first = session.wait_for("five columns", is_four);
    assert_eq!(current_hunk(&first), Some(1));
    session.press("n");
    session.wait_for("the second hunk", |screen| current_hunk(screen) == Some(2));
    session.press("p");
    session.wait_for("the first hunk", |screen| current_hunk(screen) == Some(1));
}

#[test]
fn clicking_the_next_and_previous_hunk_hints_moves_between_hunks() {
    let system = rules();
    let mut session = open_diff(&system, "rules.lua", (220, 24));
    session.wait_for("five columns", is_four);
    session.click_text("[N] Next hunk");
    session.wait_for("the second hunk", |screen| current_hunk(screen) == Some(2));
    session.click_text("[P] Prev hunk");
    session.wait_for("the first hunk", |screen| current_hunk(screen) == Some(1));
}

#[test]
fn capital_n_jumps_to_the_next_unresolved_conflict_and_says_when_there_is_none() {
    let system = rules();
    let mut session = open_diff(&system, "rules.lua", (220, 24));
    session.wait_for("five columns", is_four);
    session.press("t");
    session.wait_for("the first hunk resolved", |screen| {
        !screen.contains("● 1 unresolved")
    });
    session.press("N");
    session.wait_for("the second hunk", |screen| current_hunk(screen) == Some(2));
    session.press("t");
    session.press("N");
    let note = session.wait_for("a note that nothing is left", |screen| {
        screen
            .first()
            .contains("no unresolved conflict after this hunk")
    });
    assert_eq!(current_hunk(&note), Some(2));
}

#[test]
fn capital_p_jumps_to_the_previous_unresolved_conflict_and_says_when_there_is_none() {
    let system = rules();
    let mut session = open_diff(&system, "rules.lua", (220, 24));
    session.wait_for("five columns", is_four);
    session.press("n");
    session.wait_for("the second hunk", |screen| current_hunk(screen) == Some(2));
    session.press("P");
    session.wait_for("the first hunk", |screen| current_hunk(screen) == Some(1));
    session.press("t");
    session.press("n");
    session.wait_for("the second hunk", |screen| current_hunk(screen) == Some(2));
    session.press("P");
    let note = session.wait_for("a note that nothing is left", |screen| {
        screen
            .first()
            .contains("no unresolved conflict before this hunk")
    });
    assert_eq!(current_hunk(&note), Some(2));
}

#[test]
fn moving_to_a_hunk_scrolls_the_panes_to_it() {
    let system = rules();
    let mut session = open_diff(&system, "rules.lua", (220, 12));
    session.wait_for("the first line", |screen| screen.contains("rule = a-ours"));
    session.press("n");
    let down = session.wait_for("the last hunk in view", |screen| {
        screen.contains("rule = z-ours")
    });
    assert!(!down.contains("rule = a-ours"));
    session.press("p");
    session.wait_for("the first hunk in view", |screen| {
        screen.contains("rule = a-ours")
    });
}

#[test]
fn down_and_up_scroll_every_pane_together() {
    let system = rules();
    let mut session = open_diff(&system, "rules.lua", (220, 12));
    session.wait_for("the top", |screen| screen.contains("rule = a-ours"));
    for _ in 0..6 {
        session.press(DOWN);
    }
    let scrolled = session.wait_for("the panes scrolled", |screen| {
        !screen.contains("rule = a-ours")
    });
    let base = column_of(&scrolled, "rule = g", "rule = g");
    assert!(base.is_some());
    assert_eq!(
        scrolled
            .rows()
            .iter()
            .filter(|row| row.contains("rule = g"))
            .count(),
        1
    );
    let row = scrolled
        .rows()
        .iter()
        .find(|row| row.contains("rule = g"))
        .unwrap();
    assert_eq!(row.matches("rule = g").count(), 4, "{row}");
    for _ in 0..6 {
        session.press(UP);
    }
    session.wait_for("back at the top", |screen| screen.contains("rule = a-ours"));
}

#[test]
fn the_mouse_wheel_scrolls_the_panes() {
    let system = rules();
    let mut session = open_diff(&system, "rules.lua", (220, 12));
    session.wait_for("the top", |screen| screen.contains("rule = a-ours"));
    for _ in 0..6 {
        session.wheel_down(60, 5);
    }
    session.wait_for("scrolled by the wheel", |screen| {
        !screen.contains("rule = a-ours")
    });
    for _ in 0..6 {
        session.wheel_up(60, 5);
    }
    session.wait_for("back at the top", |screen| screen.contains("rule = a-ours"));
}

#[test]
fn q_leaves_the_diff_for_the_tree_and_the_quit_hint_does_the_same() {
    let system = rules();
    let mut session = open_diff(&system, "rules.lua", (120, 24));
    session.press("q");
    session.wait_for("the tree", |screen| screen.contains("1 of 1 files"));
    session.press(ENTER);
    session.wait_for("the diff", |screen| screen.first().starts_with("Diff"));
    session.click_text("[Q] Quit");
    session.wait_for("the tree", |screen| screen.contains("1 of 1 files"));
}

#[test]
fn bracket_keys_widen_and_narrow_the_focused_pane() {
    let system = rules();
    let mut session = open_diff(&system, "rules.lua", (220, 24));
    let before = session.wait_for("five columns", is_four);
    let theirs = column_of(&before, "hunks", "theirs").unwrap();
    session.press(TAB);
    session.press("]");
    let wider = session.wait_for("the ours pane wider", |screen| {
        column_of(screen, "hunks", "theirs").is_some_and(|column| column > theirs)
    });
    let widened = column_of(&wider, "hunks", "theirs").unwrap();
    session.press("[");
    session.press("[");
    session.wait_for("the ours pane narrower", |screen| {
        column_of(screen, "hunks", "theirs").is_some_and(|column| column < widened)
    });
}

#[test]
fn dragging_a_divider_resizes_the_panes() {
    let system = rules();
    let mut session = open_diff(&system, "rules.lua", (220, 24));
    let before = session.wait_for("five columns", is_four);
    let theirs = column_of(&before, "hunks", "theirs").unwrap();
    session.drag((theirs - 1, 5), (theirs + 11, 5));
    session.wait_for("the divider moved right", |screen| {
        column_of(screen, "hunks", "theirs").is_some_and(|column| column > theirs + 5)
    });
}

#[test]
fn tab_and_shift_tab_move_the_pane_focus() {
    let system = rules();
    let mut session = open_diff(&system, "rules.lua", (220, 24));
    let before = session.wait_for("five columns", is_four);
    let theirs = column_of(&before, "hunks", "theirs").unwrap();
    let result = column_of(&before, "hunks", "result").unwrap();
    session.press(TAB);
    session.press(TAB);
    session.press(TAB);
    session.press("]");
    let third = session.wait_for("the theirs pane widened", |screen| {
        column_of(screen, "hunks", "result").is_some_and(|column| column > result)
    });
    assert_eq!(column_of(&third, "hunks", "theirs"), Some(theirs));
    session.press(SHIFT_TAB);
    session.press("]");
    session.wait_for("the ours pane widened", |screen| {
        column_of(screen, "hunks", "theirs").is_some_and(|column| column > theirs)
    });
}

fn resolve_and_write(session: &mut Session, key: &str) {
    session.press(key);
    session.wait_for("the choice shown in the result", |screen| {
        !screen.contains("● 1 unresolved") && !screen.contains("●1 unresolved")
    });
    session.press("w");
    session.wait_for("the plan", |screen| screen.contains("Apply plan"));
    session.press("y");
    session.wait_for("the write finished", |screen| {
        !screen.contains("Apply plan")
    });
}

fn backups(system: &System) -> Vec<String> {
    let dir = system.root().join("home/.local/state/trigmark/backups");
    let mut found = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            found.push(entry.file_name().to_string_lossy().to_string());
        }
    }
    found
}

const MINE: &str = "bind = SUPER, A, seven\nbind = SUPER, B, two\nbind = SUPER, C, three\n";
const THEIRS: &str = "bind = SUPER, A, nine\nbind = SUPER, B, two\nbind = SUPER, C, three\n";

#[test]
fn t_takes_theirs_for_the_hunk_and_write_puts_it_on_disk_with_a_backup_of_the_original() {
    let system = bindings();
    let mut session = open_diff(&system, "bindings.lua", (120, 24));
    session.press("t");
    let result = session.wait_for("theirs in the result", |screen| {
        screen.contains("+1 bind = SUPER, A, nine")
    });
    assert!(!result.contains("●"));
    assert_eq!(system.read_live("hypr/bindings.lua").as_deref(), Some(MINE));
    resolve_and_write(&mut session, "t");
    assert_eq!(
        system.read_live("hypr/bindings.lua").as_deref(),
        Some(THEIRS)
    );
    let made = backups(&system);
    assert_eq!(made.len(), 1, "{made:?}");
    let saved = system
        .root()
        .join("home/.local/state/trigmark/backups")
        .join(&made[0])
        .join(".config/hypr/bindings.lua");
    assert_eq!(std::fs::read_to_string(saved).unwrap(), MINE);
}

#[test]
fn o_keeps_mine_for_the_hunk_and_the_plan_writes_nothing() {
    let system = bindings();
    let mut session = open_diff(&system, "bindings.lua", (120, 24));
    session.press("o");
    session.wait_for("mine in the result", |screen| {
        screen.contains("bind = SUPER, A, seven") && !screen.contains("●")
    });
    session.press("w");
    let plan = session.wait_for("the plan", |screen| screen.contains("Apply plan"));
    assert!(
        plan.contains("0 of 1 files will be written"),
        "{}",
        plan.text()
    );
    assert!(plan.contains("keep mine"));
    assert!(plan.contains("(not written)"));
    session.press("y");
    session.wait_for("the plan closed", |screen| !screen.contains("Apply plan"));
    assert_eq!(system.read_live("hypr/bindings.lua").as_deref(), Some(MINE));
    for made in backups(&system) {
        let copy = system
            .root()
            .join("home/.local/state/trigmark/backups")
            .join(made)
            .join(".config/hypr/bindings.lua");
        assert!(!copy.exists(), "{}", copy.display());
    }
}

#[test]
fn b_keeps_both_sides_in_the_result_and_write_puts_both_on_disk() {
    let system = bindings();
    let mut session = open_diff(&system, "bindings.lua", (120, 24));
    session.press("b");
    let result = session.wait_for("both sides in the result", |screen| {
        screen.contains("+1 bind = SUPER, A, seven") && screen.contains("+2 bind = SUPER, A, nine")
    });
    assert!(!result.contains("●"));
    session.press("w");
    session.wait_for("the plan", |screen| screen.contains("Apply plan"));
    session.press("y");
    session.wait_for("the write finished", |screen| {
        !screen.contains("Apply plan")
    });
    let disk = system.read_live("hypr/bindings.lua").unwrap();
    assert_eq!(
        disk,
        "bind = SUPER, A, seven\nbind = SUPER, A, nine\nbind = SUPER, B, two\nbind = SUPER, C, three\n"
    );
}

#[test]
fn e_hands_the_hunk_to_the_editor_and_write_puts_what_it_saved_on_disk() {
    let system = bindings();
    let mut session = open_diff(&system, "bindings.lua", (120, 24));
    session.press("e");
    session.wait_for("the edited text in the result", |screen| {
        screen.contains("bind = SUPER, A, edited")
    });
    session.press("w");
    session.wait_for("the plan", |screen| screen.contains("Apply plan"));
    session.press("y");
    session.wait_for("the write finished", |screen| {
        !screen.contains("Apply plan")
    });
    assert_eq!(
        system.read_live("hypr/bindings.lua").as_deref(),
        Some("bind = SUPER, A, edited\nbind = SUPER, B, two\nbind = SUPER, C, three\n")
    );
}

#[test]
fn the_choice_keys_have_click_targets_in_the_header() {
    let system = bindings();
    let mut session = open_diff(&system, "bindings.lua", (120, 24));
    session.click_text("[t] theirs");
    session.wait_for("theirs in the result", |screen| {
        screen.contains("+1 bind = SUPER, A, nine")
    });
    session.click_text("[o] mine");
    session.wait_for("mine in the result", |screen| {
        screen.contains("bind = SUPER, A, seven") && !screen.contains("+1 bind = SUPER, A, nine")
    });
}

#[test]
fn the_write_hint_opens_the_plan_for_the_result() {
    let system = bindings();
    let mut session = open_diff(&system, "bindings.lua", (120, 24));
    session.press("t");
    session.wait_for("theirs in the result", |screen| {
        screen.contains("+1 bind = SUPER, A, nine")
    });
    session.click_text("[W] Write");
    let plan = session.wait_for("the plan", |screen| screen.contains("Apply plan"));
    assert!(plan.contains(".config/hypr/bindings.lua"));
}

#[test]
fn clicking_both_in_the_header_keeps_both_sides() {
    let system = bindings();
    let mut session = open_diff(&system, "bindings.lua", (120, 24));
    session.click_text("[b] both");
    session.wait_for("both sides in the result", |screen| {
        screen.contains("+1 bind = SUPER, A, seven") && screen.contains("+2 bind = SUPER, A, nine")
    });
}

#[test]
fn clicking_edit_in_the_header_runs_the_editor() {
    let system = bindings();
    let mut session = open_diff(&system, "bindings.lua", (120, 24));
    session.click_text("[e] edit");
    session.wait_for("the edited text in the result", |screen| {
        screen.contains("bind = SUPER, A, edited")
    });
}

#[test]
fn the_stacked_column_follows_the_selected_hunk() {
    let system = rules();
    let mut session = open_diff(&system, "rules.lua", (80, 12));
    session.wait_for("the first hunk", |screen| {
        is_stacked(screen) && screen.contains("< ours rule = a-ours")
    });
    session.press("n");
    let second = session.wait_for("the second hunk", |screen| {
        screen.contains("< ours rule = z-ours")
    });
    assert!(!second.contains("rule = a-ours"));
    session.press("p");
    session.wait_for("the first hunk again", |screen| {
        screen.contains("< ours rule = a-ours")
    });
}

#[test]
fn graphite_status_and_choice_chips_open_the_plan_for_the_filtered_file() {
    let system = System::world();
    let open = |mode: &str| {
        let mut env = system.env();
        env.push(("LUNATUI_MODE".into(), mode.into()));
        system.launch_with_env(&[], (120, 36), env)
    };
    let mut cell = open("cell");
    let tree = cell.wait_for_text("looknfeel.lua");
    let status = tree.position("4 ✗ conflict").unwrap();
    cell.click(status.0 + 1, status.1);
    let filtered = cell.wait_for("conflict filter", |s| {
        s.contains("bindings.lua") && !s.contains("looknfeel.lua")
    });
    let file = filtered.position("bindings.lua").unwrap();
    cell.click(file.0, file.1);
    cell.press(ENTER);
    let preview = cell.wait_for_text("[t] theirs");
    let choice = preview.position("[t] theirs").unwrap();
    let write = preview.position("[W] Write").unwrap();

    let mut graphite = open("graphite");
    graphite.wait_for_raster((720, 20));
    graphite.click(status.0 + 1, status.1);
    graphite.click(file.0, file.1);
    graphite.press(ENTER);
    graphite.wait_for_raster((590, 20));
    graphite.click(choice.0 + 1, choice.1);
    graphite.click(write.0 + 1, write.1);
    let plan = graphite.wait_for_text("Apply plan");
    assert!(plan.contains(".config/hypr/bindings.lua"));
}

#[test]
fn graphite_tab_moves_the_filled_pill_between_diff_panes() {
    let system = rules();
    system.put(
        "home/.local/state/omarchy/current/theme/colors.toml",
        "accent = '#ddffaa'\nlighter_background = '#202430'\nbackground = '#101020'\n",
    );
    let size = (220, 24);
    let mut cell = system.launch(&[], size);
    let file = cell
        .wait_for_text("rules.lua")
        .position("rules.lua")
        .unwrap();
    cell.click(file.0, file.1);
    cell.press(ENTER);
    let headers = cell.wait_for("five panes", is_four);
    let hunks = headers.position("hunks").unwrap();
    let base = headers.position("base").unwrap();
    let mut env = system.env();
    env.push(("LUNATUI_MODE".into(), "graphite".into()));
    let mut session = system.launch_with_env(&[], size, env);
    session.sample_rasters_at(6, 10);
    session.wait_for_raster((2200, 20));
    session.click(file.0, file.1);
    session.press(ENTER);
    let filled = [0xdd, 0xff, 0xaa, 255];
    let hollow = [0x20, 0x24, 0x30, 255];
    session.wait_for_pill_colors(&[(hunks, filled), (base, hollow)]);
    session.press(TAB);
    session.wait_for_pill_colors(&[(hunks, hollow), (base, filled)]);
    session.press(SHIFT_TAB);
    session.wait_for_pill_colors(&[(hunks, filled), (base, hollow)]);
}
