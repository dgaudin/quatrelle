// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Cut, Copy, Paste and Select all on a right-click in any text box (the search box, a dialog's
//! field, a message's subject): egui's text boxes have no menu of their own, so with the mouse
//! alone nothing could be pasted into them. The text being written keeps its own fuller menu
//! ([`crate::rich_edit::text_menu`], which says so with [`own_menu`]).
//!
//! A choice gives the box the keyboard back and its key in the window's next input
//! ([`picked_input`]), so the box answers it as a key typed: Paste reads what Ctrl+V reads. The
//! right press moves the box's cursor, so what's cut or copied is the selection made before it; a
//! password field offers neither. Run once a pass, after the window's contents (the main
//! window's end, and each window of its own's pass); not in a browser page.

use egui::text_edit::TextEditState;

/// What an item picked in a text box's right-click menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Picked {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

/// Where an item picked in a text box's menu waits for its window's next input.
fn picked_id(viewport: egui::ViewportId) -> egui::Id {
    egui::Id::unique("text box menu: picked").with(viewport)
}

/// The item picked in a text box's menu, given to `raw`, its window's input, as its key: the text
/// box answers it as a key typed (Paste reads what Ctrl+V reads). Run first in the window's
/// input, before the app's own keys.
pub fn picked_input(ctx: &egui::Context, raw: &mut egui::RawInput) {
    let id = picked_id(raw.viewport_id);
    let Some(picked) = ctx.data_mut(|d| d.get_temp::<Picked>(id).inspect(|_| d.remove::<Picked>(id))) else { return };
    let event = match picked {
        Picked::Cut => egui::Event::Cut,
        Picked::Copy => egui::Event::Copy,
        Picked::Paste => egui::Event::Paste(String::new()),
        Picked::SelectAll => egui::Event::Key {
            key: egui::Key::A,
            physical_key: Some(egui::Key::A),
            pressed: true,
            repeat: false,
            modifiers: if cfg!(target_os = "macos") { egui::Modifiers::COMMAND } else { egui::Modifiers::CTRL },
        },
    };
    raw.events.insert(0, event);
}

/// Says the text box `id` has a right-click menu of its own (the message's text, whose menu has
/// these items and more): [`text_box_menu`] leaves it alone.
pub(crate) fn own_menu(ctx: &egui::Context, id: egui::Id) {
    ctx.data_mut(|d| d.insert_temp(id.with("own text menu"), true));
}

/// Cut, Copy, Paste and Select all on a right-click in any text box. Run once a pass, after the
/// window's contents.
pub(crate) fn text_box_menu(ctx: &egui::Context) {
    if cfg!(target_arch = "wasm32") {
        return;
    }
    let (open, kept) = (egui::Id::unique("text box menu: for"), egui::Id::unique("text box menu: selection"));
    // egui moves a box's cursor on any press, the right button's too, so the selection the menu
    // acts on is the one the box being typed in had before: kept from each frame the right
    // button is left alone, with whether the box is for a password (never cut nor copied).
    let right = egui::PointerButton::Secondary;
    if !ctx.input(|i| i.pointer.button_pressed(right) || i.pointer.button_down(right) || i.pointer.button_released(right))
        && let Some(id) = ctx.memory(|m| m.focused())
        && let Some(range) = TextEditState::load(ctx, id).and_then(|s| s.cursor.char_range())
    {
        let password = ctx.output(|o| o.ime.as_ref().is_some_and(|ime| ime.purpose == egui::IMEPurpose::Password));
        ctx.data_mut(|d| d.insert_temp(kept, (id, range, password)));
    }
    if ctx.input(|i| i.pointer.secondary_clicked())
        && let Some(target) = text_box_under_pointer(ctx)
        && !ctx.data(|d| d.get_temp::<bool>(target.with("own text menu"))).unwrap_or(false)
    {
        // Its selection back: what's cut or copied.
        let selection =
            ctx.data(|d| d.get_temp::<(egui::Id, egui::text::CCursorRange, bool)>(kept)).filter(|(id, range, _)| *id == target && !range.is_empty());
        if let (Some((_, range, _)), Some(mut state)) = (selection, TextEditState::load(ctx, target)) {
            state.cursor.set_char_range(Some(range));
            state.store(ctx, target);
        }
        ctx.data_mut(|d| d.insert_temp(open, (target, selection.is_some_and(|(_, _, password)| !password))));
    }
    let Some((target, copies)) = ctx.data(|d| d.get_temp::<(egui::Id, bool)>(open)) else { return };
    let Some(response) = ctx.read_response(target) else {
        ctx.data_mut(|d| d.remove::<(egui::Id, bool)>(open));
        return;
    };
    let shown = response.context_menu(|ui| {
        ui.set_min_width(190.0);
        let items = [
            (Some(crate::icons::Icon::Cut), "Cut", "Ctrl+X", Picked::Cut, copies),
            (Some(crate::icons::Icon::Copy), "Copy", "Ctrl+C", Picked::Copy, copies),
            (Some(crate::icons::Icon::Paste), "Paste", "Ctrl+V", Picked::Paste, true),
            (Some(crate::icons::Icon::SelectAll), "Select all", "Ctrl+A", Picked::SelectAll, true),
        ];
        for (icon, label, keys, item, enabled) in items {
            // As the message's own text menu writes them (`rich_edit::menu_item`).
            if crate::rich_edit::menu_item(ui, icon, label, tl!(keys), enabled, false) {
                let ctx = ui.ctx().clone();
                ctx.memory_mut(|m| m.request_focus(target));
                let picked = picked_id(ctx.viewport_id());
                match item {
                    // Asked of the window, as the key is: the clipboard is read then, files,
                    // text or a picture as Ctrl+V reads them.
                    Picked::Cut => {
                        ctx.send_viewport_cmd(egui::ViewportCommand::RequestCut);
                    }
                    Picked::Copy => {
                        ctx.send_viewport_cmd(egui::ViewportCommand::RequestCopy);
                    }
                    Picked::Paste => {
                        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                    }
                    // No command for it: its key in the window's next input ([`picked_input`]).
                    Picked::SelectAll => {
                        ctx.data_mut(|d| d.insert_temp(picked, item));
                    }
                }
                ctx.request_repaint();
            }
        }
    });
    if shown.is_none() && !response.secondary_clicked() {
        ctx.data_mut(|d| d.remove::<(egui::Id, bool)>(open));
    }
}

/// The text box under the pointer, on the layer it's over.
fn text_box_under_pointer(ctx: &egui::Context) -> Option<egui::Id> {
    let pos = ctx.pointer_interact_pos()?;
    let layer = ctx.layer_id_at(pos)?;
    // The ids first (the state is read outside: `viewport` holds the context's lock).
    let under: Vec<egui::Id> =
        ctx.viewport(|v| v.this_pass.widgets.get_layer(layer).filter(|w| w.enabled && w.interact_rect.contains(pos)).map(|w| w.id).collect());
    // Every text box keeps its state under its own id; nothing else does.
    under.into_iter().rev().find(|id| egui::text_edit::TextEditState::load(ctx, *id).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An item picked in a menu is given to the window's next input as its key, first, once.
    #[test]
    fn a_picked_item_is_given_as_its_key_once() {
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput::default();
        assert!(raw.events.is_empty());
        picked_input(&ctx, &mut raw);
        assert!(raw.events.is_empty(), "nothing picked");
        ctx.data_mut(|d| d.insert_temp(picked_id(raw.viewport_id), Picked::Copy));
        picked_input(&ctx, &mut raw);
        assert_eq!(raw.events, vec![egui::Event::Copy]);
        picked_input(&ctx, &mut raw);
        assert_eq!(raw.events.len(), 1, "given once");
        ctx.data_mut(|d| d.insert_temp(picked_id(raw.viewport_id), Picked::SelectAll));
        picked_input(&ctx, &mut raw);
        assert!(matches!(&raw.events[0], egui::Event::Key { key: egui::Key::A, pressed: true, .. }));
    }
}
