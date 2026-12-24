// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The ribbon's small buttons: an icon and a name on one line, stacked three to a column beside
//! the large ones (Ignore and Clean up beside Delete, the View tab's arrangements), as Outlook's
//! ribbon stacks its small buttons. Small already, they stay in their stack when their group is
//! drawn compact, and the stack's width counts in the group's either way.

use super::*;

/// Small ribbon items stacked in a column (up to three: [`small_button`]s, a box to type in),
/// their column's width counted in the group's, drawn large or compact ([`GroupFit`]).
pub fn small_stack(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let before = ui.cursor().min.x;
    stack(ui, add);
    let width = ui.cursor().min.x - before;
    ui.ctx().data_mut(|d| {
        let f = d.get_temp_mut_or_default::<GroupFit>(group_fit_id());
        if f.active {
            f.fixed += width.max(0.0);
        }
    });
}

/// A small ribbon button, greyed out when it can't be used.
pub fn small_button(ui: &mut Ui, icon: Icon, label: &str, t: &Tokens, enabled: bool) -> Response {
    small_item(ui, icon, label, t, if enabled { Big::Plain } else { Big::Off })
}

/// The ▾ beside a small ribbon button, for its menu of more choices.
pub fn small_more(ui: &mut Ui, tip: &str, t: &Tokens) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(16.0, SMALL_H), Sense::click());
    named(ui, &resp, tl!(tip), true, None);
    if resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, t.hover);
    }
    icons::paint(ui.painter(), icons::centered(rect, 10.0), Icon::ChevronDown, if resp.hovered() { t.text } else { t.dim });
    resp.on_hover_text(tl!(tip))
}

/// A small ribbon button that stays lit while it's on (the arrangement chosen, Reverse sort).
pub fn small_toggle(ui: &mut Ui, icon: Icon, label: &str, t: &Tokens, on: bool) -> Response {
    small_item(ui, icon, label, t, if on { Big::On } else { Big::Plain })
}

fn small_item(ui: &mut Ui, icon: Icon, label: &str, t: &Tokens, kind: Big) -> Response {
    let label = tl!(label);
    let text = if kind == Big::Off { t.quiet_text() } else { t.text };
    let line = ui.painter().layout_no_wrap(label.to_string(), theme::regular(12.5), text);
    let w = line.size().x + 30.0;
    let (_, rect) = ui.allocate_space(vec2(w, SMALL_H));
    small(ui, icon, line, t, kind, rect)
}

/// A checkbox whose words wrap: the box beside their first line (egui's centred it on all of
/// them, two lines of German put it between them), a click on the words ticking it too.
pub fn checkbox_wrapped(ui: &mut Ui, on: &mut bool, text: &str) -> Response {
    ui.horizontal_top(|ui| {
        let mut r = ui.checkbox(on, "");
        let words = ui.add(egui::Label::new(text).wrap().sense(Sense::click()));
        if words.clicked() {
            *on = !*on;
            r.mark_changed();
        }
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, text));
        r | words
    })
    .inner
}
