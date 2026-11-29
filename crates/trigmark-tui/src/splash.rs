mod scene;

use crate::theme::ThemeColors;

use std::time::{Duration, Instant};

use lunatui_core::{symbols::line, ClusterTable, Color, Grid, Rect, Style};
use lunatui_theme::Token;
use lunatui_widgets::{graphite::Rect as PixelRect, RenderCx};
use trigmark_core::ScanReport;

use crate::TreeScreen;

pub(super) const BORDER_START: u16 = 30;
const FRAME_MS: u64 = 33;
const LAST: u16 = 90;
const DURATION: Duration = Duration::from_millis(LAST as u64 * FRAME_MS + 1000);

#[derive(Default)]
pub(crate) struct Splash {
    start: Option<Instant>,
}

impl Splash {
    pub(crate) fn finished(&self) -> bool {
        self.start.is_some_and(|start| start.elapsed() >= DURATION)
    }

    pub(crate) fn frame(&mut self) -> Option<u16> {
        self.frame_at(Instant::now())
    }

    fn frame_at(&mut self, now: Instant) -> Option<u16> {
        let elapsed = now.duration_since(*self.start.get_or_insert(now));
        if elapsed >= DURATION {
            return None;
        }
        Some((elapsed.as_millis() as u64 / FRAME_MS).min(u64::from(LAST)) as u16)
    }
}

fn blend(a: Color, b: Color, fraction: f32) -> Color {
    match (a, b) {
        (Color::Rgb(r, g, b), Color::Rgb(x, y, z)) => {
            let mix = |a: u8, b: u8| {
                (f32::from(a) + fraction.clamp(0., 1.) * (f32::from(b) - f32::from(a))).round()
                    as u8
            };
            Color::Rgb(mix(r, x), mix(g, y), mix(b, z))
        }
        _ => b,
    }
}

fn logo_area(area: Rect) -> Rect {
    let width = if area.width >= 94 {
        94
    } else {
        47.min(area.width)
    };
    Rect::new(
        (area.width - width) / 2,
        area.height.saturating_sub(12) / 2,
        width,
        area.height.min(7),
    )
}

fn ink(colors: &ThemeColors, frame: u16, mut put: impl FnMut(u16, u16, Color)) {
    let theme = &colors.chrome;
    let accent = theme.resolve(Token::Accent);
    let background = theme.resolve(Token::Surface0);
    let fade = (42.0 - f32::from(frame)) / 12.0;
    for (index, strokes) in WORD.iter().enumerate() {
        let progress = ((f32::from(frame) - index as f32 * 1.725) / 12.75).clamp(0., 1.);
        let drawn = (progress * strokes.len() as f32).round() as usize;
        let color = blend(accent, colors.wordmark_end, index as f32 / 7.);
        for (at, &cell) in strokes.iter().take(drawn).enumerate() {
            let age = drawn - at - 1;
            let head = if progress < 1. && age < 5 {
                blend(theme.resolve(Token::TextPrimary), color, age as f32 / 4.5)
            } else {
                color
            };
            put(
                index as u16 * 6 + u16::from(cell % 5),
                u16::from(cell / 5),
                blend(background, head, fade),
            );
        }
    }
}

pub(crate) fn pixel_wordmark(cx: &mut RenderCx<'_>, area: Rect, colors: &ThemeColors, step: u16) {
    let logo = logo_area(area);
    if logo.width < 47 || logo.height < 7 {
        return;
    }
    cx.replace_with_pixels(logo, |pixels| {
        let w = pixels.width() as usize / 47;
        let h = pixels.height() as usize / 7;
        ink(colors, step, |x, y, color| {
            pixels.fill_rect(
                PixelRect {
                    x: usize::from(x) * w,
                    y: usize::from(y) * h,
                    w,
                    h,
                },
                0.,
                color,
            );
        });
    });
}

fn wordmark(grid: &mut Grid, clusters: &mut ClusterTable, colors: &ThemeColors, step: u16) {
    let logo = logo_area(Rect::new(0, 0, grid.width(), grid.height()));
    let theme = &colors.chrome;
    let style = Style::new().bg(theme.resolve(Token::Surface0));
    if logo.width < 47 || logo.height < 7 {
        let text = &"TRIGMARK"[..usize::from(step.min(8))];
        grid.put_str(
            grid.width().saturating_sub(8) / 2,
            grid.height() / 2,
            style.fg(theme.resolve(Token::Accent)),
            text,
            clusters,
        );
        return;
    }
    let scale = logo.width / 47;
    ink(colors, step, |x, y, color| {
        for dx in 0..scale {
            grid.put_char(
                logo.x + x * scale + dx,
                logo.y + y,
                style.fg(color),
                '█',
                clusters,
            );
        }
    });
    let length = logo.width * step.saturating_sub(9).min(18) / 18;
    let rule = line::NORMAL.horizontal.repeat(usize::from(length));
    grid.put_str(
        logo.x,
        logo.y.saturating_add(9),
        style.fg(blend(
            theme.resolve(Token::Surface0),
            theme.resolve(Token::Border),
            (42. - f32::from(step)) / 12.,
        )),
        &rule,
        clusters,
    );
}

pub(crate) fn paint(
    grid: &mut Grid,
    clusters: &mut ClusterTable,
    colors: &ThemeColors,
    step: u16,
    review: Option<&TreeScreen>,
    report: Option<&ScanReport>,
) {
    let theme = &colors.chrome;
    let area = Rect::new(0, 0, grid.width(), grid.height());
    let base = Style::new()
        .bg(theme.resolve(Token::Surface0))
        .fg(theme.resolve(Token::TextPrimary));
    if step < BORDER_START {
        grid.fill(area, base, ' ', clusters);
        wordmark(grid, clusters, colors, step);
        return;
    }
    let pane = scene::settle(grid, clusters, theme, review, report);
    if step == LAST {
        return;
    }
    let settled = grid.clone();
    grid.fill(area, base, ' ', clusters);
    if pane.width == 0 {
        wordmark(grid, clusters, colors, 27);
    } else if step < 42 {
        wordmark(grid, clusters, colors, step);
    }
    unfold(grid, &settled, pane, step);
    if step >= 76 {
        let t = f32::from(step - 76) / 14.;
        let beam = ((f32::from(area.width) + 18.) * t * t * (3. - 2. * t)) as i32 - 5;
        for y in 0..area.height {
            let x = beam + i32::from(y % 3) - 1;
            let end = (x - 3).clamp(0, i32::from(area.width)) as u16;
            grid.blit(&settled, Rect::new(0, y, end, 1), 0, y);
            for (offset, ch) in ['░', '▒', '▓', '█', '▓', '▒', '░'].into_iter().enumerate()
            {
                let col = x - 3 + offset as i32;
                if (0..i32::from(area.width)).contains(&col) {
                    let tint = blend(
                        theme.resolve(Token::MotionHead),
                        theme.resolve(Token::TextPrimary),
                        if offset == 3 { 0.65 } else { 0. },
                    );
                    grid.put_char(col as u16, y, base.fg(tint), ch, clusters);
                }
            }
        }
    }
}

fn unfold(grid: &mut Grid, settled: &Grid, pane: Rect, step: u16) {
    for dy in 0..pane.height {
        let y = pane.y + dy;
        let edge = ((u32::from(step - BORDER_START) * 75 / 8 + 1).saturating_sub(u32::from(dy)))
            .min(u32::from(pane.width)) as u16;
        if dy == 0 || dy + 1 == pane.height {
            grid.blit(settled, Rect::new(pane.x, y, edge, 1), pane.x, y);
        } else {
            if edge > 0 {
                grid.blit(settled, Rect::new(pane.x, y, 1, 1), pane.x, y);
            }
            if edge == pane.width {
                let x = pane.x + pane.width - 1;
                grid.blit(settled, Rect::new(x, y, 1, 1), x, y);
            }
            let progress =
                ((f32::from(step) - 45. - f32::from(dy - 1) * 2.025) / 3.3).clamp(0., 1.);
            let width = (f32::from(pane.width.saturating_sub(2)) * progress) as u16;
            grid.blit(settled, Rect::new(pane.x + 1, y, width, 1), pane.x + 1, y);
        }
    }
}

const T: &[u8] = &[0, 1, 2, 3, 4, 7, 12, 17, 22, 27, 32];

const R: &[u8] = &[
    0, 1, 2, 3, 15, 16, 17, 18, 5, 10, 20, 25, 30, 22, 28, 9, 14, 34,
];

const I: &[u8] = &[0, 1, 2, 3, 4, 30, 31, 32, 33, 34, 7, 12, 17, 22, 27];

const G: &[u8] = &[
    1, 2, 3, 4, 31, 32, 33, 34, 5, 10, 15, 20, 25, 18, 19, 24, 29,
];

const M: &[u8] = &[
    0, 5, 10, 15, 20, 25, 30, 6, 12, 17, 8, 4, 9, 14, 19, 24, 29, 34,
];

const A: &[u8] = &[
    1, 2, 3, 15, 16, 17, 18, 19, 5, 10, 20, 25, 30, 9, 14, 24, 29, 34,
];

const K: &[u8] = &[0, 5, 10, 15, 20, 25, 30, 16, 12, 22, 8, 28, 4, 34];

const WORD: [&[u8]; 8] = [T, R, I, G, M, A, R, K];

#[cfg(test)]
mod tests {
    use super::*;
    use trigmark_core::{BaseProvenance, ScanEntry, Status};

    #[test]
    fn scheduler_holds_the_settled_frame_until_the_fourth_second() {
        let start = Instant::now();
        let mut splash = Splash::default();
        for (millis, step) in [
            (0, Some(0)),
            (990, Some(30)),
            (1485, Some(45)),
            (2508, Some(76)),
            (2969, Some(89)),
            (2970, Some(90)),
            (3969, Some(90)),
            (3970, None),
        ] {
            assert_eq!(splash.frame_at(start + Duration::from_millis(millis)), step);
        }
    }

    #[test]
    fn frames_reveal_the_live_tree_before_the_preview_and_adapt_to_terminal_size() {
        let report = ScanReport {
            package_version: "2".into(),
            reviewed_version: Some("1".into()),
            entries: vec![ScanEntry {
                path: ".config/example.conf".into(),
                template: None,
                status: Status::Conflict,
                badge: None,
                base: BaseProvenance::Reviewed,
                volatile: false,
                note: String::new(),
            }],
            backups: vec![],
            ignored: 0,
        };
        let review = TreeScreen::new(&report);
        let frame = |width, height, step| {
            let mut grid = Grid::new(width, height);
            let mut clusters = ClusterTable::new();
            paint(
                &mut grid,
                &mut clusters,
                &ThemeColors::default(),
                step,
                Some(&review),
                Some(&report),
            );
            grid.display_text(&clusters)
        };
        let logo = frame(120, 36, 27);
        assert!(logo.contains('█'));
        assert!(!logo.contains("Tree"));
        let corner = frame(120, 36, 30);
        assert!(corner.contains(line::ROUNDED.top_left));
        assert!(!corner.contains("example.conf"));
        let tree = frame(120, 36, 75);
        assert!(tree.contains("example.conf"));
        assert!(!tree.contains("Preview"));
        assert!(frame(120, 36, 84).contains('▓'));
        let settled = frame(120, 36, LAST);
        for label in ["Preview", "example.conf", "1 drifted", "Update 1 → 2"] {
            assert!(settled.contains(label), "{label}");
        }
        assert!(!settled.contains('▓'));
        let narrow = frame(60, 20, LAST);
        assert!(narrow.contains("Tree") && narrow.contains("example.conf"));
        assert!(!narrow.contains("Preview"));
        assert!(frame(20, 8, 53).contains("TRIGMARK"));
    }
}
