// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Delete in another mailbox opened here whose Deleted Items isn't listed: the server is asked to
//! put the mail there first ([`Op::MoveToDeletedItems`]), as Outlook deletes in it. Refused, the
//! mail stays, Delete in that mailbox is for good from then on, and the window asks whether to
//! delete what was refused for good, once it's back (commands never open a window).

use super::*;

/// Most messages kept waiting for that question.
const MAX_REFUSED: usize = 1000;

impl Session {
    /// The server wouldn't put `keys` (mail of `account`) in their mailbox's Deleted Items: their
    /// mailboxes delete for good from now on, and they wait for the window's question.
    pub(crate) fn trash_refused(&mut self, account: &str, keys: &[MessageKey]) {
        let owners: Vec<String> = match self.account(account) {
            Some(a) => keys.iter().filter_map(|k| a.folder_mailbox(&k.folder)).collect(),
            None => return,
        };
        if let Some(a) = self.account_mut(account) {
            for owner in owners {
                if !a.trash_refused.iter().any(|m| m.eq_ignore_ascii_case(&owner)) {
                    a.trash_refused.push(owner);
                }
            }
        }
        for k in keys.iter().filter(|k| k.account == account) {
            if self.refused_deletes.len() >= MAX_REFUSED {
                break;
            }
            if !self.refused_deletes.contains(k) {
                self.refused_deletes.push(k.clone());
            }
        }
    }

    /// The mail the server wouldn't put in Deleted Items that is back in its folder (read again
    /// since): for the window to ask whether to delete it for good (`mail.deleteRefused` with
    /// these `keys`), once. `None` while none is back.
    pub fn take_refused_delete(&mut self) -> Option<Vec<MessageKey>> {
        let back: Vec<MessageKey> = self.refused_deletes.iter().filter(|k| self.message_by_id(&k.to_id()).is_some()).cloned().collect();
        if back.is_empty() {
            return None;
        }
        self.refused_deletes.clear();
        Some(back)
    }

    /// Delete these messages for good, wherever they are (`mail.deleteRefused`): those this
    /// computer still has, by account. How many.
    pub(crate) fn delete_keys_for_good(&mut self, keys: &[MessageKey]) -> CmdResult {
        self.refuse_archive_mail(keys.iter())?;
        let mut by_account: BTreeMap<String, Vec<MessageKey>> = BTreeMap::new();
        for k in keys.iter().filter(|k| k.folder != OUTBOX && self.message_by_id(&k.to_id()).is_some()) {
            let list = by_account.entry(k.account.clone()).or_default();
            if !list.contains(k) {
                list.push(k.clone());
            }
        }
        let n: usize = by_account.values().map(Vec::len).sum();
        if n == 0 {
            return Err(CmdError::Disabled("those messages are no longer here".into()));
        }
        self.selection.retain(|k| !keys.contains(k));
        if self.reading.as_ref().is_some_and(|r| keys.contains(&r.key)) {
            self.reading = None;
        }
        for (a, keys) in by_account {
            self.apply_op(&a, Op::Expunge { keys, tidy: false });
        }
        Ok(serde_json::json!({ "deleted": n }))
    }
}
