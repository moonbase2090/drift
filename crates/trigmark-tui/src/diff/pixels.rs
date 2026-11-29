use super::*;
use crate::graphite::{self, Cells};
use lunatui_widgets::graphite::Face;

impl DiffScreen {
    pub(crate) fn render_graphite(&self, area: Rect, cx: &mut RenderCx<'_>, cells: &Cells<'_>) {
        let (header, body, footer) = regions(area);
        let theme = cx.theme().clone();
        let bg = cx.token(Token::Surface0);
        let bar = cx.token(Token::Surface1);
        let fg = cx.token(Token::TextPrimary);
        let title = cells.text(header);
        graphite::row(cx, header, bar, |r| {
            let mut x = r.pill(2, usize::MAX, "Diff", bg, theme.resolve(Token::Ok), None) + 5;
            let end = self
                .chips
                .first()
                .map_or(usize::MAX, |c| r.col(c.x - header.x));
            let prefix = clip_display_prefix(
                &title,
                self.chips.first().map_or(header.width, |c| c.x - header.x),
            )
            .trim_start_matches("Diff")
            .trim();
            let rest = if let Some(path) = self
                .title
                .as_ref()
                .filter(|path| prefix.starts_with(path.as_str()))
            {
                x = r.text(x, end, Face::Mono, path, fg) + 5;
                prefix[path.len()..].trim_start()
            } else {
                prefix
            };
            r.text(x, end, Face::Regular, rest, fg);
            for (chip, (_, label)) in self.chips.iter().zip(CHOICE_CHIPS) {
                let label = label.trim_start();
                r.key(chip.x - header.x, label.len() as u16, label, &theme);
            }
        });
        let content = self.content_body(body);
        for y in body.y..content.y {
            cells.label(cx, Rect::new(body.x, y, body.width, 1), Face::Regular);
        }
        match self.effective() {
            Layout::Four => {
                let layout = self.tree.layout(content);
                for (pane, name) in layout.panes.iter().zip(PANES) {
                    self.pixel_pane(name, pane.rect, cx, cells);
                }
                for d in layout.dividers {
                    graphite::divider(cx, d.rect);
                }
            }
            Layout::Two => {
                let (top, result) = split_strip(content);
                let (ours, theirs) = split_pair(top);
                self.pixel_pane("ours", ours, cx, cells);
                self.pixel_pane("theirs", theirs, cx, cells);
                if top.width > 2 {
                    graphite::divider(cx, Rect::new(ours.x + ours.width, top.y, 1, top.height));
                }
                if !self.two_way {
                    self.pixel_pane("result", result, cx, cells);
                }
            }
            Layout::Stacked if self.two_way => {
                let height = (content.height / 2).max(1).min(content.height);
                self.pixel_pane(
                    "ours",
                    Rect::new(content.x, content.y, content.width, height),
                    cx,
                    cells,
                );
                self.pixel_pane(
                    "theirs",
                    Rect::new(
                        content.x,
                        content.y + height,
                        content.width,
                        content.height - height,
                    ),
                    cx,
                    cells,
                );
            }
            Layout::Stacked => self.pixel_pane("stacked", content, cx, cells),
        }
        graphite::row(cx, footer, bar, |r| {
            for (rect, i) in hint_cells(footer) {
                r.key(rect.x - footer.x, rect.width, HINTS[i].0, &theme);
            }
        });
    }
    fn pixel_pane(&self, name: &str, area: Rect, cx: &mut RenderCx<'_>, cells: &Cells<'_>) {
        if area.width == 0 || area.height == 0 {
            return;
        }
        let heading = Rect::new(area.x, area.y, area.width, 1);
        let label = cells.text(heading);
        let tint = if name == "result" {
            Token::Ok
        } else if name == "theirs" {
            Token::FocusRing
        } else {
            Token::Accent
        };
        let tint = cx.token(tint);
        let bar = cx.token(Token::Surface1);
        graphite::row(cx, heading, bar, |r| {
            if name == self.focused() {
                r.pill(3, usize::MAX, &label, bar, tint, None);
            } else {
                r.pill(3, usize::MAX, &label, tint, bar, Some(tint));
            }
        });
        for y in area.y + 1..area.y + area.height {
            code_row(cx, Rect::new(area.x, y, area.width, 1), cells);
        }
    }
}

fn code_row(cx: &mut RenderCx<'_>, rect: Rect, cells: &Cells<'_>) {
    let fg = cx.token(Token::TextPrimary);
    let muted = cx.token(Token::TextMuted);
    let bg = cx.token(Token::Surface0);
    let base = cells.grid.get(0, 0).map(|c| c.style().bg).unwrap_or(bg);
    let mut words = Vec::new();
    let mut fills = Vec::new();
    let mut x = 0;
    while x < rect.width {
        let start = x;
        let style = cells.grid.get(rect.x + x, rect.y).unwrap().style();
        x += 1;
        while x < rect.width && cells.grid.get(rect.x + x, rect.y).unwrap().style() == style {
            x += 1;
        }
        if style.bg != base && matches!(style.bg, Color::Rgb(..)) {
            if let Some((_, end, _)) = fills
                .last_mut()
                .filter(|(_, end, color)| *end == start && *color == style.bg)
            {
                *end = x;
            } else {
                fills.push((start, x, style.bg));
            }
        }
        let text = cells.text(Rect::new(rect.x + start, rect.y, x - start, 1));
        if !text.is_empty() {
            let ink = match style.fg {
                _ if style.attrs.dim() => muted,
                HIGHLIGHT => fg,
                Color::Rgb(..) => style.fg,
                _ => fg,
            };
            words.push((start, x, text, ink));
        }
    }
    if words.is_empty() && fills.is_empty() {
        cx.fill(rect, Style::new().bg(bg), ' ');
        return;
    }
    graphite::row(cx, rect, bg, |r| {
        if let Some((_, _, base)) = fills.iter().max_by_key(|(start, end, _)| end - start) {
            r.box_fill(1, r.col(rect.width).saturating_sub(1), *base, 4.);
        }
        for (start, end, color) in fills {
            r.box_fill(r.col(start) + 1, r.col(end).saturating_sub(1), color, 4.);
        }
        for (start, end, text, ink) in words {
            r.text(r.col(start), r.col(end), Face::Mono, &text, ink);
        }
    });
}
