// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session: the contacts, calendar items, notes and tasks an import brought in join the account's. The import
//! writes them in a document of its own ([`IMPORT_PIM_DOC`]) and never touches the account's, which the session
//! writes whole from memory: what is changed here while an import runs, and what the import brings in, are both
//! kept. They join once it ends, however it does, and as the session opens after one cut short. The account's
//! document is saved with them first, then the import's goes: cut in between, they join again and nothing is
//! doubled ([`quatrelle_model::pim::Pim::take_in`]).

use quatrelle_model::IMPORT_PIM_DOC;
use quatrelle_model::pim::Pim;
use quatrelle_store::StoreError;

use super::*;

impl Session {
    /// As the session opens: what imports cut short left.
    pub(in crate::session) fn take_in_imports(&mut self) {
        for account in self.accounts.iter().map(|a| a.config.id.clone()).collect::<Vec<_>>() {
            self.take_in_import(&account);
        }
    }

    /// The same for a session that only reads the cache: shown with the account's, nothing written.
    pub(in crate::session) fn show_imports(&mut self) {
        for account in self.accounts.iter().map(|a| a.config.id.clone()).collect::<Vec<_>>() {
            if let Ok(Some(brought)) = self.brought_in(&account) {
                self.join_import(&account, brought);
            }
        }
    }

    /// The account's import ended, or was cut short: what it brought in joins the account's, saved with it.
    pub(in crate::session) fn take_in_import(&mut self, account: &str) {
        match self.brought_in(account) {
            Ok(Some(brought)) => {
                self.join_import(account, brought);
                self.import_taken.insert(account.to_string());
                self.save_pim(account);
            }
            Ok(None) => {}
            Err(StoreError::Damaged { .. }) => {
                // Read as none, it's set aside.
                let aside = self.store.as_ref().map(|s| s.load_account_doc::<Pim>(account, IMPORT_PIM_DOC));
                if let Some(Err(e)) = aside {
                    log::warn!("{account}: what its import brought in is damaged, and couldn't be set aside: {e}");
                }
                let name = self.account(account).map(|a| a.config.email.clone()).unwrap_or_default();
                self.notice_with(
                    "{name}: the contacts, calendar, notes and tasks its import had brought in can't be read. Open the file again to bring them in.",
                    &[("name", &name)],
                    true,
                );
            }
            // The disk's trouble: there for the next time.
            Err(e) => log::warn!("{account}: what its import brought in couldn't be read, it stays for the next start: {e}"),
        }
    }

    /// What an import left for the account; none for one whose own couldn't be read: nothing of it is saved, so it
    /// stays where it is.
    fn brought_in(&self, account: &str) -> Result<Option<Pim>, StoreError> {
        let Some(store) = self.store.as_ref().filter(|_| !self.pim_unread.contains(account)) else { return Ok(None) };
        let brought: Pim = store.load_account_doc_strict(account, IMPORT_PIM_DOC)?;
        Ok((brought != Pim::default()).then_some(brought))
    }

    fn join_import(&mut self, account: &str, mut brought: Pim) {
        brought.events.iter_mut().for_each(|e| e.event.adopt_kept_conference());
        self.pim_mut(account).take_in(brought);
    }
}
