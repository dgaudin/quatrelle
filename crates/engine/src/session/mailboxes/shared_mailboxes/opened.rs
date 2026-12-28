// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Someone else's Contacts or Tasks opened from an Exchange account by their address (Outlook's
//! Open Shared Contacts, Open Shared Tasks): read from their mailbox with the account's own at
//! each sync, read-only. Their address book is a shared one (no contact in it is changed from
//! here); their tasks are kept apart from the account's (`Pim::others_tasks`), where no task
//! command finds them. Nothing opens by itself: only the user's own address typed or chosen.

use quatrelle_model::pim::{BookInfo, MAX_SHARED_FOLDERS, shared_book_id, shared_tasks_id};

use super::*;

/// What of someone else's is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharedFolder {
    Contacts,
    Tasks,
}

impl Session {
    /// The on-premises Exchange account other people's contacts and tasks are read through: the
    /// one asked for, else the first.
    fn ews_account(&self, wanted: Option<&str>) -> Result<String, CmdError> {
        let why = "someone else's contacts and tasks open from an Exchange account (Microsoft 365's aren't read yet)";
        let a = match wanted {
            Some(id) => self.account(id).ok_or_else(|| CmdError::Params(format!("no account `{id}`")))?,
            None => {
                self.accounts.iter().find(|a| a.config.ews.is_some() && a.config.graph.is_none()).ok_or_else(|| CmdError::Disabled(why.into()))?
            }
        };
        if a.config.ews.is_none() || a.config.graph.is_some() || a.is_local() {
            return Err(CmdError::Disabled(why.into()));
        }
        Ok(a.config.id.clone())
    }

    /// Open `email`'s Contacts or Tasks from `account` (else the first Exchange one): read at the
    /// next sync, which starts now.
    pub fn open_shared_folder(&mut self, what: SharedFolder, account: Option<&str>, email: &str) -> CmdResult {
        let account = self.ews_account(account)?;
        let email = email.trim().to_ascii_lowercase();
        let ok =
            quatrelle_model::addr::parse_list(&email).is_ok_and(|l| l.len() == 1 && l.first().is_some_and(|a| a.email.eq_ignore_ascii_case(&email)));
        if !ok || email.contains(['/', '\\']) {
            return Err(CmdError::Params(format!("not an email address: {email}")));
        }
        // By the field's own rule: a list or a group has no mailbox to read.
        if !quatrelle_model::addr::Accepts::MAILBOX.takes(self.addressee_kind(Some(&account), &email)) {
            return Err(CmdError::Params(format!("not a mailbox to open: {email}")));
        }
        if self.account(&account).is_some_and(|a| a.config.email.eq_ignore_ascii_case(&email)) {
            return Err(CmdError::Params("that's this account's own".into()));
        }
        let p = self.pim_mut(&account);
        let (list, id) = match what {
            SharedFolder::Contacts => (&mut p.shared_books, shared_book_id(&email)),
            SharedFolder::Tasks => (&mut p.shared_tasks, shared_tasks_id(&email)),
        };
        if !list.contains(&email) {
            if list.len() >= MAX_SHARED_FOLDERS {
                return Err(CmdError::Params(format!("at most {MAX_SHARED_FOLDERS} other people's can be open")));
            }
            list.push(email.clone());
        }
        // Their address book listed at once, empty until the sync brings it.
        if what == SharedFolder::Contacts && !p.books.iter().any(|b| b.id == id) {
            p.books.push(BookInfo { id: id.clone(), name: email.clone(), read_only: true, ctag: String::new() });
        }
        self.after_pim_change(&account, true);
        Ok(serde_json::json!({"account": account, "id": id}))
    }

    /// Close `email`'s Contacts or Tasks: they go from this computer.
    pub fn close_shared_folder(&mut self, what: SharedFolder, account: Option<&str>, email: &str) -> CmdResult {
        let email = email.trim().to_ascii_lowercase();
        let opened = |p: &quatrelle_model::pim::Pim| match what {
            SharedFolder::Contacts => p.shared_books.contains(&email),
            SharedFolder::Tasks => p.shared_tasks.contains(&email),
        };
        let account = self.pim.iter().find(|(a, p)| account.is_none_or(|w| w == a.as_str()) && opened(p)).map(|(a, _)| a.clone());
        let Some(account) = account else { return Err(CmdError::Params(format!("nothing of {email}'s is open"))) };
        let p = self.pim_mut(&account);
        match what {
            SharedFolder::Contacts => {
                let id = shared_book_id(&email);
                p.shared_books.retain(|e| *e != email);
                p.books.retain(|b| b.id != id);
                p.cards.retain(|c| c.book != id);
            }
            SharedFolder::Tasks => {
                let id = shared_tasks_id(&email);
                p.shared_tasks.retain(|e| *e != email);
                p.others_tasks.retain(|t| t.list != id);
            }
        }
        self.after_pim_change(&account, false);
        Ok(serde_json::json!({"closed": email}))
    }
}
