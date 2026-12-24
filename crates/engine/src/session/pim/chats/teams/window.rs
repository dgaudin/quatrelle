// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The rows of the list and the open chat's window. A row is found by its id in an index kept
//! beside the rows, and a colleague's name in another, never by going through them: an event of 50 rows touches 50 entries, and the
//! list is gone through (sorted and indexed again) once for an event whose rows move. The window
//! holds at most [`WINDOW_MAX`] messages of the open chat; past that its far end goes. A chat
//! opened at a search's hit holds what the worker found of it ([`TeamsState::placed`]).

use std::cmp::Reverse;

use quatrelle_model::pim::teams::{ChatKind, ChatMessage, ChatRow, MAX_CHATS, MAX_ID, WINDOW_MAX};

use super::*;

#[cfg(test)]
thread_local! {
    /// Passes over every row (a sort, the index made again), for the tests.
    static SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times this thread went through every row.
#[cfg(test)]
pub(crate) fn row_scans() -> usize {
    SCANS.with(std::cell::Cell::get)
}

/// A row's place in the list: favourites first, then newest activity first (none last), then by
/// id.
fn order(r: &ChatRow) -> (bool, Reverse<i64>, &str) {
    (!r.favorite, Reverse(r.at.unwrap_or(i64::MIN)), r.id.as_str())
}

/// A message's place in the window: by creation, then by id.
fn place(m: &ChatMessage) -> (i64, &str) {
    (m.created, m.id.as_str())
}

fn usable(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_ID
}

/// The name of the colleague a row is the conversation of two with, in small letters.
fn colleague(r: &ChatRow) -> Option<String> {
    (r.kind == ChatKind::OneOnOne && !r.external && !r.name.is_empty()).then(|| r.name.to_lowercase())
}

/// A row's colleague known by it no more.
fn forget(colleagues: &mut HashMap<String, usize>, r: &ChatRow) {
    let Some(name) = colleague(r) else { return };
    if let Some(n) = colleagues.get_mut(&name) {
        *n = n.saturating_sub(1);
        if *n == 0 {
            colleagues.remove(&name);
        }
    }
}

impl TeamsState {
    /// Rows new or changed. Each is found by its id and changed where it is while it keeps its
    /// place; when some move (new activity) or come in among the others, the list is sorted and
    /// indexed again, once. Past [`MAX_CHATS`] the last in the list's order go, the least recently
    /// active of those that aren't favourites (a new row after all of them isn't taken).
    pub(super) fn upsert_rows(&mut self, rows: Vec<ChatRow>) {
        let mut moved = false;
        for row in rows {
            if !usable(&row.id) {
                continue;
            }
            match self.index.get(&row.id).copied() {
                Some(i) => {
                    let Some(slot) = self.rows.get_mut(i) else { continue };
                    forget(&mut self.colleagues, slot);
                    if let Some(name) = colleague(&row) {
                        *self.colleagues.entry(name).or_default() += 1;
                    }
                    *slot = row;
                    moved |= !self.in_place(i);
                }
                None => {
                    if self.rows.len() >= MAX_CHATS && self.rows.last().is_some_and(|last| order(&row) > order(last)) {
                        continue;
                    }
                    let i = self.rows.len();
                    if let Some(name) = colleague(&row) {
                        *self.colleagues.entry(name).or_default() += 1;
                    }
                    self.index.insert(row.id.clone(), i);
                    self.rows.push(row);
                    moved |= !self.in_place(i);
                }
            }
        }
        if moved || self.rows.len() > MAX_CHATS {
            self.reorder();
        }
    }

    /// Whether the row at `i` is between its neighbours in the list's order.
    fn in_place(&self, i: usize) -> bool {
        let Some(r) = self.rows.get(i) else { return true };
        let after_previous = i.checked_sub(1).and_then(|p| self.rows.get(p)).is_none_or(|p| order(p) < order(r));
        let before_next = i.checked_add(1).and_then(|n| self.rows.get(n)).is_none_or(|n| order(r) < order(n));
        after_previous && before_next
    }

    /// The list sorted, cut at [`MAX_CHATS`], and indexed again.
    pub(super) fn reorder(&mut self) {
        #[cfg(test)]
        SCANS.with(|s| s.set(s.get().saturating_add(1)));
        let Self { rows, index, colleagues, .. } = self;
        rows.sort_by(|a, b| order(a).cmp(&order(b)));
        for gone in rows.drain(MAX_CHATS.min(rows.len())..) {
            index.remove(&gone.id);
            forget(colleagues, &gone);
        }
        for (i, r) in rows.iter().enumerate() {
            if let Some(slot) = index.get_mut(&r.id) {
                *slot = i;
            }
        }
    }

    /// The user is no longer in this chat (left, removed, or it was deleted): it stays listed, to
    /// read.
    pub(super) fn left(&mut self, chat: &str) {
        if let Some(r) = self.index.get(chat).copied().and_then(|i| self.rows.get_mut(i)) {
            r.left = true;
        }
    }

    /// What the worker found of the open chat's message `message` it was opened at
    /// ([`teams::Event::Placed`]), its answer to this opening only: the window holds that
    /// message's page and those after it. Short of the newest, messages newer than its last aren't
    /// taken (they'd follow a gap), and past [`WINDOW_MAX`] its newest end goes, as when the user
    /// goes back through the history. A message the copy didn't have opened the chat as usual:
    /// there's nothing to go to.
    pub(super) fn placed(&mut self, chat: &str, message: &str, newest: bool) {
        if self.open.as_deref() != Some(chat) || self.go_to.as_deref() != Some(message) {
            return;
        }
        self.newer_left_out = !newest;
        if self.window.iter().any(|m| m.id == message) {
            self.scrolled_back = true;
        } else {
            self.go_to = None;
        }
    }

    /// A chat's messages: into the window when it's the open chat's, each in its place by
    /// creation (an edit replaces its message). Past [`WINDOW_MAX`] the far end goes: the newest
    /// when the user went back through the history, else the oldest.
    pub(super) fn take_messages(&mut self, chat: &str, messages: Vec<ChatMessage>) {
        if self.open.as_deref() != Some(chat) {
            return;
        }
        for m in messages {
            if m.chat != chat || !usable(&m.id) {
                continue;
            }
            if let Some(i) = self.window.iter().position(|w| w.id == m.id) {
                match self.window.get_mut(i) {
                    Some(w) if w.created == m.created => {
                        *w = m;
                        continue;
                    }
                    _ => {
                        self.window.remove(i);
                    }
                }
            } else if self.newer_left_out && self.window.back().is_some_and(|last| place(&m) > place(last)) {
                continue;
            }
            let at = self.window.partition_point(|w| place(w) < place(&m));
            self.window.insert(at, m);
        }
        while self.window.len() > WINDOW_MAX {
            if self.scrolled_back {
                self.window.pop_back();
                self.newer_left_out = true;
            } else {
                self.window.pop_front();
            }
        }
    }
}
