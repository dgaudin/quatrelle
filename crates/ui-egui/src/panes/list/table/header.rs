// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The table's headings: a click arranges the list by a column, a drag between two makes one
//! wider or narrower.

use super::*;

/// The table's headings: a click arranges the list by that column, again turns it round, with
/// an arrow saying which way; a right-click, on a heading or beside them, chooses the columns
/// (#345).
#[allow(clippy::too_many_arguments)]
pub(crate) fn table_header(
    s: &Session,
    t: &theme::Tokens,
    ui: &mut Ui,
    cols: &[(Col, f32, f32)],
    sent_view: bool,
    widths: &mut ColumnWidths,
    acts: &mut Vec<Action>,
) {
    let (r, beside) = ui.allocate_exact_size(vec2(ui.available_width(), TABLE_HEADER_H), Sense::click());
    beside.context_menu(|ui| columns_menu(ui, s, widths, acts));
    let p = ui.painter_at(r);
    bottom_line(&p, r, 0.0, t.border);
    for &(c, x0, x1) in cols {
        let cell = Rect::from_x_y_ranges(r.min.x + x0..=r.min.x + x1, r.y_range());
        let arrange = column_arrange(c, sent_view);
        let resp = ui.interact(cell, ui.scope_id().with(("col", c as u8)), Sense::click());
        if arrange.is_some() && resp.hovered() {
            p.rect_filled(cell, 0.0, t.hover);
        }
        if x0 > 50.0 {
            p.line_segment([cell.left_top() + vec2(0.0, 5.0), cell.left_bottom() - vec2(0.0, 5.0)], egui::Stroke::new(1.0, t.border));
        }
        let active = arrange.filter(|a| *a == s.prefs.arrange);
        // Which way the list runs by it: its own order (names A to Z, the newest, the biggest
        // or the flagged first), or turned round.
        let ascending = active.map(|a| rising(a) != s.prefs.reverse_sort);
        let name = column_name(c, sent_view);
        // To a screen reader each heading is a button: its name, and how the list is sorted by it.
        let said = match ascending {
            Some(true) => tf!("{column}, sorted ascending", column = name),
            Some(false) => tf!("{column}, sorted descending", column = name),
            None => name.to_string(),
        };
        widgets::named(ui, &resp, &said, true, None);
        let color = if active.is_some() { t.text } else { t.dim };
        match c {
            Col::Attach => icons::paint(&p, icons::centered(cell, 13.0), Icon::Attach, color),
            Col::Flag => icons::paint(&p, icons::centered(cell, 13.0), Icon::Flag, color),
            Col::Icon => {}
            Col::Importance => {
                p.text(cell.center(), egui::Align2::CENTER_CENTER, "!", theme::bold(12.0), color);
            }
            _ => {
                let font = if active.is_some() { theme::bold(12.0) } else { theme::regular(12.0) };
                let g = p.layout_no_wrap(name.to_string(), font, color);
                let w = g.size().x;
                p.with_clip_rect(cell.shrink2(vec2(4.0, 0.0))).galley(egui::pos2(cell.min.x + 6.0, cell.center().y - g.size().y / 2.0), g, color);
                if let Some(up) = ascending {
                    p.text(
                        egui::pos2((cell.min.x + 12.0 + w).min(cell.max.x - 8.0), cell.center().y),
                        egui::Align2::LEFT_CENTER,
                        if up { "▲" } else { "▼" },
                        theme::regular(9.0),
                        t.dim,
                    );
                }
            }
        }
        resp.context_menu(|ui| columns_menu(ui, s, widths, acts));
        if let Some(a) = arrange
            && resp.on_hover_text(tf!("Arrange by: {field}", field = tl!(a.label()))).clicked()
        {
            if active.is_some() {
                acts.push(Action::Run("view.reverseSort", json!({})));
            } else {
                acts.push(Action::Run("view.arrange", json!({"by": a.code()})));
            }
        }
    }
    // Above the headings (registered last, so it wins the hover at an edge).
    // The edges between headings resize the columns, dragged (a double-click sets it back).
    for &(c, x0, x1) in cols {
        let current = x1 - x0;
        let Some((slot, (lo, hi), sign)) = widths.slot(c) else { continue };
        let edge = r.min.x + if sign > 0.0 { x1 } else { x0 };
        let grip = Rect::from_x_y_ranges(edge - 3.0..=edge + 3.0, r.y_range());
        let resp =
            ui.interact(grip, ui.scope_id().with(("col-edge", c as u8)), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        if resp.dragged() {
            let dx = resp.drag_delta().x * sign;
            *slot = Some((slot.unwrap_or(current) + dx).clamp(lo, hi));
        }
        if resp.double_clicked() {
            *slot = None;
        }
        if resp.hovered() || resp.dragged() {
            p.line_segment([egui::pos2(edge, r.min.y + 3.0), egui::pos2(edge, r.max.y - 3.0)], egui::Stroke::new(2.0, t.accent));
        }
    }
}

/// A column's name, in the interface's language: in its heading, to a screen reader, in the
/// columns menu.
pub(super) fn column_name(c: Col, sent_view: bool) -> &'static str {
    match c {
        Col::Importance => tl!("Importance"),
        Col::Icon => tl!("Message icon"),
        Col::Attach => tl!("Attachments"),
        Col::Who => tl!(if sent_view { "To" } else { "From" }),
        Col::Subject => tl!("Subject"),
        Col::Received => tl!("Received"),
        Col::Size => tl!("Size"),
        Col::Categories => tl!("Categories"),
        Col::Flag => tl!("Flag status"),
    }
}

/// Whether the list arranged by `a`, not turned round, runs ascending: names A to Z (and what a
/// message is, mail first); the date, the size, the flag, the paperclip and the importance run
/// from the most (the newest, the biggest, flagged…) down.
fn rising(a: quatrelle_engine::Arrange) -> bool {
    use quatrelle_engine::Arrange as A;
    match a {
        A::From | A::To | A::Subject | A::Categories | A::Account | A::Type => true,
        A::Date | A::Size | A::Flag | A::Attachments | A::Importance => false,
    }
}

/// The table's columns, each shown or left out (as View › Add columns), and Reset column widths
/// (#345): the header's right-click menu, and the list's By Date menu's Columns, for the keyboard.
pub(crate) fn columns_menu(ui: &mut Ui, s: &Session, widths: &mut ColumnWidths, acts: &mut Vec<Action>) {
    crate::dialogs::mail_column_menu(ui, s, acts);
    ui.separator();
    if ui.add_enabled(*widths != ColumnWidths::default(), egui::Button::new(tl!("Reset column widths")).frame(false)).clicked() {
        *widths = ColumnWidths::default();
        ui.close();
    }
}
