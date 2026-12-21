// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An account's Outbox handed over to the account it became (moving to Microsoft Graph, issue
//! #403): once the old account's connections are over, never before, so that nothing waiting
//! goes twice (by the old account, then by the new one) or nowhere.

use super::*;

impl Pool {
    /// [`Job::HandOverOutbox`]: `from`'s connections told to stop, its certificates' and
    /// OpenPGP keys' secret parts kept again for `to`, and its secrets forgotten, as for a
    /// removal; then, on a thread of its own, once they have ended (a message being sent has
    /// gone, or is back in the Outbox: [`Worker::keep_unsent`]), what waits in its Outbox and the
    /// drafts kept on this computer for its server moved to `to`'s, and its files removed once
    /// nothing is left in them to send. Said either way ([`Event::OutboxHandedOver`]).
    pub(super) fn hand_over_outbox(&mut self, from: String, to: String) {
        let before = self.stopping(&from);
        // The keychain names them by the account's id, which the account on Microsoft Graph
        // doesn't keep (adapted from upstream 2895c556: they were forgotten with it, and a key
        // with no copy elsewhere was lost): kept again for it, then forgotten. One the keychain
        // won't keep for it leaves the old ones where they are, said.
        let old = self.configs.get(&from).cloned().unwrap_or_else(|| AccountConfig { id: from.clone(), ..Default::default() });
        let new = AccountConfig { id: to.clone(), ..Default::default() };
        let carried = smime::carry_all(self.creds.as_ref(), &old, &new).and_then(|()| pgp::carry_all(self.creds.as_ref(), &old, &new));
        self.forget_but_keys(&from);
        match carried {
            Ok(()) => {
                smime::forget_all(self.creds.as_ref(), &old);
                pgp::forget_all(self.creds.as_ref(), &old);
            }
            Err(e) => {
                log::warn!("{from}: its certificates and OpenPGP keys couldn't be kept for {to}: {e}");
                self.sink.emit(Event::Notice {
                    account: to.clone(),
                    message: format!(
                        "the certificates and OpenPGP keys couldn't be moved in the keychain to the account on Microsoft Graph: import them again in File › Info › Security: {e}"
                    ),
                });
            }
        }
        let (store, sink) = (self.store.clone(), self.sink.clone());
        let (f, t) = (from.clone(), to.clone());
        let spawned = std::thread::Builder::new().name("outbox-hand-over".into()).spawn(move || {
            for thread in before {
                let _ = thread.join();
            }
            sink.emit(hand_over(&store, f, t));
        });
        if let Err(e) = spawned {
            // Nothing to wait on its connections with: not moved now, which they may still be
            // sending from. The next start moves it.
            log::warn!("{from}: its Outbox can't be handed over now: {e}");
            self.sink.emit(Event::OutboxHandedOver { account: to, from, moved: 0, error: Some(e.to_string()) });
        }
    }

    /// [`Pool::forget`] but for the account's certificates and OpenPGP keys in the keychain: its
    /// passwords and Kerberos tickets gone, and its settings, given back.
    pub(super) fn forget_but_keys(&mut self, account: &str) -> Option<AccountConfig> {
        crate::stream::seen::forget(account);
        self.attempts_over(account);
        let c = self.configs.remove(account)?;
        crate::exchange::kerberos::forget_tickets_of(&c);
        self.creds.delete(&c);
        self.creds.delete_smtp(&c);
        Some(c)
    }
}

/// `from`'s Outbox moved to `to`'s ([`Store::outbox_hand_over`]), and the drafts kept on this
/// computer for its server ([`carry_drafts`]); `from`'s files removed once all of it has.
fn hand_over(store: &Store, from: String, to: String) -> Event {
    if let Err(e) = carry_drafts(store, &from, &to) {
        log::warn!("{from}: the drafts kept on this computer couldn't all go to {to}: {e}");
        return Event::OutboxHandedOver { account: to, from, moved: 0, error: Some(e.to_string()) };
    }
    match store.outbox_hand_over(&from, &to) {
        Ok(moved) => {
            log::info!("{from}: {moved} messages waiting in the Outbox handed over to {to}");
            if let Err(e) = store.delete_account(&from) {
                log::warn!("{from}: the files of the account it was couldn't be removed: {e}");
            }
            Event::OutboxHandedOver { account: to, from, moved, error: None }
        }
        Err(e) => {
            log::warn!("{from}: the Outbox couldn't all be handed over to {to}: {e}");
            Event::OutboxHandedOver { account: to, from, moved: 0, error: Some(e.to_string()) }
        }
    }
}

/// The drafts kept on this computer until `from`'s server took them ([`PENDING_DRAFTS`]), kept
/// for `to`, the account it became (adapted from upstream 2895c556: they were removed with its
/// files): filed on its server at its first connection, in its Drafts. The copies they were to
/// replace were on the old server: none is replaced. Carried again (the hand-over done again at
/// the next start), a draft is kept once, by its Message-ID. A list that can't be read, or
/// written, stops the hand-over: `from`'s files stay, and it's done again at the next start.
fn carry_drafts(store: &Store, from: &str, to: &str) -> Result<()> {
    let kept: Vec<PendingDraft> = store.load_account_doc(from, PENDING_DRAFTS)?;
    for d in kept {
        keep_draft(store, to, &d.folder, None, d.raw)?;
    }
    Ok(())
}
