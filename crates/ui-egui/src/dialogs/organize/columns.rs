// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The message table's columns: the menu that shows or leaves out each, and Choose columns,
//! every one in the order it stands, moved up or down, for the folder shown alone or for the
//! others too. Each change is made at once, by its command.

use quatrelle_engine::{ADDED_COLUMNS, View};

use super::*;
use crate::panes::list::{Col, column_name};

/// A column's tick: shown or left out (the checkboxes are chosen for every folder, #358).
fn column_tick(ui: &mut Ui, s: &Session, name: &str, on: bool, acts: &mut Vec<Action>) {
    let Some(col) = Col::from_code(name) else { return };
    let mut on = if name == "checkboxes" { s.prefs.checkbox_column } else { on };
    let r = ui.add_enabled(col != Col::Subject, egui::Checkbox::new(&mut on, column_name(col, false)));
    if r.on_disabled_hover_text(tl!("The subject is always there")).clicked() {
        acts.push(Action::Run("view.column", json!({"name": name, "on": on})));
    }
}

/// Mail's table's columns, each shown or left out (View › Add columns, View settings, the
/// headings' right-click), in the order they stand (#358): those the table starts with and those
/// added, then the others in a menu of their own, and Choose columns.
pub(crate) fn mail_column_menu(ui: &mut Ui, s: &Session, acts: &mut Vec<Action>) {
    let look = s.list_look();
    let (here, more): (Vec<_>, Vec<_>) =
        look.columns().into_iter().filter(|c| *c != "subject").partition(|c| !ADDED_COLUMNS.contains(c) || look.shows(c));
    for name in here {
        column_tick(ui, s, name, look.shows(name), acts);
    }
    if !more.is_empty() {
        ui.menu_button(tl!("More columns"), |ui| more.iter().for_each(|name| column_tick(ui, s, name, false, acts)));
    }
    if ui.button(tl!("Choose columns…")).clicked() {
        acts.push(Action::Dialog(Dialog::ListColumns));
        ui.close();
    }
}

/// Choose columns: every column in its order, a tick to show it and two arrows to move it; the
/// folder's own or everyone's; given to other folders; put back.
pub(super) fn draw(ui: &mut Ui, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(440.0);
    title(ui, t, "Choose columns");
    if !s.list_as_table() {
        ui.label(RichText::new(tl!("The columns are those of the message list as a table")).color(t.dim).small());
    }
    let look = s.list_look();
    let columns = look.columns();
    ui.add_space(4.0);
    egui::ScrollArea::vertical().max_height(400.0).auto_shrink([false, true]).show(ui, |ui| {
        for (i, name) in columns.iter().enumerate() {
            ui.push_id(name, |ui| {
                ui.horizontal(|ui| {
                    column_tick(ui, s, name, look.shows(name), acts);
                    let mut to = None;
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(12.0);
                        for (icon, words, at) in [(Icon::ChevronDown, "Move down", i.checked_add(1)), (Icon::ChevronUp, "Move up", i.checked_sub(1))]
                        {
                            let at = at.filter(|a| *a < columns.len());
                            if ui.add_enabled_ui(at.is_some(), |ui| widgets::tiny_icon_button(ui, icon, words, t)).inner.clicked() {
                                to = at;
                            }
                        }
                    });
                    if let Some(to) = to {
                        let mut order = columns.clone();
                        order.swap(i, to);
                        acts.push(Action::Run("view.columnOrder", json!({"order": order})));
                    }
                });
            });
        }
    });
    ui.label(RichText::new(tl!("Those a narrow list has no room for come back once it's wider")).color(t.dim).small());
    ui.add_space(8.0);
    let folder = s.view != View::Empty;
    let mut own = s.has_own_list();
    let r = ui.add_enabled(folder, egui::Checkbox::new(&mut own, tl!("Only for this folder, with its sort order")));
    if r.on_hover_text(tl!("Its columns and its sort order then stay as they are when the other folders' change")).clicked() {
        acts.push(Action::Run("view.ownColumns", json!({"on": own})));
    }
    ui.horizontal_wrapped(|ui| {
        if ui.button(tl!("Apply to every folder")).clicked() {
            acts.push(Action::Run("view.giveColumns", json!({"to": "all"})));
        }
        let within = matches!(s.view, View::Folder { .. });
        if ui.add_enabled(within, egui::Button::new(tl!("Apply to the folders within it"))).clicked() {
            acts.push(Action::Run("view.giveColumns", json!({"to": "within"})));
        }
    });
    ui.horizontal_wrapped(|ui| {
        if ui.add_enabled(!look.order.is_empty(), egui::Button::new(tl!("Reset column order"))).clicked() {
            acts.push(Action::Run("view.columnOrder", json!({"reset": true})));
        }
        if ui.add_enabled(!look.widths.is_empty(), egui::Button::new(tl!("Reset column widths"))).clicked() {
            acts.push(Action::Run("view.columnWidth", json!({"reset": true})));
        }
    });
    ui.add_space(10.0);
    button_row(ui, |ui| !ui.button(tl!("Close")).clicked() && !enter(ui))
}
