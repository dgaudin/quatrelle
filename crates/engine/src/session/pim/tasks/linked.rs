// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The message a task was made from (Create task), found again by its `Message-ID` among the
//! messages on this computer, wherever it was filed since. The link only names a message: it
//! never makes Quatrelle search a server or fetch anything to find one.

use quatrelle_model::MessageKey;
use quatrelle_model::thread::norm_id;

use super::*;

/// What's said when a task's message isn't among those on this computer.
pub const TASK_MESSAGE_GONE: &str = "the message this task was made from isn't on this computer";

/// The most folders whose lists are read from the disk to find a task's message (each a
/// folder's whole list): those read this session are looked through first.
const LINK_FOLDERS_READ: usize = 16;

impl Session {
    /// The message task `uid` was made from, on this computer: among the folders read this
    /// session (the task's account's first), the followed mail read from the disk, then the
    /// lists of a few folders kept on the disk (the task's account's, its Inbox first). Never
    /// the online archive's or a public folder, which aren't kept here.
    pub fn task_message(&mut self, uid: &str) -> Result<MessageKey, CmdError> {
        let t = self.find_task(uid).ok_or_else(|| CmdError::Params(format!("no task `{uid}`")))?;
        let wanted = t.task.message_id().map(norm_id).filter(|id| !id.is_empty());
        let wanted = wanted.ok_or_else(|| CmdError::Params("this task wasn't made from a message".into()))?;
        let same = |m: &Summary| !m.flags.deleted && !m.message_id.is_empty() && norm_id(&m.message_id) == wanted;
        // The folders read this session, the task's account's first.
        let mut read: Vec<&(String, String)> = self.cache.keys().collect();
        read.sort_by_key(|(a, f)| (*a != t.account, a.clone(), f.clone()));
        for k in read {
            if let Some(m) = self.cache.get(k).and_then(|st| st.messages.iter().find(|m| same(m))) {
                return Ok(m.key.clone());
            }
        }
        // The followed mail read from the disk for the To-Do List.
        {
            let g = self.disk_lists.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(m) = g.map.values().flat_map(|msgs| msgs.iter()).find(|m| same(m)) {
                return Ok(m.key.clone());
            }
        }
        // A few folders kept on the disk: the task's account's (its Inbox first), then the others'.
        let mut accounts: Vec<&crate::session::AccountState> = self.accounts.iter().collect();
        accounts.sort_by_key(|a| a.config.id != t.account);
        let mut wanted_folders: Vec<(String, String)> = Vec::new();
        for a in accounts {
            let mut folders: Vec<&quatrelle_model::Folder> = a
                .folders
                .iter()
                .filter(|f| f.selectable && !f.archive && !quatrelle_model::job::is_public_folder(&f.path))
                .filter(|f| !self.cache.contains_key(&(a.config.id.clone(), f.path.clone())))
                .collect();
            folders.sort_by_key(|f| f.role != quatrelle_model::FolderRole::Inbox);
            wanted_folders.extend(folders.into_iter().map(|f| (a.config.id.clone(), f.path.clone())));
        }
        for (account, folder) in wanted_folders.into_iter().take(LINK_FOLDERS_READ) {
            if let Some(m) = self.scan_state(&account, &folder).messages.iter().find(|m| same(m)) {
                return Ok(m.key.clone());
            }
        }
        Err(CmdError::Disabled(TASK_MESSAGE_GONE.into()))
    }

    /// Open the message task `uid` was made from in a window of its own.
    pub fn open_task_message(&mut self, uid: &str) -> CmdResult {
        let key = self.task_message(uid)?;
        self.pop_out(&key)
    }
}
