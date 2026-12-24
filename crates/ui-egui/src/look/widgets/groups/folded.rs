// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A ribbon group folded into one button, as Outlook folds its ribbon's groups from the right
//! once even their small buttons leave the window too narrow: the button is named as the group,
//! and its menu holds the group's items as they're drawn large. The group is measured either way
//! (out of sight while folded and closed), so the fit knows it from one frame to the next.

use super::*;
use crate::key_tips;

impl Groups {
    /// The group begun last, its items drawn by `add`: as they are, or, when the fit says so,
    /// folded into one button named `name` with `icon`, `add` drawing them in the menu it opens.
    /// The caller ends the group as any other ([`Groups::end`], [`Groups::last`]).
    pub fn fold(&mut self, ui: &mut Ui, t: &Tokens, name: &str, icon: Icon, mut add: impl FnMut(&mut Ui)) {
        let label = tl!(name);
        let galley = ui.painter().layout(label.to_string(), theme::regular(12.5), t.text, 76.0);
        let w = (galley.size().x + 14.0).max(46.0);
        let folded = ui.ctx().data_mut(|d| {
            let f = d.get_temp_mut_or_default::<GroupFit>(group_fit_id());
            let on = f.active && f.group >= f.folded_from.max(1);
            f.fold = Some((w, on));
            // One button: no rect of small buttons.
            if on {
                f.pending = None;
            }
            on
        });
        if !folded {
            add(ui);
            return;
        }
        let id = ui.scope_id().with(("ribbon-folded", name));
        let r = folded_button(ui, icon, label, galley, w, t);
        key_tips::folded(ui, &r, label, id);
        let mut open = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        if r.clicked() {
            open = !open;
        }
        if open {
            // Its own open state: a menu of one of its buttons (Categorize, Filter…) opens over
            // it without closing it.
            let shown = egui::Popup::menu(&r)
                .open_bool(&mut open)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .layout(egui::Layout::left_to_right(egui::Align::Min))
                .show(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let _tips = key_tips::fold(ui, id);
                    add(ui);
                });
            // A click on one of its buttons closes it, as a menu's would: not one that opened a
            // menu of its own, nor one in a box to type in.
            let ctx = ui.ctx().clone();
            let clicked_in =
                shown.is_some_and(|s| ctx.input(|i| i.pointer.any_click() && i.pointer.interact_pos().is_some_and(|p| s.response.rect.contains(p))));
            if (clicked_in || key_tips::fold_done(&ctx, id)) && !egui::Popup::is_any_open(&ctx) && !ctx.text_edit_focused() {
                open = false;
            }
        } else {
            // Measured as if drawn, out of sight and out of reach, for the fit.
            let at = ui.cursor().min - vec2(0.0, 10_000.0);
            let mut hidden = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(egui::Rect::from_min_size(at, vec2(4000.0, RIBBON_BUTTON_H)))
                    .layout(egui::Layout::left_to_right(egui::Align::Min))
                    .invisible()
                    .id_salt(("ribbon-folded-measure", name)),
            );
            hidden.spacing_mut().item_spacing.x = 2.0;
            let _tips = key_tips::fold(&hidden, id);
            add(&mut hidden);
        }
        ui.ctx().data_mut(|d| d.insert_temp(id, open));
    }
}

/// A folded group's button: the group's icon, its name under it and the arrow of its menu, as
/// tall as a large button with the group's name under it.
fn folded_button(ui: &mut Ui, icon: Icon, label: &str, galley: std::sync::Arc<egui::Galley>, w: f32, t: &Tokens) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(w, RIBBON_BUTTON_H + GROUP_NAME_H - 2.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    if resp.is_pointer_button_down_on() {
        ui.painter().rect_filled(rect, 4.0, t.accent_soft);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, t.hover);
    }
    let ir = egui::Rect::from_center_size(egui::pos2(rect.center().x, rect.min.y + 18.0), vec2(26.0, 26.0));
    icons::paint(ui.painter(), ir, icon, t.text);
    let at = egui::pos2(rect.center().x - galley.size().x / 2.0, rect.min.y + 35.0);
    let below = at.y + galley.size().y;
    ui.painter().galley_with_override_text_color(at, galley, t.text);
    let arrow = egui::Rect::from_center_size(egui::pos2(rect.center().x, below + 7.0), vec2(10.0, 10.0));
    icons::paint(ui.painter(), arrow, Icon::ChevronDown, if resp.hovered() { t.text } else { t.dim });
    resp.on_hover_text(label)
}
