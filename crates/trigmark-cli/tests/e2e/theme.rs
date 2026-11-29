use std::collections::BTreeSet;

use crate::harness::{Launch, Session, ENTER, ESC};
use crate::system::{System, UPSTREAM};
use crate::view::{mark_of, selected_is};

fn colors(system: &System, mode: &str, green: &str) {
    system.put(
        "home/.local/state/omarchy/current/theme/colors.toml",
        format!(
            "mode = \"{mode}\"\ngreen = \"{green}\"\nred = \"#ff0000\"\nyellow = \"#ffff00\"\n"
        ),
    );
}

fn open(system: &System) -> Session {
    let mut env = system.env();
    env.push(("COLORTERM".into(), "truecolor".into()));
    Session::start(Launch {
        program: env!("CARGO_BIN_EXE_trigmark"),
        args: vec![],
        env,
        size: (200, 40),
    })
}

fn rgb(color: vt100::Color) -> [u8; 3] {
    match color {
        vt100::Color::Rgb(r, g, b) => [r, g, b],
        other => panic!("expected truecolor from the terminal, got {other:?}"),
    }
}

fn luminance([r, g, b]: [u8; 3]) -> f64 {
    [r, g, b]
        .into_iter()
        .zip([0.2126, 0.7152, 0.0722])
        .map(|(c, weight)| {
            let value = f64::from(c) / 255.0;
            weight
                * if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
        })
        .sum()
}

fn mode_is(screen: &vt100::Screen, light: bool) -> bool {
    matches!(screen.cell(0, 0).map(|cell| cell.bgcolor()), Some(vt100::Color::Rgb(r,g,b)) if if light { luminance([r,g,b]) > 0.6 } else { luminance([r,g,b]) < 0.1 })
}

fn cell_at_text<'a>(screen: &'a vt100::Screen, needle: &str) -> Option<&'a vt100::Cell> {
    screen
        .rows(0, screen.size().1)
        .enumerate()
        .find_map(|(row, text)| {
            let at = text.find(needle)?;
            screen.cell(row as u16, text[..at].chars().count() as u16)
        })
}

fn legible_statuses(screen: &vt100::Screen) {
    let mut distinct = BTreeSet::new();
    for label in [
        "unchanged",
        "upstream changed",
        "local override",
        "conflict",
        "user-only",
        "missing",
    ] {
        let cell = cell_at_text(screen, label)
            .unwrap_or_else(|| panic!("missing {label}: {}", screen.contents()));
        let foreground = rgb(cell.fgcolor());
        let a = luminance(foreground);
        let b = luminance(rgb(cell.bgcolor()));
        let contrast = (a.max(b) + 0.05) / (a.min(b) + 0.05);
        assert!(contrast >= 4.5, "{label}: contrast {contrast}, {cell:?}");
        if ["unchanged", "upstream changed", "conflict"].contains(&label) {
            distinct.insert(foreground);
        }
    }
    assert_eq!(
        distinct.len(),
        3,
        "success, upstream change and conflict need distinct colours"
    );
}

#[test]
fn dark_and_light_theme_switches_repaint_legible_statuses_without_resetting_selection() {
    let system = System::world();
    colors(&system, "dark", "#00ff00");
    let mut session = open(&system);
    session.wait_for_text("looknfeel.lua");
    session.press("jjj");
    session.wait_for("bindings selected before changing theme", |screen| {
        selected_is(screen, "bindings.lua")
    });
    session.press(" ");
    session.wait_for("bindings marked before changing theme", |screen| {
        mark_of(screen, "bindings.lua") == Some('x')
    });
    legible_statuses(
        &session.wait_for_colors("dark status colours", |screen| mode_is(screen, false)),
    );
    for (mode, light) in [("light", true), ("dark", false)] {
        colors(&system, mode, "#00ff00");
        legible_statuses(
            &session.wait_for_colors(&format!("{mode} status colours"), |screen| {
                mode_is(screen, light)
            }),
        );
        let visible = session.screen();
        assert!(
            selected_is(&visible, "bindings.lua"),
            "{mode}: {}",
            visible.text()
        );
        assert_eq!(
            mark_of(&visible, "bindings.lua"),
            Some('x'),
            "{mode}: {}",
            visible.text()
        );
    }
    session.press("q");
    assert_eq!(session.wait_exit(), 0);
}

fn hue_is(screen: &vt100::Screen, magenta: bool) -> bool {
    let Some(cell) = cell_at_text(screen, "gaps = 8") else {
        return false;
    };
    let vt100::Color::Rgb(r, g, b) = cell.bgcolor() else {
        return false;
    };
    if magenta {
        i16::from(r) - i16::from(g) > 40 && i16::from(b) - i16::from(g) > 40
    } else {
        i16::from(g) - i16::from(r) > 40 && i16::from(g) - i16::from(b) > 30
    }
}

#[test]
fn the_diff_uses_omarchy_hues_and_repaints_its_cached_frame_when_mode_changes() {
    let system = System::builder().template(&UPSTREAM).build();
    colors(&system, "dark", "#00ff00");
    let mut session = open(&system);
    session.wait_for_text("looknfeel.lua");
    session.press("jj");
    session.wait_for("file selected", |screen| {
        selected_is(screen, "looknfeel.lua")
    });
    session.press(ENTER);
    session.wait_for_colors("custom green added row", |screen| {
        mode_is(screen, false) && hue_is(screen, false)
    });
    colors(&system, "light", "#00ff00");
    let light = session.wait_for_colors("cached diff repainted light", |screen| {
        mode_is(screen, true) && hue_is(screen, false)
    });
    assert!(light.contents().contains("gaps = 8"));
    colors(&system, "dark", "#ff00ff");
    session.wait_for_colors("open diff repaints with magenta hue", |screen| {
        mode_is(screen, false) && hue_is(screen, true)
    });
    session.press(ESC);
    session.wait_for("tree restored after leaving the diff", |screen| {
        screen.first().contains("Trigmark")
    });
    session.press("q");
    assert_eq!(session.wait_exit(), 0);
}

const THEME: &str = "home/.local/state/omarchy/current/theme/colors.toml";
const TOKYO: &str = r##"mode = "dark"
background = "#1a1b26"
lighter_background = "#24283b"
foreground = "#a9b1d6"
accent = "#7aa2f7"
yellow = "#e0af68"
muted = "#414868"
"##;
const LIGHT: &str = r##"mode = "light"
background = "#fffaf0"
lighter_background = "#f0e8d8"
foreground = "#31271c"
accent = "#154f80"
yellow = "#894800"
muted = "#978575"
"##;

fn title_matches(screen: &vt100::Screen, bg: [u8; 3], fg: [u8; 3]) -> bool {
    cell_at_text(screen, "Trigmark").is_some_and(|cell| {
        cell.bgcolor() == vt100::Color::Rgb(bg[0], bg[1], bg[2])
            && cell.fgcolor() == vt100::Color::Rgb(fg[0], fg[1], fg[2])
    })
}

fn capture(name: &str, screen: &vt100::Screen) {
    if std::env::var_os("TRIGMARK_CAPTURE").is_none() {
        return;
    }
    let (rows, columns) = screen.size();
    let ground = rgb(screen.cell(0, 0).unwrap().bgcolor());
    let rgb_text = |color, fallback| {
        let [r, g, b] = match color {
            vt100::Color::Rgb(r, g, b) => [r, g, b],
            _ => fallback,
        };
        format!("Rgb({r},{g},{b})")
    };
    let mut text = String::new();
    let mut colors = Vec::new();
    for row in 0..rows {
        let mut line = Vec::new();
        for col in 0..columns {
            let cell = screen.cell(row, col).unwrap();
            let ch = cell.contents();
            text.push(ch.chars().next().unwrap_or(' '));
            line.push(format!(
                "{} {}",
                rgb_text(cell.fgcolor(), [192; 3]),
                rgb_text(cell.bgcolor(), ground)
            ));
        }
        text.push('\n');
        colors.push(line);
    }
    println!(
        "TRIGMARK_FRAME {}",
        serde_json::json!({"name":name, "text":text, "colors":colors})
    );
}

#[test]
fn an_idle_review_follows_theme_replacement_and_keeps_the_marked_selection() {
    let system = System::world();
    const ACTIVE: &str = "home/.local/state/omarchy/current/theme";
    system.put("tokyo/colors.toml", TOKYO);
    system.point_link(ACTIVE, "tokyo");
    let mut session = open(&system);
    session.wait_for_text("looknfeel.lua");
    session.press("jjj ");
    session.wait_for("marked selection", |s| {
        selected_is(s, "bindings.lua") && mark_of(s, "bindings.lua") == Some('x')
    });
    let dark = session.wait_for_colors("Tokyo Night", |s| {
        title_matches(s, [26, 27, 38], [122, 162, 247])
    });
    assert_eq!(
        rgb(cell_at_text(&dark, "upstream changed").unwrap().fgcolor()),
        [224, 175, 104]
    );

    capture("Tokyo Night", &dark);
    system.put("next-theme/colors.toml", LIGHT);
    system.point_link(ACTIVE, "next-theme");
    let light = session.wait_for_colors("light replacement", |s| {
        title_matches(s, [255, 250, 240], [21, 79, 128])
    });
    assert_eq!(
        rgb(cell_at_text(&light, "upstream changed").unwrap().fgcolor()),
        [137, 72, 0]
    );
    capture("Light", &light);
    assert!(selected_is(&session.screen(), "bindings.lua"));
    assert_eq!(mark_of(&session.screen(), "bindings.lua"), Some('x'));

    session.press("?");
    let first_page = session.wait_for_text("Trigmark  Help").text();
    session.press("j");
    let help = session
        .wait_for("help scrolled", |s| s.text() != first_page)
        .text();
    system.put(
        "next-theme/colors.toml",
        LIGHT.replace("#154f80", "#7b2569"),
    );
    session.wait_for_colors("new accent in the open help", |s| {
        title_matches(s, [255, 250, 240], [123, 37, 105])
    });
    assert_eq!(session.screen().text(), help);
    session.press(ESC);
    session.wait_for("return to the marked tree", |s| {
        selected_is(s, "bindings.lua")
    });
    session.press("q");
    assert_eq!(session.wait_exit(), 0);
}

#[test]
fn a_missing_or_unreadable_theme_uses_builtin_dark_and_recovers_live() {
    let system = System::world();
    let mut session = open(&system);
    session.wait_for_text("looknfeel.lua");
    let fallback = |s: &vt100::Screen| title_matches(s, [30, 30, 46], [158, 206, 106]);
    session.wait_for_colors("built-in dark without a file", fallback);
    system.put(THEME, LIGHT);
    session.wait_for_colors("theme created after startup", |s| {
        title_matches(s, [255, 250, 240], [21, 79, 128])
    });
    system.discard_file(THEME);
    system.put(&format!("{THEME}/child"), b"not a colors file");
    session.wait_for_colors("unreadable file falls back to dark", fallback);
    session.press("q");
    assert_eq!(session.wait_exit(), 0);
}
