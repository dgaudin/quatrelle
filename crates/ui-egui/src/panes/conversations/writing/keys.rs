// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The box's own keys: which they are as it stands ([`Mode`]), and each taken where it comes among
//! the frame's events ([`keys`]), to act on the text as it stood when it was pressed.

use egui::{Key, Modifiers, Ui};

use super::*;

/// The most events kept for the next frame (what came after one of the box's keys): past them,
/// the rest go to the box at once.
const PENDING_MAX: usize = 1_000;

/// One of the box's own keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BoxKey {
    /// Enter alone (Shift+Enter is the text box's new line): the message sent, or the edit.
    Send,
    Bold,
    Italic,
    /// Enter or Tab alone, people offered: the one chosen picked.
    Pick,
    /// ↑ or ↓ alone, people offered: the one above, or below, chosen.
    Previous,
    Next,
    /// Esc alone, people offered: the offer closed.
    Close,
    /// Esc alone, a message edited: the edit let go.
    Cancel,
    /// ↑ alone in an empty box: the user's last message edited.
    EditLast,
    /// Esc alone the box doesn't take, come after another of its keys in a frame (replayed):
    /// egui never saw it, so the box lets go of the keyboard as an Esc does.
    LetGo,
}

/// Which keys are the box's, as it stands at the frame's start.
pub(super) struct Mode {
    offering: bool,
    editing: bool,
    /// Empty, not editing, and the window has a last message of the user's ([`editing::last_own`]): ↑
    /// edits it.
    up_edits: bool,
}

impl Mode {
    /// `new`: the new conversation's box, or another where ↑ edits nothing.
    pub(super) fn of(s: &Session, view: &ChatView, d: &ChatDraft, new: bool) -> Mode {
        let (offering, editing) = (d.offering(), d.editing.is_some());
        let up_edits = !new && !offering && !editing && d.text.is_empty() && editing::last_own(s, view).is_some();
        Mode { offering, editing, up_edits }
    }

    /// `e` as one of the box's keys (`replayed`: left from the last frame, after one of them).
    fn key(&self, e: &egui::Event, replayed: bool) -> Option<BoxKey> {
        let egui::Event::Key { key, pressed: true, modifiers, .. } = e else { return None };
        let alone = modifiers.is_none();
        match key {
            Key::Enter | Key::Tab if alone && self.offering => Some(BoxKey::Pick),
            Key::Enter if alone => Some(BoxKey::Send),
            Key::ArrowUp if alone && self.offering => Some(BoxKey::Previous),
            Key::ArrowDown if alone && self.offering => Some(BoxKey::Next),
            Key::ArrowUp if alone && self.up_edits => Some(BoxKey::EditLast),
            Key::Escape if alone && self.offering => Some(BoxKey::Close),
            Key::Escape if alone && self.editing => Some(BoxKey::Cancel),
            Key::Escape if alone && replayed => Some(BoxKey::LetGo),
            Key::B if modifiers.matches_logically(Modifiers::COMMAND) => Some(BoxKey::Bold),
            Key::I if modifiers.matches_logically(Modifiers::COMMAND) => Some(BoxKey::Italic),
            _ => None,
        }
    }
}

/// An event for the text box: what's typed, pasted, cut or copied, and keys.
pub(super) fn for_the_box(e: &egui::Event) -> bool {
    matches!(e, egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Key { .. } | egui::Event::Ime(_) | egui::Event::Copy | egui::Event::Cut)
}

/// The box's own keys ([`Mode`]: as the box stood at the frame's start), taken where they come in
/// the frame's events, after what was left from the last frame: what comes before the first of
/// them is the text box's now; that key is returned, to act once the text box has taken it; what
/// follows it for the text box waits for the next frame (`pending`).
pub(super) fn keys(ui: &mut Ui, d: &mut ChatDraft, id: egui::Id, mode: &Mode) -> Option<BoxKey> {
    let n = d.text.chars().count();
    if let Some((a, b)) = rich_edit::caret(ui.ctx(), id) {
        d.sel = a.min(b).min(n)..a.max(b).min(n);
    }
    let mut waiting = std::mem::take(&mut d.pending);
    let replayed = waiting.len();
    ui.input_mut(|i| {
        waiting.append(&mut i.events);
        let mut events = waiting;
        let Some(at) = events.iter().enumerate().position(|(k, e)| mode.key(e, k < replayed).is_some()) else {
            i.events = events;
            return None;
        };
        let mut after = events.split_off(at).into_iter();
        let key = after.next().and_then(|e| mode.key(&e, at < replayed));
        for e in after {
            if for_the_box(&e) && d.pending.len() < PENDING_MAX {
                d.pending.push(e);
            } else {
                events.push(e);
            }
        }
        i.events = events;
        key
    })
}
