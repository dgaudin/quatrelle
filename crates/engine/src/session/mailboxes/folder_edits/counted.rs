// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session: what a folder's row in the folder pane counts, its unread mail or all its items.

use super::*;

impl Session {
    /// Whether the user chose to see how many items `folder` holds rather than how many are unread.
    pub fn counts_items(&self, account: &str, folder: &str) -> bool {
        self.prefs.total_folders.iter().any(|f| f.account == account && f.folder == folder)
    }

    /// Count all of a folder's items in the folder pane, or its unread mail again (`on: None`
    /// switches it): that folder's alone, not those within it, as Outlook's Properties. Drafts
    /// and the Outbox always count their items.
    pub fn set_counts_items(&mut self, account: &str, folder: &str, on: Option<bool>) -> CmdResult {
        let Some(f) = self.folder(account, folder) else {
            return Err(CmdError::Params(format!("no folder `{folder}` in account `{account}`")));
        };
        if matches!(f.look(), FolderRole::Drafts | FolderRole::Outbox) {
            return Err(CmdError::Params(format!("`{folder}` always counts its items")));
        }
        if !f.selectable {
            return Err(CmdError::Params(format!("`{folder}` holds folders only")));
        }
        let on = on.unwrap_or(!self.counts_items(account, folder));
        self.prefs.total_folders.retain(|f| f.account != account || f.folder != folder);
        if on {
            self.prefs.total_folders.push(FolderRef { account: account.to_string(), folder: folder.to_string() });
        }
        Ok(serde_json::json!({ "on": on }))
    }
}
