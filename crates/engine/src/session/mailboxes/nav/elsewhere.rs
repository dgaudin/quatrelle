// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session: the open message's conversation in the other folders of its account (the user's
//! answers in Sent Items, messages filed away), shown with it in the reading pane as Outlook
//! does, each with its folder's name. They're never in the list: its rows, their counts, the
//! folder's total and unread are its own messages'. Looked for on the window's lane
//! ([`super::looking`]), in what's kept here alone: no server is asked.
//!
//! What's done to the conversation from the list (delete, move: `opening/acted.rs`) is done to the
//! list's messages: those of other folders stay as they are, as in Outlook. One of them opened
//! from the conversation is acted on itself, as any message chosen is.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use super::looking::{Answer, Ask, ElsewhereWork, Ids, Told};
use super::*;

/// The most of a conversation's messages in the list others are looked for by (the newest).
const SEEDS_MAX: usize = 500;

/// How many pages of lists are indexed in one go: on the window's lane, a third of a second's
/// (another conversation opened meanwhile waits no longer, and other work goes by); and where
/// there's no lane (the browser), between two frames.
const PAGES_ON_LANE: usize = 16;
const PAGES_A_FRAME: usize = 1;

/// The open message's conversation in other folders.
#[derive(Default)]
pub(crate) struct Elsewhere {
    /// Its messages in the list, as looked for by.
    members: Vec<MessageKey>,
    /// Those found in other folders, oldest first.
    found: Vec<Arc<Summary>>,
    /// To look for, once the lane is free.
    asked: Option<Ask>,
    /// A look is out on the lane.
    out: bool,
    /// The number of the last look asked for.
    latest: Arc<AtomicU64>,
    answer: Arc<Mutex<Option<Answer>>>,
    ids: Arc<Mutex<Ids>>,
}

impl Elsewhere {
    pub(crate) fn get(&self, key: &MessageKey) -> Option<&Arc<Summary>> {
        self.found.iter().find(|m| m.key == *key)
    }

    /// Nothing shown nor looked for any more; what's indexed is kept.
    fn clear(&mut self) {
        self.members.clear();
        self.found.clear();
        self.asked = None;
        self.latest.fetch_add(1, Ordering::Relaxed);
    }

    /// Pages indexed and pages opened so far.
    #[cfg(test)]
    pub(crate) fn pages_read(&self) -> (u64, u64) {
        let ids = self.ids.lock().unwrap_or_else(PoisonError::into_inner);
        (ids.indexed, ids.opened)
    }

    /// What the index takes in memory.
    #[cfg(test)]
    pub(crate) fn index_bytes(&self) -> usize {
        self.ids.lock().unwrap_or_else(PoisonError::into_inner).bytes()
    }
}

impl Session {
    /// The open message's conversation has `key` in another folder than the list's.
    pub fn is_elsewhere(&self, key: &MessageKey) -> bool {
        self.elsewhere.get(key).is_some()
    }

    /// The folder a message of the open conversation is in, when it isn't the list's.
    pub fn elsewhere_folder(&self, key: &MessageKey) -> Option<&Folder> {
        self.elsewhere.get(key).and_then(|m| self.folder(&m.key.account, &m.key.folder))
    }

    /// Whether the list's row of `m` (a conversation of `count`) is the one the message read is
    /// in: an older one of it, or one of another folder. The row is lit then, and that's all: what's
    /// done on it is done to `m`, its own message, which isn't the one selected.
    pub fn row_of_reading(&self, m: &MessageKey, count: usize) -> bool {
        self.selection.len() == 1
            && self.reading.as_ref().is_some_and(|r| {
                self.selection.contains(&r.key)
                    && if self.is_elsewhere(&r.key) {
                        self.msg_row_of(&r.key).and_then(|p| self.row_key(p)) == Some(m)
                    } else {
                        count > 1 && r.thread.contains(m)
                    }
            })
    }

    /// Whether the one message selected is on no row of its own: picked in the reading pane's
    /// conversation, an older one of it or one of another folder. Rows chosen after it are chosen
    /// without it: what's done next would be done to mail not seen as chosen. (Not one that was its
    /// row's own before a newer message joined it.)
    pub fn chosen_off_rows(&self) -> bool {
        self.grown_row().is_none() && matches!(self.selection.as_slice(), [k] if self.msg_row_of(k).and_then(|p| self.row_key(p)) != Some(k))
    }

    /// A message acted on that the list doesn't hold: a window's, or the open conversation's in
    /// another folder.
    pub(super) fn unlisted(&self, key: &MessageKey) -> Option<&Arc<Summary>> {
        self.window_unlisted(key).or_else(|| self.elsewhere.get(key))
    }

    /// The list's message the open conversation is shown by, one of its own still there and not
    /// among `gone`: the newest.
    pub(crate) fn elsewhere_anchor(&self, gone: &[MessageKey]) -> Option<MessageKey> {
        self.elsewhere.members.iter().rev().find(|k| !gone.contains(k) && self.index_of(k).is_some()).cloned()
    }

    /// The selection for what acts on whole conversations: a message of another folder stands
    /// for its conversation in the list.
    pub(crate) fn conversations_selected(&mut self) {
        if let [k] = self.selection.as_slice()
            && self.is_elsewhere(k)
            && let Some(anchor) = self.elsewhere_anchor(&[])
        {
            self.selection = vec![anchor];
        }
    }

    /// Choosing several from the list: a message of another folder, on no row, isn't one of
    /// them (what's done next would be done to mail not seen as chosen).
    pub(crate) fn unselect_elsewhere(&mut self) {
        let elsewhere = &self.elsewhere;
        self.selection.retain(|k| elsewhere.get(k).is_none());
    }

    /// The message read is another folder's: back to its conversation's in the list (before the
    /// conversation is shown without them).
    pub(crate) fn leave_elsewhere(&mut self) {
        if self.reading.as_ref().is_some_and(|r| self.is_elsewhere(&r.key))
            && let Some(anchor) = self.elsewhere_anchor(&[])
        {
            self.show_message(&anchor, false);
        }
    }

    pub(crate) fn forget_elsewhere(&mut self) {
        self.elsewhere.clear();
    }

    /// Whether the open conversation shows other folders' messages: grouped by conversation and
    /// set to, in a folder's own list (not a search's, which shows what it found), and not in
    /// Deleted Items or Junk, whose mail is apart.
    fn elsewhere_wanted(&self) -> bool {
        self.prefs.conversations
            && self.prefs.conversation_folders
            && self.store.is_some()
            && self.search.is_none()
            && !matches!(self.view, View::Outbox | View::Empty)
            && self.view_folders().iter().all(|(a, f)| !self.is_apart(a, f))
    }

    /// Whether a folder's mail is no part of conversations elsewhere: Deleted Items, Junk, a
    /// server's Outbox, and the folders in them.
    fn is_apart(&self, account: &str, path: &str) -> bool {
        let apart = |p: &str| self.folder(account, p).is_some_and(|f| matches!(f.look(), FolderRole::Trash | FolderRole::Junk | FolderRole::Outbox));
        apart(path) || self.folder(account, path).is_some_and(|f| f.ancestors().any(apart))
    }

    /// The folders of `account` the conversation is looked for in: those of the same mailbox kept
    /// here, less those on screen, Deleted Items and Junk; Sent Items first.
    fn elsewhere_folders(&self, account: &str) -> Vec<String> {
        let shown = self.view_folders();
        let Some(a) = self.account(account) else { return Vec::new() };
        let mailboxes: Vec<Option<&String>> =
            a.folders.iter().filter(|f| shown.iter().any(|(sa, sf)| sa == account && *sf == f.path)).map(|f| f.mailbox.as_ref()).collect();
        let mut out: Vec<&Folder> = a
            .folders
            .iter()
            .filter(|f| f.selectable && !f.archive && !quatrelle_model::job::is_public_folder(&f.path) && mailboxes.contains(&f.mailbox.as_ref()))
            .filter(|f| !shown.iter().any(|(sa, sf)| sa == account && *sf == f.path) && !self.is_apart(account, &f.path))
            .collect();
        out.sort_by_key(|f| match f.look() {
            FolderRole::Sent => 0,
            FolderRole::Inbox => 1,
            FolderRole::Other => 2,
            // Gmail's All Mail holds a copy of everything: the folder it was filed in is said.
            _ => 3,
        });
        out.into_iter().map(|f| f.path.clone()).collect()
    }

    /// Have the conversation of `key` looked for in the other folders, unless it was already
    /// (`again`: a folder changed since).
    pub(crate) fn look_elsewhere(&mut self, key: &MessageKey, again: bool) {
        if !self.elsewhere_wanted() {
            return self.elsewhere.clear();
        }
        let from = if self.is_elsewhere(key) { self.elsewhere_anchor(&[]) } else { Some(key.clone()) };
        let members = from.map(|k| self.thread_in_list(&k)).unwrap_or_default();
        let members: Vec<MessageKey> = members.into_iter().filter(|k| k.account == key.account).collect();
        if members.is_empty() {
            return self.elsewhere.clear();
        }
        if members == self.elsewhere.members && !again {
            return;
        }
        let folders = self.elsewhere_folders(&key.account);
        let mut seeds: Vec<Arc<Summary>> = members.iter().filter_map(|k| self.index_of(k)).filter_map(|i| self.list.get(i)).cloned().collect();
        seeds.drain(..seeds.len().saturating_sub(SEEDS_MAX));
        let accounts = self.accounts.iter().map(|a| a.config.id.clone()).collect();
        let e = &mut self.elsewhere;
        // Another conversation: the last one's aren't its own.
        if !members.iter().any(|k| e.members.contains(k)) {
            e.found.clear();
        }
        e.members = members;
        let id = e.latest.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        e.asked = Some(Ask { id, account: key.account.clone(), folders, seeds, accounts, told: Told::Nothing });
    }

    /// The conversation of the message read, and its messages in other folders looked for again
    /// (`again`: whatever was found for it before).
    pub(crate) fn rethread(&mut self, again: bool) {
        let Some(key) = self.reading.as_ref().map(|r| r.key.clone()) else { return };
        self.look_elsewhere(&key, again);
        let thread = self.thread_of(&key);
        if let Some(r) = self.reading.as_mut() {
            r.thread = thread;
        }
    }

    /// A folder changed: the open conversation follows, when the folder is its own or one its
    /// messages may be in.
    pub(crate) fn rethread_after(&mut self, account: &str, folder: &str) {
        let Some(r) = self.reading.as_ref().filter(|r| r.key.account == account) else { return };
        if r.key.folder == folder || (self.elsewhere_wanted() && !self.is_apart(account, folder)) {
            self.rethread(true);
        }
    }

    /// The messages of the conversation of `key` with those found in other folders, oldest
    /// first; `listed`, those of the list.
    pub(super) fn with_elsewhere(&self, key: &MessageKey, listed: Vec<MessageKey>) -> Vec<MessageKey> {
        let e = &self.elsewhere;
        if e.found.is_empty() || !(listed.iter().any(|k| e.members.contains(k)) || self.is_elsewhere(key)) {
            return listed;
        }
        let at = |k: &MessageKey| self.summary(k).map_or(0, Summary::received_at);
        let mut all: Vec<(i64, MessageKey)> = listed.into_iter().chain(e.found.iter().map(|m| m.key.clone())).map(|k| (at(&k), k)).collect();
        all.sort_by_key(|(at, _)| *at);
        all.into_iter().map(|(_, k)| k).collect()
    }

    /// The list made again: a conversation none of whose messages is in it any more shows no
    /// other folder's.
    pub(crate) fn elsewhere_follows(&mut self, list: &[Arc<Summary>]) {
        if self.elsewhere.members.is_empty() {
            return;
        }
        let here = self.elsewhere_wanted() && self.elsewhere.members.iter().any(|k| self.nav.holds(list, k));
        if !here {
            self.elsewhere.clear();
        }
    }

    /// The look for the open conversation's messages waiting for the window's lane, when none is
    /// out: the window takes it each frame. Where there's no lane, a little of it a frame.
    pub fn take_elsewhere_work(&mut self) -> Option<ElsewhereWork> {
        let store = self.store.clone()?;
        let pages = if self.index_reading_deferred() { PAGES_ON_LANE } else { PAGES_A_FRAME };
        let e = &mut self.elsewhere;
        if e.out {
            return None;
        }
        let ask = e.asked.take()?;
        e.out = true;
        Some(ElsewhereWork { store, ask, latest: e.latest.clone(), ids: e.ids.clone(), answer: e.answer.clone(), pages })
    }

    /// Whether the open conversation is being looked for (the window comes back to see).
    pub fn looking_elsewhere(&self) -> bool {
        self.elsewhere.out || self.elsewhere.asked.is_some()
    }

    /// What the lane found, once it has ([`Session::tick`]): the conversation read shows it.
    pub(crate) fn elsewhere_found(&mut self) {
        if !self.elsewhere.out {
            return;
        }
        let Some(answer) = self.elsewhere.answer.lock().unwrap_or_else(PoisonError::into_inner).take() else { return };
        self.elsewhere.out = false;
        // Another conversation is wanted since.
        if answer.id != self.elsewhere.latest.load(Ordering::Relaxed) {
            return;
        }
        let whole = answer.more.is_none();
        self.elsewhere.asked = answer.more;
        let Some(found) = answer.found else { return };
        let mut now: Vec<Arc<Summary>> = Vec::with_capacity(found.len());
        for mut m in found {
            if self.leaving.contains_key(&m.key) {
                continue;
            }
            // As its folder in memory has it (moved or marked since the disk was read), else with
            // the changes on their way to the server.
            match self.cache.get(&(m.key.account.clone(), m.key.folder.clone())) {
                Some(st) => now.extend(st.messages.iter().find(|x| x.key == m.key && !x.flags.deleted).cloned()),
                None => {
                    self.echoes.redo(&mut m);
                    now.push(Arc::new(m));
                }
            }
        }
        // Part of them (Sent Items ahead of the rest): what was shown stays until the rest is.
        if !whole {
            let more: Vec<Arc<Summary>> = self.elsewhere.found.iter().filter(|m| !now.iter().any(|n| n.key == m.key)).cloned().collect();
            now.extend(more);
        }
        let was = self.reading.as_ref().map(|r| r.key.clone()).filter(|k| self.is_elsewhere(k));
        self.elsewhere.found = now;
        // The one read is no longer there: closed, as one gone from the list is.
        if let Some(k) = was.filter(|k| !self.is_elsewhere(k)) {
            self.selection.retain(|x| *x != k);
            self.focus = self.focus.take().filter(|x| *x != k);
            self.anchor = self.anchor.take().filter(|x| *x != k);
            self.leave_reading(None);
            self.reading = None;
        }
        self.rethread(false);
        self.revision = self.revision.wrapping_add(1);
    }

    /// The whole look done here, for the tests.
    #[cfg(test)]
    pub(crate) fn finish_elsewhere(&mut self) {
        while let Some(work) = self.take_elsewhere_work() {
            work.run();
            self.elsewhere_found();
        }
    }

    /// A change made in memory: the conversation's messages of other folders take it. A folder
    /// that isn't in memory has no list to count again: its unread count follows from them.
    pub(crate) fn change_elsewhere(&mut self, op: &Op) {
        if self.elsewhere.found.is_empty() {
            return;
        }
        let mut unread: Vec<(String, String, bool)> = Vec::new();
        let mut gone: Vec<MessageKey> = Vec::new();
        let cache = &self.cache;
        let counted = |k: &MessageKey| cache.contains_key(&(k.account.clone(), k.folder.clone()));
        for m in self.elsewhere.found.iter_mut().filter(|m| op.keys().contains(&m.key)) {
            let was = m.flags.seen;
            let leaves = match op {
                Op::Move { to, .. } => *to != m.key.folder,
                Op::Expunge { .. } | Op::MoveToDeletedItems { .. } => true,
                _ => {
                    change_message(op, Arc::make_mut(m));
                    m.flags.deleted
                }
            };
            if leaves {
                gone.push(m.key.clone());
            }
            if !counted(&m.key) && (leaves && !was || !leaves && m.flags.seen != was) {
                unread.push((m.key.account.clone(), m.key.folder.clone(), !leaves && !m.flags.seen));
            }
        }
        for (account, folder, more) in unread {
            if let Some(f) = self.account_mut(&account).and_then(|a| a.folders.iter_mut().find(|f| f.path == folder)) {
                f.unread = if more { f.unread.saturating_add(1) } else { f.unread.saturating_sub(1) };
            }
        }
        if !gone.is_empty() {
            self.elsewhere.found.retain(|m| !gone.contains(&m.key));
            if let Some(r) = self.reading.as_mut() {
                r.thread.retain(|k| !gone.contains(k));
            }
        }
    }

    /// A message replaced by its copy (its subject changed): followed among them.
    pub(crate) fn elsewhere_copied(&mut self, from: &MessageKey, to: &MessageKey) {
        for k in self.elsewhere.members.iter_mut().filter(|k| *k == from) {
            *k = to.clone();
        }
        for m in self.elsewhere.found.iter_mut().filter(|m| m.key == *from) {
            Arc::make_mut(m).key = to.clone();
        }
    }
}
