// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The session: a new data file (upstream issue #360), as Outlook's New Outlook Data File: a
//! mailbox of its own on this computer, with no server, its file where the user asked for it
//! and Deleted Items in it. Mail moved or copied there is kept there, off any server, and the
//! file is the user's: the mailbox removed, it stays where it is.

use std::path::Path;

use quatrelle_model::{Folder, FolderRole};

use super::*;

/// The longest path a data file is made at.
const PATH_MAX: usize = 4096;

impl Session {
    /// A new data file at `path`: an account on this computer named after it, its mail kept in
    /// that file from now on. Refused, and nothing made, for a name that isn't a Quatrelle data
    /// file's, a file there already, or a folder that isn't there or can't be written.
    pub fn new_data_file(&mut self, path: &str) -> CmdResult {
        self.accounts_writable()?;
        let path = path.trim();
        if path.is_empty() {
            return Err(CmdError::Params("`path` is required".into()));
        }
        if path.len() > PATH_MAX {
            return Err(CmdError::Params("`path` is too long".into()));
        }
        let Some(store) = self.store.clone() else { return Err(CmdError::Failed("Quatrelle keeps no data files here".into())) };
        let id = self.new_account_id();
        // Named after the file, as an opened one is.
        let file = path.rsplit(['/', '\\']).next().unwrap_or(path).to_string();
        let stem = file.rsplit_once('.').map_or(file.as_str(), |(s, _)| s).trim().to_string();
        let config = AccountConfig {
            id: id.clone(),
            name: if stem.is_empty() { file.clone() } else { stem },
            // Shown where an account's address would be; never an address, so never "me".
            email: file,
            color: u8::try_from(self.accounts.len() % usize::from(ACCOUNT_COLORS)).unwrap_or(0),
            ..Default::default()
        };
        self.accounts.push(AccountState {
            config,
            folders: Vec::new(),
            status: SyncStatus::Syncing { folder: String::new() },
            quota: None,
            vacation: VacationState::Unknown,
            shared_refused: Vec::new(),
            trash_refused: Vec::new(),
            connections: Vec::new(),
        });
        self.save_accounts()?;
        // Named, then made this account's; an account made for nothing goes again (its file,
        // where the user chose it, stays: it is theirs). Its file is only ever the new one: a
        // file there already is refused before it's named.
        let made = store.new_in_place(&id, Path::new(path)).and_then(|file| store.take_on_in_place(&id).map(|_| file).map_err(|e| e.to_string()));
        let file = match made {
            Ok(file) => file,
            Err(why) => {
                let _ = self.drop_account(&id, Leaves::DataFile);
                return Err(CmdError::Failed(format!("the data file can't be made: {why}")));
            }
        };
        let trash = Folder {
            account: id.clone(),
            path: "Deleted Items".into(),
            delimiter: Some('/'),
            role: FolderRole::Trash,
            selectable: true,
            ..Default::default()
        };
        if let Err(e) = store.save_folders(&id, std::slice::from_ref(&trash)) {
            let _ = self.drop_account(&id, Leaves::DataFile);
            return Err(CmdError::Failed(format!("the data file can't be made: {e}")));
        }
        if let Some(a) = self.account_mut(&id) {
            a.folders = vec![trash];
            a.status = SyncStatus::Offline;
        }
        Ok(serde_json::json!({ "account": id, "dataFile": file.display().to_string() }))
    }
}
