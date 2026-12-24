// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Every account's Deleted Items emptied at once, as Quatrelle quits when that's chosen (File ›
//! Options › General): what there is to delete is said first ([`Session::deleted_items`]), and only
//! that goes, each message by its key, never a folder whole: what another device puts there in the
//! meantime, or what the account's server has and isn't listed here, stays. The changes are the
//! account's, kept in its queue until its server took them: nothing waits for a server.

use super::*;

/// The messages in an account's Deleted Items, as listed here now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeletedItems {
    pub account: String,
    /// The account as the window names it.
    pub name: String,
    pub keys: Vec<MessageKey>,
    /// More the server says it has there, not listed here (older than the mail kept).
    pub more: u32,
    /// The account's server isn't connected: they go at its next connection.
    pub later: bool,
}

impl Session {
    /// What emptying every account's own Deleted Items would delete for good: the accounts with
    /// messages in it, in the window's order. A mailbox opened in an account, and folders within
    /// Deleted Items, aren't counted: they're left as they are. Nor is an account that keeps nothing
    /// on this computer: its changes go with Quatrelle, sent or not, and this one couldn't be
    /// promised.
    pub fn deleted_items(&mut self) -> Vec<DeletedItems> {
        self.deleted_items_of(&|_| true)
    }

    fn deleted_items_of(&mut self, wanted: &dyn Fn(&str) -> bool) -> Vec<DeletedItems> {
        let folders: Vec<(String, String, String, u32, bool)> = self
            .accounts
            .iter()
            .filter(|a| wanted(&a.config.id) && !a.config.keeps_online())
            .filter_map(|a| {
                let f = a.folder(FolderRole::Trash).filter(|f| !f.archive)?;
                let connected = matches!(a.status, quatrelle_model::SyncStatus::Online { .. } | quatrelle_model::SyncStatus::Syncing { .. });
                Some((a.config.id.clone(), a.shown_name().to_string(), f.path.clone(), f.total, !a.is_local() && !connected))
            })
            .collect();
        let mut out = Vec::new();
        for (account, name, path, total, later) in folders {
            let keys: Vec<MessageKey> = self.folder_state(&account, &path).messages.iter().map(|m| m.key.clone()).collect();
            if !keys.is_empty() {
                let more = total.saturating_sub(u32::try_from(keys.len()).unwrap_or(u32::MAX));
                out.push(DeletedItems { account, name, keys, more, later });
            }
        }
        out
    }

    /// Delete for good what [`Session::deleted_items`] said, and nothing else. How many messages.
    pub fn empty_deleted(&mut self, what: &[DeletedItems]) -> usize {
        let mut gone = 0usize;
        for d in what.iter().filter(|d| !d.keys.is_empty()) {
            // An account removed meanwhile has nothing here to delete.
            if self.account(&d.account).is_none() {
                continue;
            }
            gone = gone.saturating_add(d.keys.len());
            self.apply_op(&d.account, Op::Expunge { keys: d.keys.clone(), tidy: false });
        }
        gone
    }

    /// `folder.emptyDeleted`: every account's Deleted Items, or those of the accounts named.
    pub(crate) fn empty_deleted_of(&mut self, accounts: Option<&[&str]>) -> CmdResult {
        if let Some(bad) = accounts.unwrap_or_default().iter().find(|a| self.account(a).is_none()) {
            return Err(CmdError::Params(format!("no account `{bad}`")));
        }
        let what = self.deleted_items_of(&|id| accounts.is_none_or(|a| a.contains(&id)));
        self.empty_deleted(&what);
        let said = |d: &DeletedItems| serde_json::json!({"account": d.account, "messages": d.keys.len(), "more": d.more, "later": d.later});
        Ok(serde_json::json!({"emptied": what.iter().map(said).collect::<Vec<_>>()}))
    }
}
