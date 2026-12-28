// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Colleagues' private items, withheld (the rule is the model's, `pim/others/withheld.rs`): out of
//! what a version before it kept on disk, once, and never changed from here.

use quatrelle_model::pim::{PARKED_DOC, withhold_events};

use super::*;

impl Session {
    /// Out of an account's calendar and contacts as they were read from disk (`p`), and, the
    /// first time, of the appointments set aside in their own document. Whether `p` is to be
    /// written again: something was there, or this first time to be remembered.
    pub(in crate::session::pim) fn withhold_kept(store: &Store, account: &str, p: &mut Pim) -> bool {
        let mut write = p.withhold_private();
        if !p.private_withheld {
            // (Not read: looked at again at the next start.)
            let Ok(mut aside) = store.load_account_doc::<Vec<StoredEvent>>(account, PARKED_DOC) else { return write };
            let n = withhold_events(&mut aside, &p.calendars);
            if n > 0 {
                log::info!("{account}: {n} private appointments of other people's no longer kept");
                if let Err(e) = store.save_account_doc(account, PARKED_DOC, &aside) {
                    // Looked at again at the next start.
                    log::warn!("{account}: the appointments set aside couldn't be written: {e}");
                    return write;
                }
            }
            p.private_withheld = true;
            write = true;
        }
        write
    }

    /// Why `e` can't be changed or deleted: a private appointment in a colleague's calendar, of
    /// which only the time is known here. Written back, it would lose its title and all the rest.
    pub(crate) fn withheld_refusal(&self, account: &str, e: &StoredEvent) -> Option<CmdError> {
        self.withheld(account, e)
            .then(|| CmdError::Disabled("a private appointment in someone else's calendar can't be opened or changed from here".into()))
    }

    /// Whether only the time of `e` is known here ([`Pim::withheld`]).
    pub fn withheld(&self, account: &str, e: &StoredEvent) -> bool {
        self.pim.get(account).is_some_and(|p| p.withheld(e))
    }
}
