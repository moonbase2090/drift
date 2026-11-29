use lunatui_core::{Color, Grid, Rect};
use lunatui_theme::Token;
use lunatui_widgets::graphite::{Face, Rect as Pixels};
use lunatui_widgets::{PixelCx, RenderCx};

pub(crate) fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = area.width.saturating_sub(4).min(width);
    let height = area.height.saturating_sub(2).min(height);
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}

pub(crate) struct Card<'a, 'b> {
    px: &'a mut PixelCx<'b>,
    pub text: Color,
    pub accent: Color,
    pub surface: Color,
    pub ok: Color,
    pub fail: Color,
    pub warn: Color,
}

pub(crate) fn dim_text(grid: &mut Grid, area: Rect) {
    for y in area.y..area.y.saturating_add(area.height) {
        for x in area.x..area.x.saturating_add(area.width) {
            if let Some(cell) = grid.get(x, y) {
                let style = cell.style();
                let ink = match style.fg {
                    Color::Rgb(r, g, b) => Color::Rgb(r / 3, g / 3, b / 3),
                    _ => Color::Rgb(70, 70, 76),
                };
                grid.set_style(Rect::new(x, y, 1, 1), style.fg(ink));
            }
        }
    }
}

pub(crate) fn paint(
    cx: &mut RenderCx<'_>,
    area: Rect,
    bounds: Rect,
    contents: impl FnOnce(&mut Card<'_, '_>),
) -> bool {
    if bounds.width < 16 || bounds.height < 4 {
        return false;
    }
    let text = cx.token(Token::TextPrimary);
    let accent = cx.token(Token::Accent);
    let surface = cx.token(Token::Surface1);
    let ok = cx.token(Token::Ok);
    let fail = cx.token(Token::Fail);
    let warn = cx.token(Token::Warn);
    let black = Color::Rgb(0, 0, 0);
    let painted = cx.replace_with_pixels(bounds, |px| {
        let w = px.width() as usize;
        let h = px.height() as usize;
        let panel = Pixels {
            x: 2,
            y: 1,
            w: w.saturating_sub(6),
            h: h.saturating_sub(6),
        };
        let radius = f32::from(px.cell_size().height_px()) * 0.35;
        for offset in 1..=3 {
            px.fill_rect_with_opacity(
                Pixels {
                    x: panel.x + offset,
                    y: panel.y + offset,
                    ..panel
                },
                radius,
                black,
                0.18,
            );
        }
        px.fill_rect(panel, radius, surface);
        px.stroke_rect(panel, radius, 1., accent);
        contents(&mut Card {
            px,
            text,
            accent,
            surface,
            ok,
            fail,
            warn,
        });
    });
    if painted {
        cx.blend_backdrop(area, 0.60, black);
    }
    painted
}

impl Card<'_, '_> {
    fn rect(&self, x: u16, row: u16, width: u16) -> Pixels {
        let cell = self.px.cell_size();
        let cw = usize::from(cell.width_px());
        let ch = usize::from(cell.height_px());
        Pixels {
            x: usize::from(x) * cw,
            y: usize::from(row) * ch + 1,
            w: usize::from(width) * cw,
            h: ch.saturating_sub(2),
        }
    }

    pub fn label(&mut self, x: u16, row: u16, width: u16, face: Face, value: &str, color: Color) {
        let rect = self.rect(x, row, width);
        let size = rect.h as f32 * 0.77;
        let text = self.px.fit(face, size, value, rect.w as f32);
        let baseline = rect.y as f32 + rect.h as f32 * 0.76;
        self.px
            .text(face, size, (rect.x as f32, baseline), &text, color);
    }

    pub fn tint(&mut self, x: u16, row: u16, width: u16, color: Color, alpha: f32) {
        let rect = self.rect(x, row, width);
        self.px.fill_rect_with_opacity(rect, 4., color, alpha);
    }

    pub fn focus(&mut self, row: u16, width: u16) {
        self.tint(1, row, width, self.accent, 0.17);
        let rect = self.rect(1, row, 1);
        self.px.fill_rect(Pixels { w: 2, ..rect }, 1., self.accent);
    }

    pub fn pill(&mut self, x: u16, row: u16, width: u16, value: &str, active: bool) {
        let rect = self.rect(x, row, width);
        let radius = rect.h as f32 * 0.5;
        let color = if active {
            self.px.fill_rect(rect, radius, self.accent);
            self.surface
        } else {
            self.px.stroke_rect(rect, radius, 1., self.accent);
            self.text
        };
        self.label(
            x + 1,
            row,
            width.saturating_sub(1),
            Face::SemiBold,
            value,
            color,
        );
    }
}
