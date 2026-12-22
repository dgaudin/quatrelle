// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An appointment or a meeting changed or deleted elsewhere (a sync, another window, the
//! organizer's update) while its window, or the main window's dialog, is open. Its Save doesn't
//! put it back as the window opened with it: the window says so once, the change taken in
//! ([`EventForm::was`]), and Save again keeps what's in the window. Deleted, none of its commands
//! go: the window says so and stays open to copy from, and nothing makes it again. What the
//! window's own command changed before it was refused (an answer kept in the calendar whose mail
//! couldn't be) is no change from elsewhere. What counts as a change is `pim_dialogs/event/stamp.rs`'s.
//!
//! What's hostile here: nothing new comes in, but the calendar's copy can change at any time.

use super::item_windows::Moved;
use crate::pim_dialogs::EventForm;
use crate::*;

impl MailApp {
    /// Whether the command `id` of the window `w` is held: its event deleted since the window
    /// opened (any command), or changed (its save). Said in the window.
    pub(crate) fn event_window_held(&mut self, w: u64, id: &str) -> bool {
        let Some((_, f)) = self.ui.event_windows.iter_mut().find(|(x, _)| *x == w) else { return false };
        held(&self.session, f, id)
    }

    /// Whether the window `w`'s event is as it opened (or new): what its command changes then is
    /// the window's own.
    pub(crate) fn event_window_unmoved(&self, w: u64) -> bool {
        self.ui.event_windows.iter().find(|(x, _)| *x == w).is_some_and(|(_, f)| moved_on(&self.session, f).is_none())
    }

    /// The window `w`'s own command refused, the window left open: what it changed of its event
    /// first, when nothing else had (`unmoved`), is what the window has.
    pub(crate) fn event_window_ran(&mut self, w: u64, unmoved: bool) {
        let Some((_, f)) = self.ui.event_windows.iter_mut().find(|(x, _)| *x == w).filter(|_| unmoved) else { return };
        if let (Some(uid), Some(_)) = (f.uid.as_deref(), f.was)
            && let Some(now) = EventForm::stamp_of(&self.session, &f.copy, uid, f.occurrence)
        {
            f.was = Some(now);
        }
    }

    /// Whether the main window's event dialog's command `id` for the event `p` names is held, as a
    /// window's is (said in the dialog).
    pub(crate) fn event_dialog_held(&mut self, id: &str, p: &Value) -> bool {
        let Some(Dialog::Event(f)) = self.ui.dialog.as_mut() else { return false };
        if f.uid.is_none() || p.get("uid").and_then(Value::as_str) != f.uid.as_deref() {
            return false;
        }
        held(&self.session, f, id)
    }
}

/// Whether the command `id` of the form `f` is held, said in the form; a change taken in, so the
/// next Save keeps the form's.
fn held(s: &Session, f: &mut EventForm, id: &str) -> bool {
    let moved = match moved_on(s, f) {
        Some(Moved::Changed(_)) if id != "event.update" => return false,
        Some(moved) => moved,
        None => return false,
    };
    f.error = Some(moved.said());
    if let Moved::Changed(now) = moved {
        f.was = Some(now);
    }
    true
}

/// What became of the event the form `f` opened from: deleted, changed, or `None` (as it was, or
/// a new one).
fn moved_on(s: &Session, f: &EventForm) -> Option<Moved> {
    let (uid, was) = (f.uid.as_deref()?, f.was?);
    match EventForm::stamp_of(s, &f.copy, uid, f.occurrence) {
        None => Some(Moved::Deleted),
        Some(now) => (now != was).then_some(Moved::Changed(now)),
    }
}
