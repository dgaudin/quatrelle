// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a dialog's keys do, as in Outlook's: Enter presses its default button (OK, Save, Send…,
//! the one drawn as its main button), but in a field of several lines, where it starts a new line,
//! and on a button reached by Tab, which it presses; Escape closes the dialog as Cancel does (the
//! modal closes on it, [`super::show`], and the main window's keys, `app/keys.rs`). A question
//! whose yes can't be taken back (delete, remove, empty) has its safe answer for default button
//! ([`super::danger_buttons`]).
//!
//! An Enter kept down repeats, and answers nothing: each dialog takes a press of its own. The one
//! that opened a dialog went on to press its button, then the next one's ([`drop_held_enter`]).
//!
//! The rule is here alone: [`enter`], asked by a dialog's row of buttons (under its fields, drawn
//! before it), tells whether the Enter pressed is the dialog's; the dialog's fields of several
//! lines say they are ([`lines`]), as each is drawn.

use super::*;

/// The fields of several lines drawn in this pass, by their widget's id.
#[derive(Clone, Default)]
struct Lines {
    pass: u64,
    ids: Vec<egui::Id>,
}

/// Fields of several lines kept track of in a pass, at most.
const MAX_LINES: usize = 64;

fn lines_id() -> egui::Id {
    egui::Id::unique("dialog-lines")
}

/// `id`, a field of several lines a dialog draws (its widget's id): Enter there starts a new line,
/// and never presses the dialog's default button. Said each time it's drawn.
pub(crate) fn lines(ui: &Ui, id: egui::Id) {
    let ctx = ui.ctx();
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let kept = d.get_temp_mut_or_default::<Lines>(lines_id());
        if kept.pass != pass {
            *kept = Lines { pass, ids: Vec::new() };
        }
        if kept.ids.len() < MAX_LINES && !kept.ids.contains(&id) {
            kept.ids.push(id);
        }
    });
}

/// Whether `e` is Enter pressed: anew, or (`held`) again because it is kept down.
fn is_enter(e: &egui::Event, held: bool) -> bool {
    matches!(e, egui::Event::Key { key: egui::Key::Enter, pressed: true, repeat, .. } if *repeat == held)
}

/// Forget that Enter is kept down, before a dialog is drawn: its fields would give the keyboard
/// up, and its buttons be pressed. But in a field of several lines, where it starts one each time.
pub(super) fn drop_held_enter(ctx: &egui::Context) {
    let lines = ctx.data(|d| d.get_temp::<Lines>(lines_id())).unwrap_or_default();
    if !ctx.memory(|m| m.focused()).is_some_and(|id| lines.ids.contains(&id)) {
        ctx.input_mut(|i| i.events.retain(|e| !is_enter(e, true)));
    }
}

/// Whether Enter, pressed now (not kept down since before), is for the dialog's default button:
/// then it's taken, and the caller presses that button. Not when Ctrl or ⌘ is held (Ctrl+Enter sends a message), when
/// another dialog is over this one or a list is open, nor when the widget that has the keyboard
/// took the key: a field of several lines ([`lines`]: a new line in it), a button or a box
/// reached by Tab (egui pressed it). A field of one line gives the keyboard up on Enter (egui
/// ends its input), and the key is the dialog's even when the dialog gives the field the keyboard
/// back at once.
pub(crate) fn enter(ui: &Ui) -> bool {
    let ctx = ui.ctx();
    if !ui.input(|i| i.events.iter().any(|e| is_enter(e, false)) && !i.modifiers.command && !i.modifiers.ctrl)
        || ctx.memory(|m| m.top_modal_layer()).is_some_and(|top| top != ui.layer_id())
        || egui::Popup::is_any_open(ctx)
    {
        return false;
    }
    let taken = match ctx.memory(|m| m.focused()) {
        None => false,
        Some(id) if egui::TextEdit::load_state(ctx, id).is_some() => {
            let pass = ctx.cumulative_pass_nr();
            ctx.data(|d| d.get_temp::<Lines>(lines_id())).is_some_and(|l| l.pass == pass && l.ids.contains(&id))
        }
        Some(_) => true,
    };
    !taken && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
}
