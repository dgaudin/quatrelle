// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a row of the list stands for: the one place that says it. A conversation is a single row,
//! its newest message's; moved, copied, dragged, deleted or archived, that row takes all the
//! messages it counts, as Outlook's folded conversation does: those of the list shown, never the
//! ones of other folders listed with them in the reading pane.
//!
//! A message chosen by itself goes alone: from the conversation's list in the reading pane, from
//! a task or a reminder, in a window of its own, or named by a command. So do the marks (read,
//! flag, pin, category): they are the message's own.

use super::*;

impl Session {
    /// Whether command `id` takes whole rows of the selection: the others act on each row's own
    /// message.
    pub fn takes_rows(id: &str) -> bool {
        matches!(id, "mail.delete" | "mail.deleteForGood" | "mail.archive" | "mail.move" | "mail.copy") || id.starts_with("quickStep.")
    }

    /// The messages the row of `key` stands for: its conversation's in the list, when `key` is
    /// the row's own (a conversation's newest) and the row counts them; else that message alone.
    /// Arranged otherwise than by date the list folds nothing: each of its rows is one message,
    /// though the reading pane still knows the conversation.
    pub fn row_stands_for(&self, key: &MessageKey) -> Vec<MessageKey> {
        let alone = || vec![key.clone()];
        let folds = self.prefs.conversations && self.prefs.arrange == Arrange::Date;
        let row = if folds { self.msg_row_of(key) } else { None };
        if row.is_none_or(|p| self.row_key(p) != Some(key) || self.row_holds(p) < 2) {
            return alone();
        }
        let all = self.thread_in_list(key);
        if all.contains(key) { all } else { alone() }
    }

    /// The messages a command on the selection acts on, where it takes whole rows: each selected
    /// row's, none twice.
    pub fn acted_on(&self) -> Vec<MessageKey> {
        // Named by the command, or in a window of its own: those alone. Everything selected:
        // nothing to add.
        let as_chosen =
            self.acts_on_named() || self.window_acting_key().is_some() || self.is_chosen_alone() || self.selection.len() >= self.list.len();
        if as_chosen || !self.prefs.conversations {
            return self.selection.clone();
        }
        let mut seen = HashSet::new();
        self.selection.iter().flat_map(|k| self.row_stands_for(k)).filter(|k| seen.insert(k.clone())).collect()
    }

    /// The messages dragging the row of `key` takes, or what its menu does: the selection's
    /// ([`Session::acted_on`]) when it's in it, else its own.
    pub fn row_acts_on(&self, key: &MessageKey) -> Vec<MessageKey> {
        if self.selection.contains(key) && !self.is_chosen_alone() { self.acted_on() } else { self.row_stands_for(key) }
    }

    /// Open a message chosen by itself, wherever it's kept ([`Session::open_any`]): the newest of
    /// a conversation picked in the reading pane's list isn't its row, and what's done next is
    /// done to it alone.
    pub fn open_alone(&mut self, key: &MessageKey) {
        self.open_any(key);
        self.chosen_alone = (self.selection.as_slice() == std::slice::from_ref(key)).then(|| key.clone());
    }

    /// Whether the message selected was chosen by itself, not by its row.
    pub fn is_chosen_alone(&self) -> bool {
        self.chosen_alone.as_ref().is_some_and(|k| self.selection.as_slice() == std::slice::from_ref(k))
    }

    /// Do `act` with each selected row's messages selected. Where they stay (a copy, a refusal),
    /// the rows are selected again after.
    pub(crate) fn on_rows(&mut self, act: impl FnOnce(&mut Self) -> CmdResult) -> CmdResult {
        let all = self.acted_on();
        if all == self.selection {
            return act(self);
        }
        let rows = std::mem::replace(&mut self.selection, all);
        let done = act(self);
        let kept: Vec<MessageKey> = rows.iter().filter(|k| self.selection.contains(k)).cloned().collect();
        if !kept.is_empty() {
            self.selection = kept;
        }
        done
    }
}
