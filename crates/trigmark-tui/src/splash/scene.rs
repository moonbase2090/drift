use lunatui_core::{clip_display_prefix, ClusterTable, Grid, Rect, Style};
use lunatui_theme::{Theme, Token};
use lunatui_widgets::{Block, BorderType, RenderCx, Widget};
use trigmark_core::{counts_as_drift, RowKind, ScanReport, Status, TreeView};

use crate::tree_screen::{glyph, status_style, TreeScreen};

fn panel(cx: &mut RenderCx<'_>, rect: Rect, title: &str, base: Style) {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .style(base)
        .border_style(base.fg(cx.token(Token::Border)))
        .title_style(base.fg(cx.token(Token::Accent)))
        .title_inset(1)
        .title(format!(" {title} "))
        .render(rect, cx);
}

fn label(cx: &mut RenderCx<'_>, rect: Rect, offset: u16, text: &str, style: Style) {
    if offset + 1 < rect.height && rect.width > 4 {
        cx.put_str(
            rect.x + 2,
            rect.y + offset,
            clip_display_prefix(text, rect.width - 4),
            style,
        );
    }
}

fn tree(cx: &mut RenderCx<'_>, rect: Rect, view: &TreeView, preview: Option<usize>, base: Style) {
    let column = (u32::from(rect.width) * 2 / 3) as u16;
    let names = Rect::new(rect.x, rect.y, column, rect.height);
    let statuses = Rect::new(rect.x + column, rect.y, rect.width - column, rect.height);
    let muted = base.fg(cx.token(Token::TextMuted));
    label(cx, names, 1, "NAME", muted);
    label(cx, statuses, 1, "STATUS", muted);
    for (index, row) in view
        .rows()
        .iter()
        .take(usize::from(rect.height.saturating_sub(4)))
        .enumerate()
    {
        let offset = index as u16 + 3;
        let indent = " ".repeat(usize::from(row.depth.min(names.width)) * 2);
        let base = if row.entry.is_some() && row.entry == preview {
            let selected = base.bg(cx.token(Token::FocusFill));
            cx.fill(
                Rect::new(rect.x + 1, rect.y + offset, rect.width - 2, 1),
                selected,
                ' ',
            );
            selected
        } else {
            base
        };
        let (name, status, style) = match &row.kind {
            RowKind::Dir {
                expanded,
                files,
                drifted,
            } => (
                format!(
                    "{indent}{} {}/",
                    if *expanded { "▾" } else { "▸" },
                    row.name
                ),
                format!(
                    "{files} {} · {drifted} drifted",
                    if *files == 1 { "file" } else { "files" }
                ),
                muted,
            ),
            RowKind::File => {
                let entry = &view.entries()[row.entry.expect("file row has an entry")];
                (
                    format!("{indent}  {}", row.name),
                    format!("{} {}", glyph(entry.status), entry.status.label()),
                    status_style(cx, base, entry.status),
                )
            }
        };
        label(cx, names, offset, &name, base);
        label(cx, statuses, offset, &status, style);
    }
}

fn preview(cx: &mut RenderCx<'_>, rect: Rect, view: &TreeView, focus: Option<usize>, base: Style) {
    panel(cx, rect, "Preview", base);
    if let Some(entry) = focus.map(|idx| &view.entries()[idx]) {
        label(cx, rect, 1, &entry.path, base);
        label(
            cx,
            rect,
            2,
            &format!("{} {}", glyph(entry.status), entry.status.label()),
            status_style(cx, base, entry.status),
        );
    }
    label(cx, rect, 4, "SUMMARY", base.fg(cx.token(Token::TextMuted)));
    let counts = view.counts();
    let max = counts.into_iter().max().unwrap_or(0).max(1);
    for (i, (status, count)) in Status::ALL.into_iter().zip(counts).enumerate() {
        let styled = status_style(cx, base, status);
        let row = 5 + i as u16;
        label(
            cx,
            rect,
            row,
            &format!("{} {:<16}", glyph(status), status.label()),
            styled,
        );
        if row + 1 < rect.height && rect.width >= 30 {
            let width = (usize::from(rect.width - 27) * count / max) as u16;
            cx.fill(
                Rect::new(rect.x + 21, rect.y + row, width, 1),
                base.bg(styled.fg),
                ' ',
            );
            let text = count.to_string();
            cx.put_str(
                rect.x + rect.width - 2 - text.len() as u16,
                rect.y + row,
                &text,
                styled,
            );
        }
    }
    if let Some(entry) = focus.map(|idx| &view.entries()[idx]) {
        label(cx, rect, 12, "DETAILS", base.fg(cx.token(Token::TextMuted)));
        let text = entry.status.explain();
        let width = rect.width.saturating_sub(4);
        let mut rest = text;
        for line in 13..rect.height.saturating_sub(1) {
            if rest.is_empty() {
                break;
            }
            let fit = clip_display_prefix(rest, width);
            let split = if fit.len() == rest.len() {
                fit.len()
            } else {
                fit.rfind(' ').unwrap_or(fit.len())
            };
            label(cx, rect, line, &rest[..split], base);
            rest = rest[split..].trim_start();
        }
    }
}

pub(super) fn settle(
    grid: &mut Grid,
    clusters: &mut ClusterTable,
    theme: &Theme,
    review: Option<&TreeScreen>,
    report: Option<&ScanReport>,
) -> Rect {
    let (w, h) = (grid.width(), grid.height());
    if w < 36 || h < 14 {
        return Rect::new(0, 0, 0, 0);
    }
    let top = if h >= 24 { 5 } else { 3 };
    let bottom = (u32::from(h) * 2 / 3) as u16;
    let pane_width = if w >= 72 {
        (u32::from(w) * 3 / 5) as u16 - 2
    } else {
        w - 2
    };
    let pane = Rect::new(1, top, pane_width, bottom - top);
    let base = Style::new()
        .bg(theme.resolve(Token::Surface0))
        .fg(theme.resolve(Token::TextPrimary));
    let mut cx = RenderCx::new(grid, clusters, theme);
    cx.fill(Rect::new(0, 1, w, h - 2), base, ' ');
    panel(&mut cx, pane, "Tree", base);
    let Some(view) = review.map(TreeScreen::view) else {
        return pane;
    };
    let focus = view
        .selected_row()
        .and_then(|row| row.entry)
        .or_else(|| {
            view.entries()
                .iter()
                .position(|entry| entry.status == Status::Conflict)
        })
        .or_else(|| {
            view.entries()
                .iter()
                .position(|entry| counts_as_drift(entry.status))
        });
    tree(&mut cx, pane, view, focus, base);
    if w >= 72 {
        preview(
            &mut cx,
            Rect::new(pane.width + 3, top, w - pane.width - 4, pane.height),
            view,
            focus,
            base,
        );
    }
    let update = Rect::new(1, bottom + 1, w - 2, h - bottom - 2);
    let title = report
        .and_then(|r| {
            r.reviewed_version
                .as_ref()
                .map(|v| format!("Update {v} → {}", r.package_version))
        })
        .unwrap_or_else(|| "Update".into());
    panel(&mut cx, update, &title, base);
    if let Some(report) = report {
        cx.fill(Rect::new(0, 0, w, 1), base, ' ');
        cx.put_str(
            1,
            0,
            " ◆ Trigmark ",
            base.bg(cx.token(Token::Accent))
                .fg(cx.token(Token::Surface0)),
        );
        let version = format!("omarchy-settings {}", report.package_version);
        cx.put_str(
            16,
            0,
            clip_display_prefix(&version, w.saturating_sub(16)),
            base,
        );
        let x = 18 + lunatui_core::width(&version);
        if x + 14 < usize::from(w) {
            cx.put_str(
                x as u16,
                0,
                &format!(" {} drifted ", view.drifted()),
                base.bg(cx.token(Token::FocusFill)),
            );
        }
        if report.update_pending() {
            cx.put_str(
                1,
                1,
                &format!(
                    "Update pending review: {} → {}",
                    report.reviewed_version.as_deref().unwrap_or_default(),
                    report.package_version
                ),
                base,
            );
        }
    }
    let mut x = 1;
    for (status, count) in Status::ALL.into_iter().zip(view.counts()) {
        let text = format!(" ● {} {count} ", status.label());
        let width = lunatui_core::width(&text) as u16;
        if x + width >= w {
            break;
        }
        let style = status_style(&cx, base, status);
        cx.put_str(
            x,
            top - 2,
            &text,
            style.bg(super::blend(base.bg, style.fg, 0.14)),
        );
        x += width + 1;
    }
    if let Some(report) = report {
        for (i, entry) in report
            .entries
            .iter()
            .filter(|e| counts_as_drift(e.status))
            .take(usize::from(update.height.saturating_sub(2)))
            .enumerate()
        {
            let text = format!(
                "{} {}  {}",
                glyph(entry.status),
                entry.path,
                entry.status.label()
            );
            let style = status_style(&cx, base, entry.status);
            label(&mut cx, update, i as u16 + 1, &text, style);
        }
    }
    pane
}
