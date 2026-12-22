// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A command on messages it names (an agent's `keys`, a row dragged, a row's own button) acts on
//! them alone. What the user has chosen and reads is put aside meanwhile and given back after:
//! left on the messages named, the next Delete took one the user wasn't reading, or, once they
//! had gone, the one shown in their place.

use super::*;

/// What the user has chosen and reads, put aside while a command acts on other messages
/// ([`Session::on_named`]).
#[derive(Debug)]
pub(crate) struct Chosen {
    selection: Vec<MessageKey>,
    focus: Option<MessageKey>,
    anchor: Option<MessageKey>,
    reading: Option<Reading>,
    /// The message read was in the list, or in its conversation from another folder (one read
    /// from anywhere else stays read).
    listed: bool,
    /// The Outbox's messages in the order of their rows, which their keys count.
    outbox: Vec<(String, u64)>,
    /// What the command took off the list, once it has ([`Session::after_removal`]): the message
    /// to show next, should the one read have gone with it.
    left: Option<Option<MessageKey>>,
}

impl Session {
    /// Do `act` with `keys` selected, then give back what was chosen and read, less what's gone.
    /// The message read gone too, the next one is shown, as when the user deletes it.
    pub(crate) fn on_named(&mut self, keys: Vec<MessageKey>, act: impl FnOnce(&mut Self) -> CmdResult) -> CmdResult {
        let depth = self.named.len();
        // Those the user has chosen and reads: acted on as the user's own.
        let own = self.selection == keys && self.reading.as_ref().is_some_and(|r| keys.as_slice() == std::slice::from_ref(&r.key));
        if !own {
            let chosen = Chosen {
                listed: self.reading.as_ref().is_some_and(|r| self.summary(&r.key).is_some()),
                selection: std::mem::replace(&mut self.selection, keys),
                focus: self.focus.take(),
                anchor: self.anchor.take(),
                reading: self.reading.take(),
                outbox: self.outbox_rows(),
                left: None,
            };
            self.named.push(chosen);
        }
        let done = act(self);
        // The next message may be shown, and one that can't be read must cost nothing else.
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.give_back_to(depth))).is_err() {
            log::error!("what was chosen couldn't be given back whole");
            PANICS_CAUGHT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        done
    }

    /// Whether a command is acting on messages it names, what the user has chosen put aside.
    pub(crate) fn acts_on_named(&self) -> bool {
        !self.named.is_empty()
    }

    /// The messages a command names left the list: noted, for the message to show next.
    pub(crate) fn note_named_left(&mut self, next: Option<MessageKey>) {
        if let Some(c) = self.named.last_mut() {
            c.left = Some(next);
        }
    }

    /// Give back what was put aside past `depth` (a command that panicked leaves its own).
    pub(crate) fn give_back_to(&mut self, depth: usize) {
        while self.named.len() > depth {
            let Some(c) = self.named.pop() else { return };
            self.choose_again(c);
        }
    }

    fn choose_again(&mut self, c: Chosen) {
        let Chosen { selection, focus, anchor, reading, listed, outbox, left } = c;
        let (had_some, had_read) = (!selection.is_empty(), reading.is_some());
        (self.selection, self.focus, self.anchor, self.reading) = (selection, focus, anchor, reading);
        // An Outbox key counts rows: another message's once one above it went.
        if self.outbox_rows() != outbox {
            self.follow_outbox_rows(&outbox);
            self.show_outbox_again();
        }
        let selection = std::mem::take(&mut self.selection);
        self.selection = selection.into_iter().filter(|k| self.summary(k).is_some()).collect();
        self.focus = self.focus.take().filter(|k| self.summary(k).is_some());
        self.anchor = self.anchor.take().filter(|k| self.summary(k).is_some());
        // (A search made again can leave out the message read, which stays open.)
        let closes = listed && (left.is_some() || self.search.is_none());
        self.reading = self.reading.take().filter(|r| !closes || self.summary(&r.key).is_some());
        let gone = if had_read { self.reading.is_none() } else { had_some && self.selection.is_empty() };
        match left {
            Some(next) if gone => self.after_removal(next),
            _ if self.reading.as_ref().is_some_and(|r| r.thread.iter().any(|k| self.summary(k).is_none())) => self.rethread(true),
            _ => {}
        }
    }
}
