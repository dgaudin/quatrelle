// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a row of the list stands for: the one place that says it. A conversation is a single row,
//! its newest message's; moved, copied, dragged, deleted or archived, that row takes all the
//! messages it counts, as Outlook's folded conversation does: those of the list shown, never the
//! ones of other folders listed with them in the reading pane.
//!
//! A message chosen by itself goes alone: from the conversation's list in the reading pane, from
//! a task or a reminder, in a window of its own, or named by a command. So do the marks (read,
//! flag, pin, category): they are the message's own. A row that a newer message joins is still
//! selected, and still marked by the message it was chosen by: the newer one, which nobody has seen,
//! is marked by none of it.

use super::*;

/// A row selected among several, once a newer message joined it.
#[derive(Clone, Debug, Default)]
pub(crate) struct GrownRow {
    /// Those it was chosen by (none: they are in the selection beside it).
    seen: Vec<MessageKey>,
    /// Those that came in since: nobody chose them.
    since: Vec<MessageKey>,
}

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
        if let Some(row) = self.grown_row() {
            return self.row_stands_for(row);
        }
        let mut seen = HashSet::new();
        self.selection.iter().flat_map(|k| self.row_stands_for(k)).filter(|k| seen.insert(k.clone())).collect()
    }

    /// The messages the selection's own marks go to: each row's, but for one that a newer message joined
    /// since, those it was chosen by.
    pub fn own_messages(&self) -> Vec<MessageKey> {
        self.own_keys().cloned().collect()
    }

    pub(crate) fn own_keys(&self) -> impl Iterator<Item = &MessageKey> + '_ {
        // Named by the command, or a window's: those, whatever the list's rows became.
        let named = self.rows_grown.is_empty() || self.acts_on_named() || self.window_acting_key().is_some();
        let grown = move |k: &MessageKey| if named { None } else { self.rows_grown.get(k) };
        self.selection.iter().flat_map(move |k| grown(k).map_or(std::slice::from_ref(k), |g| g.seen.as_slice()))
    }

    /// What's done next is for rows as they are now: one that is no longer selected has grown for nothing.
    pub(super) fn forget_rows_grown(&mut self) {
        if !self.rows_grown.is_empty() {
            let mut grown = std::mem::take(&mut self.rows_grown);
            grown.retain(|k, _| self.selection.contains(k));
            self.rows_grown = grown;
        }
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

    /// The key of the row the message selected still stands for, though a newer message joined its
    /// conversation since and gave the row its own.
    pub(crate) fn grown_row(&self) -> Option<&MessageKey> {
        let k = self.row_grown.as_ref().filter(|k| self.selection.as_slice() == std::slice::from_ref(*k))?;
        self.msg_row_of(k).and_then(|p| self.row_key(p))
    }

    /// Before others are selected with it: a row that grew is selected by the key it has now.
    pub(super) fn select_grown_row(&mut self) {
        if let Some(row) = self.grown_row().cloned() {
            let seen = std::mem::replace(&mut self.selection, vec![row.clone()]);
            let read = seen.first().and_then(|k| self.summary(k)).map_or(i64::MAX, |m| m.date);
            let since = self.thread_in_list(&row).into_iter().filter(|k| self.summary(k).is_some_and(|m| m.date > read)).collect();
            self.rows_grown.insert(row, GrownRow { seen, since });
        }
        self.row_grown = None;
    }

    /// The selected messages that stand for their row, asked before the list is taken again (`folds`:
    /// it folds conversations): none when it shows something else than it did. A row grows by mail
    /// coming in, not by a search, a filter or an arrangement that puts a message chosen as one
    /// under another.
    pub(crate) fn rows_chosen(&mut self, folds: bool) -> Vec<MessageKey> {
        let now = Showing { view: self.view.clone(), search: self.search.clone(), filter: self.filter, other: self.focus_other, folds };
        let same = self.nav.showing.as_ref() == Some(&now);
        self.nav.showing = Some(now);
        self.forget_rows_grown();
        if !folds && !self.rows_grown.is_empty() {
            // Each row is a message from now on: those chosen.
            self.selection = self.own_messages();
            self.rows_grown.clear();
        }
        if !folds || !same {
            self.row_grown = None;
            return Vec::new();
        }
        if !self.nav_fresh() || self.acts_on_named() || self.window_acting_key().is_some() || self.is_chosen_alone() {
            return Vec::new();
        }
        let own = |k: &&MessageKey| self.row_grown.as_ref() == Some(*k) || self.msg_row_of(k).and_then(|p| self.row_key(p)) == Some(*k);
        self.selection.iter().filter(own).cloned().collect()
    }

    /// The list taken again, its rows built: a row of `chosen` whose newest message is another, not
    /// among those listed `before`, is still selected. One of several, by its new key (its row is
    /// drawn so); alone, its message stays the one read and answered, and stands for the row.
    pub(crate) fn rows_follow(&mut self, chosen: Vec<MessageKey>, before: &[Arc<Summary>]) {
        let mut listed: Option<HashSet<&MessageKey>> = None;
        for k in chosen {
            let Some(row) = self.msg_row_of(&k).and_then(|p| self.row_key(p)).filter(|r| **r != k).cloned() else { continue };
            if self.row_grown.as_ref() == Some(&k) || listed.get_or_insert_with(|| before.iter().map(|m| &m.key).collect()).contains(&row) {
                continue;
            }
            if self.selection.as_slice() == std::slice::from_ref(&k) {
                self.row_grown = Some(k);
                continue;
            }
            if !self.selection.contains(&k) {
                continue;
            }
            // Everything selected: each of its messages stays so, for what marks each.
            let others = self.thread_in_list(&k).iter().any(|x| *x != k && *x != row && self.selection.contains(x));
            let GrownRow { seen, since } = match self.rows_grown.remove(&k) {
                Some(grown) if !others => grown,
                // Beside the others, one that came in since stays as it was: chosen by nobody.
                Some(grown) => {
                    self.rows_grown.insert(k.clone(), grown);
                    GrownRow::default()
                }
                None if others => GrownRow::default(),
                None => GrownRow { seen: vec![k.clone()], since: Vec::new() },
            };
            // Two conversations it made one: both were chosen.
            let grown = self.rows_grown.entry(row.clone()).or_default();
            grown.seen.extend(seen);
            grown.since.extend(since);
            grown.since.push(row.clone());
            let joined = self.selection.contains(&row);
            match self.selection.iter_mut().find(|x| **x == k) {
                Some(slot) if !others && !joined => *slot = row,
                _ if joined => self.selection.retain(|x| *x != k),
                _ => self.selection.push(row),
            }
        }
    }

    /// Do `act` with each selected row's messages selected. Where they stay (a copy, a refusal),
    /// the rows are selected again after.
    pub(crate) fn on_rows(&mut self, act: impl FnOnce(&mut Self) -> CmdResult) -> CmdResult {
        let all = self.acted_on();
        self.on_all(all, act)
    }

    /// The same for what only marks: less the messages that came in since their row was chosen.
    pub(crate) fn on_rows_seen(&mut self, act: impl FnOnce(&mut Self) -> CmdResult) -> CmdResult {
        let mut all = self.acted_on();
        if !self.acts_on_named() && self.window_acting_key().is_none() {
            let since: HashSet<&MessageKey> = self.rows_grown.values().flat_map(|g| &g.since).collect();
            all.retain(|k| !since.contains(k));
        }
        self.on_all(all, act)
    }

    fn on_all(&mut self, all: Vec<MessageKey>, act: impl FnOnce(&mut Self) -> CmdResult) -> CmdResult {
        // All of them, those that came in since included.
        let mut grown = std::mem::take(&mut self.rows_grown);
        if all == self.selection {
            let done = act(self);
            grown.retain(|k, _| self.selection.contains(k));
            self.rows_grown = grown;
            return done;
        }
        // Rows marked but for their newest: each is still selected if what it was chosen by is.
        let spared: HashSet<MessageKey> = grown.keys().filter(|k| !all.contains(k)).cloned().collect();
        let rows = std::mem::replace(&mut self.selection, all);
        let done = act(self);
        let chosen_kept = |k: &MessageKey| grown.get(k).is_some_and(|g| g.seen.is_empty() || g.seen.iter().any(|x| self.selection.contains(x)));
        let row_kept = |k: &MessageKey| self.selection.contains(k) || (spared.contains(k) && self.summary(k).is_some() && chosen_kept(k));
        let kept: Vec<MessageKey> = rows.iter().filter(|k| row_kept(k)).cloned().collect();
        if !kept.is_empty() {
            self.selection = kept;
        }
        grown.retain(|k, _| self.selection.contains(k));
        self.rows_grown = grown;
        done
    }
}
