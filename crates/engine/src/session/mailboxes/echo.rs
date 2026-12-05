// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The session: its own flag and category changes to a server account's mail, coming back.
//!
//! Such a change is made in the cache in memory at once and the list patched (`patch.rs`); the
//! pool then makes it in the cache on disk and says the folder changed (`FolderChanged`). That
//! echo let go of the folder in memory, read all of it again from disk and built the list again:
//! on a folder of ten thousand messages, every Down that opened one did, a moment after.
//!
//! The changes sent are remembered, by folder, in the order they were sent (the pool makes them
//! in that order, each folder said changed once it's on disk). A `FolderChanged` while some wait
//! is taken for the oldest's echo: the folder in memory has it already, and is kept. Another
//! change on disk meanwhile (a sync) says the folder changed too, and as one more is said than
//! waited for, the last is read from disk, with everything. A change the cache on disk couldn't
//! take comes with a notice, which lets go of the account's waiting ones.

use std::collections::VecDeque;

use quatrelle_model::Flags;

use super::*;

/// Changes waiting for their echo in one folder, at most: past it the oldest is forgotten (its
/// echo then reads the folder from disk, as before).
const ECHOES_MAX: usize = 1024;
/// Seconds a change waits for its echo at most (a front end that never sends one).
const ECHO_WAIT: i64 = 60;

/// Changes sent for a server account's mail and not yet said back, by (account, folder): when
/// each was sent, and the change.
#[derive(Default)]
pub(crate) struct Echoes(HashMap<(String, String), VecDeque<(i64, Op)>>);

impl Echoes {
    /// The changes waiting for their echo made again on a message as a sync read it (it may have
    /// read it before them), in the order they were sent: it shows what was sent.
    pub(crate) fn redo(&self, m: &mut Summary) {
        let Some(q) = self.0.get(&(m.key.account.clone(), m.key.folder.clone())) else { return };
        for (_, op) in q {
            if !op.keys().iter().any(|k| k.uid == m.key.uid && k.validity == m.key.validity) {
                continue;
            }
            match op {
                Op::SetFlag { flag, on, all, .. } => flag.apply(&mut m.flags, *on, *all),
                Op::SetKeyword { keyword, on, name, .. } => m.flags.set_category(keyword, name.as_deref(), *on),
                Op::SetFollowUp { start, due, reminder, title, .. } => {
                    // Only the fields the change names: an unnamed one keeps what it had.
                    if let Some(c) = start {
                        m.flags.follow_up.start = c.value().unwrap_or(0);
                    }
                    if let Some(c) = due {
                        m.flags.follow_up.due = c.value().unwrap_or(0);
                    }
                    if let Some(c) = reminder {
                        m.flags.follow_up.reminder = c.value().unwrap_or(0);
                    }
                    if let Some(t) = title {
                        m.flags.follow_up.title = t.clone().unwrap_or_default();
                    }
                }
                // A subject changed where it is (Exchange, Microsoft 365): read before it was.
                Op::SetSubject { subject, .. } => m.subject = subject.clone(),
                _ => {}
            }
        }
    }

    /// A message the server replaced by a copy (its subject changed, issue #392): the changes
    /// waiting that name it name the copy.
    pub(crate) fn rekey(&mut self, from: &MessageKey, to: &MessageKey) {
        for (_, op) in self.0.values_mut().flatten() {
            op.rekey(from, to);
        }
    }

    /// Whether any is waiting for `account` (tests).
    #[cfg(test)]
    pub(crate) fn waiting(&self, account: &str) -> usize {
        self.0.iter().filter(|((a, _), _)| a == account).map(|(_, q)| q.len()).sum()
    }
}

impl Session {
    /// A change to mail sent to a server account (`Job::Apply`): its echo is waited for in each
    /// folder the pool says it changed (where its mail was; the folder emptied).
    pub(crate) fn expect_echo(&mut self, account: &str, op: &Op) {
        if op.is_folder_op() {
            return;
        }
        let folders: BTreeSet<&str> = match op {
            Op::EmptyFolder { path } => BTreeSet::from([path.as_str()]),
            _ => op.keys().iter().filter(|k| k.account == account).map(|k| k.folder.as_str()).collect(),
        };
        let now = self.clock.now;
        for f in folders {
            let q = self.echoes.0.entry((account.to_string(), f.to_string())).or_default();
            if q.len() >= ECHOES_MAX {
                q.pop_front();
            }
            q.push_back((now, op.clone()));
        }
    }

    /// The changes waiting for `account` forgotten: what it says changed next is read from disk.
    pub(crate) fn forget_echoes(&mut self, account: &str) {
        self.echoes.0.retain(|(a, _), _| a != account);
    }

    /// Whether `folder` changing is the echo of one of the session's own changes. A flag or
    /// category the folder in memory has already: then it's kept as it is, the list with it
    /// ([`Echo::Kept`]). A folder in memory read from disk again before the change was there gets
    /// it the way the list does, each change as its echo comes (not where a later one waiting
    /// changes the same, which says how it ends).
    pub(crate) fn echo_of(&mut self, account: &str, folder: &str) -> Echo {
        let k = (account.to_string(), folder.to_string());
        let now = self.clock.now;
        let Some(q) = self.echoes.0.get_mut(&k) else { return Echo::None };
        while q.front().is_some_and(|(at, _)| now.saturating_sub(*at) > ECHO_WAIT) {
            q.pop_front();
        }
        let Some((_, op)) = q.pop_front() else {
            self.echoes.0.remove(&k);
            return Echo::None;
        };
        if !matches!(op, Op::SetFlag { .. } | Op::SetKeyword { .. } | Op::SetFollowUp { .. }) {
            if q.is_empty() {
                self.echoes.0.remove(&k);
            }
            return Echo::Made;
        }
        let in_folder = |m: &&MessageKey| m.account == account && m.folder == folder;
        let superseded: HashSet<u32> =
            q.iter().filter(|(_, o)| same_change(o, &op)).flat_map(|(_, o)| o.keys().iter().filter(in_folder).map(|m| m.uid)).collect();
        if q.is_empty() {
            self.echoes.0.remove(&k);
        }
        let Some(st) = self.cache.get_mut(&k) else { return Echo::Made };
        let uids: HashSet<u32> =
            op.keys().iter().filter(in_folder).filter(|m| m.validity == st.validity && !superseded.contains(&m.uid)).map(|m| m.uid).collect();
        let has = |f: &Flags| match &op {
            Op::SetFlag { flag, on, .. } => flag.get(f) == *on,
            Op::SetKeyword { keyword, on, .. } => f.has(keyword) == *on,
            Op::SetFollowUp { start, due, reminder, title, .. } => {
                // Every field the change names already has its value; unnamed ones don't count.
                start.is_none_or(|c| f.follow_up.start == c.value().unwrap_or(0))
                    && due.is_none_or(|c| f.follow_up.due == c.value().unwrap_or(0))
                    && reminder.is_none_or(|c| f.follow_up.reminder == c.value().unwrap_or(0))
                    && title.as_ref().is_none_or(|t| f.follow_up.title == t.clone().unwrap_or_default())
            }
            _ => true,
        };
        if st.messages.iter().filter(|m| uids.contains(&m.key.uid)).all(|m| has(&m.flags)) {
            return Echo::Kept;
        }
        // As `apply_op_memory` makes it (a category keeps its name).
        for m in st.messages.iter_mut().filter(|m| uids.contains(&m.key.uid)) {
            let m = Arc::make_mut(m);
            match &op {
                Op::SetFlag { flag, on, all, .. } => flag.apply(&mut m.flags, *on, *all),
                Op::SetKeyword { keyword, on, name, .. } => m.flags.set_category(keyword, name.as_deref(), *on),
                Op::SetFollowUp { start, due, reminder, title, .. } => {
                    // Only the fields the change names: an unnamed one keeps what it had.
                    if let Some(c) = start {
                        m.flags.follow_up.start = c.value().unwrap_or(0);
                    }
                    if let Some(c) = due {
                        m.flags.follow_up.due = c.value().unwrap_or(0);
                    }
                    if let Some(c) = reminder {
                        m.flags.follow_up.reminder = c.value().unwrap_or(0);
                    }
                    if let Some(t) = title {
                        m.flags.follow_up.title = t.clone().unwrap_or_default();
                    }
                }
                _ => {}
            }
        }
        let visible = self.search.is_some() || self.view_folders().iter().any(|(a, f)| a == account && f == folder);
        if visible && !self.patch_list(&op) {
            self.refresh_list();
        }
        Echo::Kept
    }
}

/// What a folder said changed is ([`Session::echo_of`]).
#[derive(Debug, PartialEq)]
pub(crate) enum Echo {
    /// A flag or category changed here, which the folder in memory has: kept as it is.
    Kept,
    /// Another change made here (a move, a delete), or one to a folder not in memory: read from
    /// disk, but no sync, so its count reported next isn't news.
    Made,
    /// Not one of the session's own: synced, or changed on disk otherwise.
    None,
}

/// Whether `a` and `b` change the same flag or category (of the messages both name).
fn same_change(a: &Op, b: &Op) -> bool {
    match (a, b) {
        (Op::SetFlag { flag: x, .. }, Op::SetFlag { flag: y, .. }) => x == y,
        (Op::SetKeyword { keyword: x, .. }, Op::SetKeyword { keyword: y, .. }) => x.eq_ignore_ascii_case(y),
        // Two follow-up changes are the same one only when they name the same fields: one that
        // names the start doesn't stand in for one that names the due.
        (
            Op::SetFollowUp { start: s1, due: d1, reminder: r1, title: t1, .. },
            Op::SetFollowUp { start: s2, due: d2, reminder: r2, title: t2, .. },
        ) => s1 == s2 && d1 == d2 && r1 == r2 && t1 == t2,
        _ => false,
    }
}
