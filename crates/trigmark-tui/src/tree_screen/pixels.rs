use super::*;
use crate::graphite::{self, Cells};
use lunatui_widgets::graphite::Face;

impl TreeScreen {
    pub(crate) fn render_graphite(&self, area: Rect, cx: &mut RenderCx<'_>, cells: &Cells<'_>) {
        let Some(layout) = self.layout(area) else {
            return;
        };
        self.pixel_title(layout.title, cx);
        self.pixel_counts(&layout, cx);
        cells.label(cx, layout.info, Face::Regular);
        self.pixel_rows(layout.tree, cx, cells);
        self.pixel_summary(&layout, cx, cells);
        let theme = cx.theme().clone();
        let bar = cx.token(Token::Surface1);
        graphite::row(cx, layout.hint, bar, |r| {
            for (rect, _, label) in &layout.hints {
                r.key(rect.x - layout.hint.x, rect.width, label, &theme);
            }
        });
    }
    fn pixel_title(&self, rect: Rect, cx: &mut RenderCx<'_>) {
        let theme = cx.theme().clone();
        let color = |t| theme.resolve(t);
        let bg = color(Token::Surface0);
        let bar = color(Token::Surface1);
        let fg = color(Token::TextPrimary);
        graphite::row(cx, rect, bar, |r| {
            let x = r.pill(2, usize::MAX, "Trigmark", bg, color(Token::Accent), None);
            if self.error.is_some() {
                r.text(
                    x + 6,
                    usize::MAX,
                    Face::Regular,
                    "scan failed",
                    color(Token::Fail),
                );
                return;
            }
            let x = r.text(
                x + 6,
                usize::MAX,
                Face::Regular,
                &format!("omarchy-settings {}", self.package_version),
                fg,
            );
            let x = r.pill(
                x + 8,
                usize::MAX,
                &format!("{} drifted", self.view.drifted()),
                color(Token::Warn),
                bar,
                Some(color(Token::Warn)),
            );
            if let Some((from, to)) = &self.pending {
                r.text(
                    x + 8,
                    usize::MAX,
                    Face::Regular,
                    &format!("Update pending review: {from} → {to}"),
                    fg,
                );
            }
        });
    }
    fn pixel_counts(&self, layout: &Layout, cx: &mut RenderCx<'_>) {
        let bg = cx.token(Token::Surface0);
        let fg = cx.token(Token::TextPrimary);
        let bar = cx.token(Token::Surface1);
        for y in layout.title.y + 1..layout.info.y {
            let used = layout
                .counts
                .iter()
                .filter(|(rect, _)| rect.y == y)
                .map(|(rect, _)| rect.x + rect.width)
                .max()
                .unwrap_or(layout.title.x);
            cx.fill(
                Rect::new(
                    used,
                    y,
                    (layout.title.x + layout.title.width).saturating_sub(used),
                    1,
                ),
                Style::new().bg(bar),
                ' ',
            );
        }
        let counts = self.view.counts();
        for (rect, status) in &layout.counts {
            let active = self.view.status_filter() == Some(*status);
            let tint = status_style(cx, Style::new().fg(fg), *status).fg;
            let label = format!(
                "{} {} {}",
                glyph(*status),
                status.label(),
                counts[status_index(*status)]
            );
            graphite::row(cx, *rect, bar, |r| {
                r.pill(
                    1,
                    usize::MAX,
                    &label,
                    if active { bg } else { tint },
                    if active { tint } else { bar },
                    Some(tint),
                );
            });
        }
    }
    fn pixel_rows(&self, area: Rect, cx: &mut RenderCx<'_>, cells: &Cells<'_>) {
        let theme = cx.theme().clone();
        let color = |t| theme.resolve(t);
        let bg = color(Token::Surface0);
        let fg = color(Token::TextPrimary);
        for offset in 0..area.height {
            let rect = Rect::new(area.x, area.y + offset, area.width, 1);
            let index = self.scroll + usize::from(offset);
            if self.panel().is_some() {
                cells.label(cx, rect, Face::Regular);
                continue;
            }
            let Some(item) = self.view.rows().get(index) else {
                cx.fill(rect, Style::new().bg(bg), ' ');
                continue;
            };
            let selected = self.view.selected() == index;
            let (caret, mark, name, detail, tint) = match item.kind {
                RowKind::Dir {
                    expanded,
                    files,
                    drifted,
                } => {
                    let (marked, total) = self.view.dir_marked(item.node);
                    (
                        if expanded { "▾" } else { "▸" },
                        if marked == 0 {
                            " "
                        } else if marked == total {
                            "✓"
                        } else {
                            "−"
                        },
                        format!("{}/", item.name),
                        format!(
                            "{files} {}, {drifted} drifted",
                            if files == 1 { "file" } else { "files" }
                        ),
                        fg,
                    )
                }
                RowKind::File => {
                    let i = item.entry.expect("file row has an entry");
                    let entry = &self.view.entries()[i];
                    let mut detail = format!("{} {}", glyph(entry.status), entry.status.label());
                    if let Some(b) = entry.badge {
                        detail.push_str(" · ");
                        detail.push_str(b.label());
                    }
                    (
                        "",
                        if self.view.is_marked(i) { "✓" } else { " " },
                        item.name.clone(),
                        detail,
                        status_style(cx, Style::new().fg(fg), entry.status).fg,
                    )
                }
            };
            graphite::row(cx, rect, bg, |r| {
                if selected {
                    r.box_fill(1, usize::MAX, color(Token::FocusFill), 5.);
                    r.box_fill(1, 4, color(Token::Accent), 1.);
                }
                let base = 2 + item.depth.saturating_mul(2);
                r.text(r.col(base), r.col(base + 1), Face::Regular, caret, fg);
                r.pill(
                    r.col(base + 2),
                    r.col(base + 5),
                    mark,
                    fg,
                    if selected {
                        color(Token::FocusFill)
                    } else {
                        bg
                    },
                    Some(color(Token::Border)),
                );
                let x = r.text(r.col(base + 6), usize::MAX, Face::Mono, &name, fg);
                r.text(x + 8, usize::MAX, Face::Regular, &detail, tint);
            });
        }
    }
    fn pixel_summary(&self, layout: &Layout, cx: &mut RenderCx<'_>, cells: &Cells<'_>) {
        if self.panel().is_none() {
            if let Some(d) = layout.divider {
                graphite::divider(cx, d);
            }
            if let Some(s) = layout.summary {
                for i in 0..s.height {
                    let rect = Rect::new(s.x, s.y + i, s.width, 1);
                    let text = cells.text(rect);
                    let file = self
                        .view
                        .selected_row()
                        .and_then(|r| r.entry)
                        .map(|e| self.view.entries()[e].path.as_str());
                    let face = if text.ends_with('/')
                        || file == Some(text.trim())
                        || text.starts_with("template:")
                    {
                        Face::Mono
                    } else {
                        Face::Regular
                    };
                    cells.label(cx, rect, face);
                }
            }
        }
    }
}
