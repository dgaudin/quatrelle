// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An account's Outbox handed over to the account it became (moving to Microsoft Graph, issue
//! #403): once the old account's connections are over, never before, so that nothing waiting
//! goes twice (by the old account, then by the new one) or nowhere.

use super::*;

impl Pool {
    /// [`Job::HandOverOutbox`]: `from`'s connections told to stop and its secrets forgotten, as
    /// for a removal; then, on a thread of its own, once they have ended (a message being sent
    /// has gone, or is back in the Outbox: [`Worker::keep_unsent`]), what waits in its Outbox
    /// moved to `to`'s, and its files removed once nothing is left in them to send. Said either
    /// way ([`Event::OutboxHandedOver`]).
    pub(super) fn hand_over_outbox(&mut self, from: String, to: String) {
        let before = self.stopping(&from);
        self.forget(&from);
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
}

/// `from`'s Outbox moved to `to`'s ([`Store::outbox_hand_over`]), `from`'s files removed once all
/// of it has.
fn hand_over(store: &Store, from: String, to: String) -> Event {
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
