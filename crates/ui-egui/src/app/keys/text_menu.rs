// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Cut, Copy, Paste and Select all on a right-click in any text box (the search box, a dialog's
//! field, a message's subject): egui's text boxes have no menu of their own, so with the mouse
//! alone nothing could be pasted into them. The text being written keeps its own fuller menu
//! ([`crate::rich_edit::text_menu`], which says so with [`own_menu`]).
//!
//! Cut, Copy and Paste are asked of the window as viewport commands (the clipboard is read
//! then); Select all has no command, so it gives the box the keyboard back and its key in the
//! window's next input ([`picked_input`]), and the box answers it as a key typed. The right
//! press moves the box's cursor, so what's cut or copied is the selection made before it; a
//! password field offers neither. Run once a pass, after the window's contents (the main
//! window's end, and each window of its own's pass); not in a browser page.

use egui::text_edit::TextEditState;

/// What an item picked in a text box's right-click menu can leave behind: only Select all has
/// no viewport command, so it waits for the window's next input as its key ([`picked_input`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Picked {
    SelectAll,
}

/// Where an item picked in a text box's menu waits for its window's next input.
fn picked_id(viewport: egui::ViewportId) -> egui::Id {
    egui::Id::unique("text box menu: picked").with(viewport)
}

/// The item picked in a text box's menu, given to `raw`, its window's input, as its key: the text
/// box answers it as a key typed. Run first in the window's input, before the app's own keys.
pub fn picked_input(ctx: &egui::Context, raw: &mut egui::RawInput) {
    let id = picked_id(raw.viewport_id);
    let Some(picked) = ctx.data_mut(|d| d.get_temp::<Picked>(id).inspect(|_| d.remove::<Picked>(id))) else { return };
    let event = match picked {
        Picked::SelectAll => egui::Event::Key {
            key: egui::Key::A,
            physical_key: Some(egui::Key::A),
            pressed: true,
            repeat: false,
            // As the window gives the key: egui's text box answers it by `command` alone (Ctrl
            // without it did nothing outside a Mac).
            // As the window gives the key: egui's text box answers it by `command` alone (Ctrl
            // without it did nothing outside a Mac).
            modifiers: if cfg!(target_os = "macos") { egui::Modifiers::MAC_CMD } else { egui::Modifiers::CTRL } | egui::Modifiers::COMMAND,
        },
    };
    raw.events.insert(0, event);
}

/// Where a Ctrl+Shift+V in a text box, taken as "paste the text alone" (issue #464), is kept
/// until the message's text takes it: the frame it was pressed on.
fn plain_pasted_id(viewport: egui::ViewportId) -> egui::Id {
    egui::Id::unique("pasted as plain text").with(viewport)
}

/// In a text box, Ctrl+Shift+V pastes the clipboard's text alone (issue #464): the key is taken
/// out of the window's input (elsewhere it's Move to a folder's), the paste asked of the system,
/// and the press kept for the frame, for the message's text to take ([`take_plain_pasted`]). Run
/// first in the window's input, with [`picked_input`]; not in a browser page (the browser's own
/// Ctrl+Shift+V pastes the text alone there).
pub fn plain_paste_input(ctx: &egui::Context, raw: &mut egui::RawInput) {
    if cfg!(target_arch = "wasm32") {
        return;
    }
    // A text box has the keyboard (each keeps its state under its own id; nothing else does).
    let typing = ctx.memory(|m| m.focused()).is_some_and(|id| TextEditState::load(ctx, id).is_some());
    if !typing {
        return;
    }
    let mut plain = false;
    raw.events.retain(|e| match e {
        egui::Event::Key { key: egui::Key::V, pressed: true, modifiers: m, .. } if m.command && m.shift && !m.alt => {
            plain = true;
            false
        }
        _ => true,
    });
    if plain {
        let frame = ctx.cumulative_frame_nr();
        ctx.data_mut(|d| d.insert_temp(plain_pasted_id(raw.viewport_id), frame));
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
    }
}

/// Whether the message's text takes this frame's Ctrl+Shift+V as "paste the text alone" (issue
/// #464), kept by [`plain_paste_input`] on the frame of the press: taken once, and only then.
pub(crate) fn take_plain_pasted(ctx: &egui::Context) -> bool {
    let id = plain_pasted_id(ctx.viewport_id());
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| {
        let kept = d.get_persisted::<u64>(id);
        match kept {
            // The press's frame or the one after (the hook may run just before the pass begins).
            Some(f) if f <= frame && frame - f <= 1 => {
                d.remove::<u64>(id);
                true
            }
            _ => false,
        }
    })
}

/// Where "Paste" picked in a text box's menu is kept, for a box that takes files.
fn menu_pasted_id(viewport: egui::ViewportId) -> egui::Id {
    egui::Id::unique("pasted from the text box menu").with(viewport)
}

/// Whether "Paste" was picked in a text box's menu in this frame or the last: said once. The window
/// tells nothing of a paste when the clipboard has files and no text: a box that takes files asks.
pub(crate) fn take_menu_pasted(ctx: &egui::Context) -> bool {
    let (id, now) = (menu_pasted_id(ctx.viewport_id()), ctx.cumulative_frame_nr());
    let picked = ctx.data_mut(|d| d.get_temp::<u64>(id).inspect(|_| d.remove::<u64>(id)));
    picked.is_some_and(|at| now.saturating_sub(at) <= 1)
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
            (Some(crate::icons::Icon::Cut), "Cut", "Ctrl+X", None, Some(egui::ViewportCommand::RequestCut), copies),
            (Some(crate::icons::Icon::Copy), "Copy", "Ctrl+C", None, Some(egui::ViewportCommand::RequestCopy), copies),
            (Some(crate::icons::Icon::Paste), "Paste", "Ctrl+V", None, Some(egui::ViewportCommand::RequestPaste), true),
            (Some(crate::icons::Icon::SelectAll), "Select all", "Ctrl+A", Some(Picked::SelectAll), None, true),
        ];
        for (icon, label, keys, picked_item, cmd, enabled) in items {
            // As the message's own text menu writes them (`rich_edit::menu_item`).
            if crate::rich_edit::menu_item(ui, icon, label, tl!(keys), enabled, false) {
                let ctx = ui.ctx().clone();
                ctx.memory_mut(|m| m.request_focus(target));
                if let Some(cmd) = cmd {
                    // Asked of the window, as the key is: the clipboard is read then, files,
                    // text or a picture as Ctrl+V reads them.
                    if label == "Paste" {
                        let (id, frame) = (menu_pasted_id(ctx.viewport_id()), ctx.cumulative_frame_nr());
                        ctx.data_mut(|d| d.insert_temp(id, frame));
                    }
                    ctx.send_viewport_cmd(cmd);
                } else if let Some(picked) = picked_item {
                    // No command for it: its key in the window's next input ([`picked_input`]).
                    ctx.data_mut(|d| d.insert_temp(picked_id(ctx.viewport_id()), picked));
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
        ctx.data_mut(|d| d.insert_temp(picked_id(raw.viewport_id), Picked::SelectAll));
        picked_input(&ctx, &mut raw);
        assert!(matches!(&raw.events[0], egui::Event::Key { key: egui::Key::A, pressed: true, .. }));
        picked_input(&ctx, &mut raw);
        assert_eq!(raw.events.len(), 1, "given once");
    }

    /// Select all, picked, selects the box's whole text: the key alone was checked, and with
    /// Ctrl as its modifier the box did nothing.
    #[test]
    fn select_all_picked_selects_the_whole_text() {
        let ctx = egui::Context::default();
        let id = egui::Id::unique("a text box");
        let mut text = String::from("Lunch on Friday");
        let mut pass = |raw: egui::RawInput| {
            let mut out = ctx.run_ui(raw, |ui| {
                ui.add(egui::TextEdit::singleline(&mut text).id(id));
            });
            out.textures_delta.clear();
        };
        pass(egui::RawInput::default());
        ctx.memory_mut(|m| m.request_focus(id));
        pass(egui::RawInput::default());
        ctx.data_mut(|d| d.insert_temp(picked_id(egui::ViewportId::ROOT), Picked::SelectAll));
        let mut raw = egui::RawInput::default();
        picked_input(&ctx, &mut raw);
        pass(raw);
        let range = TextEditState::load(&ctx, id).and_then(|s| s.cursor.char_range());
        let ends = range.map(|r| {
            let (a, b) = (r.primary.index.0, r.secondary.index.0);
            (a.min(b), a.max(b))
        });
        assert_eq!(ends, Some((0, "Lunch on Friday".chars().count())));
    }
}
