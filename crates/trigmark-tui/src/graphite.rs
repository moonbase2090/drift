use lunatui_core::{ClusterTable, Color, DecodedGlyph, Grid, Rect, Style};
use lunatui_theme::{Theme, Token};
use lunatui_widgets::{
    graphite::{Face, Rect as Pixels},
    PixelCx, RenderCx,
};

use crate::diff_palette::{colors_path, parse_hex, theme_for, variant_from_colors};

pub(crate) fn theme() -> Theme {
    let source = colors_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default();
    let mut theme = theme_for(variant_from_colors(&source));
    for line in source.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let token = match key.trim() {
            "background" => Token::Surface0,
            "lighter_background" => Token::Surface1,
            "foreground" => Token::TextPrimary,
            "light_foreground" => Token::TextMuted,
            "selection" => Token::FocusFill,
            "muted" => Token::Border,
            "accent" => Token::Accent,
            "green" => Token::Ok,
            "red" => Token::Fail,
            "yellow" => Token::Warn,
            "magenta" => Token::FocusRing,
            _ => continue,
        };
        if let Some([r, g, b]) = parse_hex(value) {
            theme.set_token(token, Color::Rgb(r, g, b));
        }
    }
    theme
}

// Pixel coordinates within a single terminal row. All horizontal hit regions come
// from the same cell rectangles used by the input handlers.
pub(crate) struct Row<'a, 'b> {
    px: &'a mut PixelCx<'b>,
    cw: usize,
    h: usize,
    w: usize,
}

impl<'a, 'b> Row<'a, 'b> {
    fn new(px: &'a mut PixelCx<'b>, bg: Color) -> Self {
        let (w, h) = (px.width() as usize, px.height() as usize);
        let cw = usize::from(px.cell_size().width_px());
        px.fill_rect(Pixels { x: 0, y: 0, w, h }, 0., bg);
        Self { px, cw, h, w }
    }

    pub fn col(&self, cell: u16) -> usize {
        usize::from(cell) * self.cw
    }
    fn size(&self, face: Face) -> f32 {
        match face {
            Face::Mono => (self.cw as f32 / 0.6).min(self.h as f32 * 0.82),
            _ => self.h as f32 * 0.65,
        }
    }
    pub fn text(&mut self, x: usize, end: usize, face: Face, label: &str, color: Color) -> usize {
        let size = self.size(face);
        let available = end.min(self.w).saturating_sub(x);
        let shown = self.px.fit(face, size, label, available as f32);
        let width = self.px.measure(face, size, &shown).ceil() as usize;
        let baseline = (self.h as f32 + size * 0.66) / 2.;
        self.px
            .text(face, size, (x as f32, baseline), &shown, color);
        x + width
    }
    pub fn box_fill(&mut self, x: usize, end: usize, fill: Color, radius: f32) {
        self.px.fill_rect(
            Pixels {
                x,
                y: 1,
                w: end.min(self.w).saturating_sub(x),
                h: self.h.saturating_sub(2),
            },
            radius,
            fill,
        );
    }
    pub fn pill(
        &mut self,
        x: usize,
        end: usize,
        label: &str,
        fg: Color,
        bg: Color,
        outline: Option<Color>,
    ) -> usize {
        let pad = (self.h / 4).max(1);
        let size = self.size(Face::SemiBold);
        let width = self.px.measure(Face::SemiBold, size, label).ceil() as usize + pad * 2;
        let end = (x + width).min(end).min(self.w);
        let rect = Pixels {
            x,
            y: 1,
            w: end.saturating_sub(x),
            h: self.h.saturating_sub(2),
        };
        let radius = self.h as f32 * 0.35;
        self.px.fill_rect(rect, radius, bg);
        if let Some(color) = outline {
            self.px.stroke_rect(rect, radius, 1., color);
        }
        self.text(x + pad, end.saturating_sub(pad), Face::SemiBold, label, fg);
        end
    }
    pub fn key(&mut self, start: u16, width: u16, label: &str, theme: &Theme) {
        let Some((key, name)) = label.trim_start_matches('[').split_once(']') else {
            return;
        };
        let x = self.col(start);
        let end = self.col(start.saturating_add(width));
        let fg = theme.resolve(Token::TextPrimary);
        let after = self.pill(
            x + 1,
            end,
            key,
            fg,
            theme.resolve(Token::FocusFill),
            Some(theme.resolve(Token::Border)),
        );
        self.text(after + 3, end, Face::Regular, name.trim_start(), fg);
    }
}

pub(crate) fn row(
    cx: &mut RenderCx<'_>,
    area: Rect,
    bg: Color,
    draw: impl FnOnce(&mut Row<'_, '_>),
) {
    cx.replace_with_pixels(area, |px| draw(&mut Row::new(px, bg)));
}

pub(crate) fn divider(cx: &mut RenderCx<'_>, area: Rect) {
    let bg = cx.token(Token::Surface0);
    let border = cx.token(Token::Border);
    cx.replace_with_pixels(area, |px| {
        let (w, h) = (px.width() as usize, px.height() as usize);
        px.fill_rect(Pixels { x: 0, y: 0, w, h }, 0., bg);
        let rule = if area.width == 1 {
            Pixels {
                x: w / 2,
                y: 0,
                w: 1,
                h,
            }
        } else {
            Pixels {
                x: 0,
                y: h / 2,
                w,
                h: 1,
            }
        };
        px.fill_rect(rule, 0., border);
    });
}

// Pixel composition needs a concrete backdrop even when a terminal omits its
// OSC 11 reply. Keep the glyphs and foreground attributes in the fallback.
pub(crate) fn backdrop(grid: &mut Grid, area: Rect, theme: &Theme, cell_surface: Color) {
    let bg = theme.resolve(Token::Surface0);
    for y in area.y..area.y.saturating_add(area.height) {
        for x in area.x..area.x.saturating_add(area.width) {
            if let Some(cell) = grid.get(x, y) {
                let style = cell.style();
                if style.bg == Color::Default || style.bg == cell_surface {
                    grid.set_style(Rect::new(x, y, 1, 1), style.bg(bg));
                }
            }
        }
    }
}

pub(crate) struct Cells<'a> {
    pub grid: &'a Grid,
    pub clusters: &'a ClusterTable,
}
impl Cells<'_> {
    pub fn text(&self, rect: Rect) -> String {
        let mut text = String::new();
        for x in rect.x..rect.x.saturating_add(rect.width) {
            if let Some(c) = self.grid.get(x, rect.y) {
                match c.glyph().decode() {
                    DecodedGlyph::Inline(ch) => text.push(ch),
                    DecodedGlyph::Cluster(id) => {
                        text.push_str(self.clusters.cluster_text(id).unwrap_or("�"))
                    }
                    DecodedGlyph::Continuation => {}
                }
            }
        }
        text.truncate(text.trim_end().len());
        text
    }
    pub fn label(&self, cx: &mut RenderCx<'_>, rect: Rect, face: Face) {
        let bg = cx.token(Token::Surface0);
        let text = self.text(rect);
        if text.is_empty() {
            cx.fill(rect, Style::new().bg(bg), ' ');
            return;
        }
        let fg = cx.token(Token::TextPrimary);
        row(cx, rect, bg, |r| {
            r.text(1, usize::MAX, face, &text, fg);
        });
    }
}

#[cfg(test)]
mod tests;
