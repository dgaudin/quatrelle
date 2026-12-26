// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The message list as it's arranged: the Arrange by menu above it (with the table's columns),
//! and the headings between its rows, a click collapsing one (its mail hidden under it) or
//! expanding it again.

use super::*;

/// A date (or other) heading between the rows: an arrow before it, pointing down while its mail
/// shows, right while it's collapsed.
fn heading(ui: &Ui, t: &theme::Tokens, r: Rect, text: &str, table: bool, collapsed: bool) {
    let arrow = if collapsed { Icon::ChevronRight } else { Icon::ChevronDown };
    if table {
        icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 14.0, r.center().y), vec2(10.0, 10.0)), arrow, t.dim);
        ui.painter().text(r.left_center() + vec2(24.0, 0.0), egui::Align2::LEFT_CENTER, text, theme::bold(12.0), t.dim);
        ui.painter().line_segment([r.left_bottom(), r.right_bottom()], egui::Stroke::new(1.0, t.border.gamma_multiply(0.6)));
    } else {
        icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 18.0, r.bottom() - 15.0), vec2(10.0, 10.0)), arrow, t.dim);
        ui.painter().text(r.left_bottom() + vec2(28.0, -8.0), egui::Align2::LEFT_BOTTOM, text, theme::bold(12.5), t.dim);
    }
}

/// A heading row: `raw` is the heading as the list names it (before translation), `text` as
/// shown. A click collapses it or expands it again.
#[allow(clippy::too_many_arguments)]
pub(super) fn heading_row(ui: &mut Ui, s: &Session, t: &theme::Tokens, r: Rect, raw: &str, text: &str, table: bool, acts: &mut Vec<Action>) {
    let collapsed = s.heading_collapsed(raw);
    let resp = ui.interact(r, ui.scope_id().with(("list-heading", raw)), Sense::click());
    widgets::named(ui, &resp, text, true, Some(!collapsed));
    if resp.hovered() {
        ui.painter().rect_filled(r, 0.0, t.hover_row);
    }
    heading(ui, t, r, text, table, collapsed);
    let tip = if collapsed { tl!("Show the mail under this heading") } else { tl!("Hide the mail under this heading") };
    if resp.on_hover_text(tip).clicked() {
        acts.push(Action::Run("list.collapse", json!({"heading": raw})));
    }
}

/// Arrange the list by…, as a menu (the list's own); in the table (`columns`), its Columns too
/// (#345), as the header's right-click has them.
pub(crate) fn arrange_menu(ui: &mut Ui, s: &Session, columns: bool, acts: &mut Vec<Action>) {
    let now = s.arrange();
    // Those a column added gives only while the list is arranged so.
    for a in quatrelle_engine::Arrange::EVERY.into_iter().filter(|a| *a == now || quatrelle_engine::Arrange::ALL.contains(a)) {
        if ui.selectable_label(now == a, tl!(a.label())).clicked() {
            acts.push(Action::Run("view.arrange", json!({"by": a.code()})));
            ui.close();
        }
    }
    ui.separator();
    if ui.selectable_label(s.reverse_sort(), tl!("Reverse sort")).clicked() {
        acts.push(Action::Run("view.reverseSort", json!({})));
        ui.close();
    }
    if ui.button(tl!("Conditional formatting…")).clicked() {
        acts.push(Action::Dialog(crate::dialogs::Dialog::Formatting));
        ui.close();
    }
    if columns {
        ui.separator();
        ui.menu_button(tl!("Columns"), |ui| columns_menu(ui, s, acts));
    }
}
