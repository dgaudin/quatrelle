// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The message a task was made from (Create task), found again by its `Message-ID` among the
//! messages on this computer, wherever it was filed since. The link only names a message: it
//! never makes Quatrelle search a server or fetch anything to find one.
//!
//! What's in memory is looked through at once. The rest is every folder's list kept on the disk
//! (a big mailbox has a hundred of them and more, each read whole): where the window has a lane
//! for it, they're read there ([`LinkWork`]), never on the window's thread, and the message opens
//! once it's found; it's said not to be here only once every list was read. Where there is no
//! lane (the browser, the command line, the tests), they're read in the call, one after the
//! other. Either way the lists read for it don't go into the memory cache.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

use quatrelle_model::MessageKey;
use quatrelle_model::thread::norm_id;
use quatrelle_store::Store;

use super::*;

/// What's said when a task's message isn't among those on this computer.
pub const TASK_MESSAGE_GONE: &str = "the message this task was made from isn't on this computer";

/// Looks asked for while another is out, at most: an older one waiting is let go.
const LINK_ASKS_MAX: usize = 8;

/// What a look out on the lane found, once it's done: the message's key, or `None` when no list
/// had it.
type Answer = Arc<Mutex<Option<Option<MessageKey>>>>;

/// The looks through the folders' lists on the disk for tasks' messages.
#[derive(Default)]
pub(crate) struct LinkLook {
    /// Asked, waiting for the lane: the Message-ID and the folders to read, in that order.
    asked: VecDeque<(String, Vec<(String, String)>)>,
    /// The Message-ID looked for on the lane now (or on its way there).
    out: Option<String>,
    answer: Answer,
}

/// Work for the window's lane: a task's message looked for through folders' lists kept on the
/// disk, one list at a time.
pub struct LinkWork {
    store: Store,
    wanted: String,
    folders: Vec<(String, String)>,
    answer: Answer,
}

impl LinkWork {
    pub fn run(self) {
        let answer = &self.answer;
        // Nobody waits for it any more (the session is gone): the lists left aren't read.
        let found = find_in_lists(&self.store, &self.wanted, &self.folders, || Arc::strong_count(answer) > 1);
        *answer.lock().unwrap_or_else(PoisonError::into_inner) = Some(found);
    }
}

/// The message with Message-ID `wanted` (bare, as [`norm_id`] makes it) in the first of
/// `folders` whose list on the disk has it. A list that can't be read is passed over; `go_on` is
/// asked before each.
fn find_in_lists(store: &Store, wanted: &str, folders: &[(String, String)], go_on: impl Fn() -> bool) -> Option<MessageKey> {
    for (account, folder) in folders {
        if !go_on() {
            return None;
        }
        match store.load_folder(account, folder) {
            Ok(st) => {
                if let Some(m) = st.messages.iter().find(|m| is_it(m, wanted)) {
                    return Some(m.key.clone());
                }
            }
            Err(e) => log::warn!("a folder's list couldn't be read to find a task's message: {e}"),
        }
    }
    None
}

/// Whether `m` is the message with Message-ID `wanted` (bare), and not deleted.
fn is_it(m: &Summary, wanted: &str) -> bool {
    !m.flags.deleted && !m.message_id.is_empty() && same_id(&m.message_id, wanted)
}

/// Whether Message-ID `id` is `wanted` (bare) once [`norm_id`] makes it bare: compared as it
/// goes, without making a string of each message's.
fn same_id(id: &str, wanted: &str) -> bool {
    if id == wanted {
        return true;
    }
    let mut bare = id.chars().filter(|c| !c.is_control() && !c.is_whitespace()).take(998).skip_while(|c| *c == '<');
    wanted.chars().all(|w| bare.next() == Some(w)) && bare.all(|c| c == '>')
}

impl Session {
    /// The message task `uid` was made from, on this computer: among the folders read this
    /// session (the task's account's first), the followed mail read from the disk, then the
    /// lists of every folder kept on the disk (the task's account's, its Inbox first). Never the
    /// online archive's or a public folder, which aren't kept here. `None`: those lists are
    /// being read on the window's lane ([`Session::take_link_work`]), and the message opens once
    /// it's found there.
    pub fn task_message(&mut self, uid: &str) -> Result<Option<MessageKey>, CmdError> {
        let t = self.find_task(uid).ok_or_else(|| CmdError::Params(format!("no task `{uid}`")))?;
        let wanted = t.task.message_id().map(norm_id).filter(|id| !id.is_empty());
        let wanted = wanted.ok_or_else(|| CmdError::Params("this task wasn't made from a message".into()))?;
        // The folders read this session, the task's account's first.
        let mut read: Vec<&(String, String)> = self.cache.keys().collect();
        read.sort_by_key(|(a, f)| (*a != t.account, a.clone(), f.clone()));
        for k in read {
            if let Some(m) = self.cache.get(k).and_then(|st| st.messages.iter().find(|m| is_it(m, &wanted))) {
                return Ok(Some(m.key.clone()));
            }
        }
        // The followed mail read from the disk for the To-Do List.
        {
            let g = self.disk_lists.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(m) = g.map.values().flat_map(|msgs| msgs.iter()).find(|m| is_it(m, &wanted)) {
                return Ok(Some(m.key.clone()));
            }
        }
        // Every folder kept on the disk: the task's account's (its Inbox first), then the others'.
        let mut accounts: Vec<&crate::session::AccountState> = self.accounts.iter().collect();
        accounts.sort_by_key(|a| a.config.id != t.account);
        let mut folders: Vec<(String, String)> = Vec::new();
        for a in accounts {
            let mut kept: Vec<&quatrelle_model::Folder> = a
                .folders
                .iter()
                .filter(|f| f.selectable && !f.archive && !quatrelle_model::job::is_public_folder(&f.path))
                .filter(|f| !self.cache.contains_key(&(a.config.id.clone(), f.path.clone())))
                .collect();
            kept.sort_by_key(|f| f.role != quatrelle_model::FolderRole::Inbox);
            folders.extend(kept.into_iter().map(|f| (a.config.id.clone(), f.path.clone())));
        }
        let Some(store) = self.store.clone().filter(|_| !folders.is_empty()) else {
            return Err(CmdError::Disabled(TASK_MESSAGE_GONE.into()));
        };
        if !self.index_reading_deferred() {
            // No lane: read here, as they come.
            return find_in_lists(&store, &wanted, &folders, || true).map(Some).ok_or_else(|| CmdError::Disabled(TASK_MESSAGE_GONE.into()));
        }
        let look = &mut self.link_look;
        if look.out.as_deref() != Some(wanted.as_str()) && !look.asked.iter().any(|(w, _)| *w == wanted) {
            if look.asked.len() >= LINK_ASKS_MAX {
                look.asked.pop_front();
            }
            look.asked.push_back((wanted, folders));
        }
        Ok(None)
    }

    /// Open the message task `uid` was made from in a window of its own: at once when it's in
    /// memory (or where there's no lane), else once the lane has found it.
    pub fn open_task_message(&mut self, uid: &str) -> CmdResult {
        match self.task_message(uid)? {
            Some(key) => self.pop_out(&key),
            None => Ok(serde_json::json!({"looking": true})),
        }
    }

    /// The work for the window's lane, when a task's message is to be looked for and no look is
    /// out: the window sends it to its lane each frame there's one.
    pub fn take_link_work(&mut self) -> Option<LinkWork> {
        let store = self.store.clone()?;
        let look = &mut self.link_look;
        if look.out.is_some() {
            return None;
        }
        let (wanted, folders) = look.asked.pop_front()?;
        look.out = Some(wanted.clone());
        Some(LinkWork { store, wanted, folders, answer: look.answer.clone() })
    }

    /// Whether a task's message is being looked for on the lane (the window comes back to see).
    pub fn task_message_looking(&self) -> bool {
        self.link_look.out.is_some() || !self.link_look.asked.is_empty()
    }

    /// What the lane's look found, once it's done (each frame, [`Session::tick`]): the message
    /// opened in a window of its own, or said not to be on this computer.
    pub(crate) fn task_message_found(&mut self) {
        if self.link_look.out.is_none() {
            return;
        }
        let Some(found) = self.link_look.answer.lock().unwrap_or_else(PoisonError::into_inner).take() else { return };
        self.link_look.out = None;
        match found {
            Some(key) => {
                if let Err(e) = self.pop_out(&key) {
                    log::warn!("a task's message couldn't be opened: {e}");
                }
            }
            None => self.notice(TASK_MESSAGE_GONE, true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A message's id is compared as [`norm_id`] makes it bare, without a string made for each.
    #[test]
    fn message_ids_compare_bare() {
        for (id, wanted) in [
            ("a@x", "a@x"),
            ("<a@x>", "a@x"),
            ("<<a@x>>", "a@x"),
            (" <a\r\n@x> ", "a@x"),
            ("<a@x>b>", "a@x"),
            ("<a@x>b>", "a@x>b"),
            ("<a@xy>", "a@x"),
            ("<a@x", "a@x"),
            ("a@", "a@x"),
            ("", "a@x"),
        ] {
            assert_eq!(same_id(id, wanted), norm_id(id) == wanted, "{id:?} against {wanted:?}");
        }
    }
}
