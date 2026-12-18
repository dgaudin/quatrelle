// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: Delay Delivery on Microsoft 365, as Outlook leaves it to Exchange
//! ([`crate::exchange::delayed`]). A message held back in Quatrelle's Outbox goes to the server at
//! once with its time, and the server keeps it in the account's Outbox until then; it leaves
//! Quatrelle's only once the server said it has it. Offline, it stays here and is handed over at
//! the next connection, or sent then if its time has passed (`outbox.rs`). An EWS account's
//! waits here for its time: through EWS, a server may keep the time yet send it at once.
//!
//! The rules, first first: never before its time (only the server's taking it with its time
//! takes it out of here; refused, or anything unclear, it stays here, held), never twice (an
//! answer lost on the way marks it `unconfirmed:`, and it's only looked for on the server
//! after, never handed again by itself), never lost (it leaves here only for the server's
//! Outbox or Sent Items).

use super::*;
use crate::exchange::delayed::{Found, TIME_NOT_KEPT};

/// The most folders asked to be read again at a held message's time (`Worker::soon`).
const SOON_MAX: usize = 64;

/// After a held message's time, how long before its Outbox and Sent Items are read again: the
/// server sends it, then files it, a moment after.
const AFTER_ITS_TIME: Duration = Duration::from_secs(90);

impl Worker {
    /// Hand an Outbox message held back until `item.not_before` to the server with that time
    /// (dated then). Taken: out of the Outbox, the engine told ([`Event::ServerHolds`]), and the
    /// server's Outbox read again. The answer lost on the way: looked for on the server at once,
    /// and marked `unconfirmed:` while it isn't found there. Refused: marked so, held here.
    /// `false` when it may go later (offline, busy, the sign-in), which ends the round.
    ///
    /// Looked for on the server first: one handed over before whose leaving the Outbox couldn't
    /// be written (the disk, then Quatrelle stopped) is never handed twice.
    pub(super) fn hand_over(&mut self, item: &mut OutboxItem, raw: &[u8]) -> bool {
        match self.found_on_server(raw) {
            Ok(Some(found)) => {
                log::info!("{}: message {} is on the server already ({found:?}): not handed again", self.acc.id, item.id);
                self.taken_by_server(item, raw, found);
                return true;
            }
            Ok(None) => {}
            Err(e) if e.is_retryable() => return self.not_sent(item, e),
            // Not to be looked for on this server (a search it refuses): it can't be there twice
            // but for a disk that failed with Quatrelle stopping just then.
            Err(e) => log::warn!("{}: message {} couldn't be looked for on the server before it's handed over: {e}", self.acc.id, item.id),
        }
        let at = item.not_before;
        let dated = quatrelle_mime::with_date(raw, at);
        let r = match self.send_at(&dated, &item.recipients, at) {
            // Exchange answers as it takes it: there, it's the server's.
            Err(NetError::Unconfirmed(why)) => match self.found_on_server(&dated) {
                Ok(Some(found)) => {
                    log::info!("{}: message {}: its answer was lost, and the server has it", self.acc.id, item.id);
                    self.taken_by_server(item, &dated, found);
                    return true;
                }
                _ => Err(NetError::Unconfirmed(why)),
            },
            r => r,
        };
        match r {
            Ok(()) => {
                log::info!("{}: message {} handed to the server, to be sent at {at}", self.acc.id, item.id);
                self.held_by_server(item, at);
                true
            }
            // The server wouldn't keep its time (and wasn't asked to send it): it waits for its
            // time here, as on any other account, and goes from here then.
            Err(e) if crate::exchange::delayed::time_not_kept(&e) => {
                log::warn!("{}: message {}: {e}; it waits here, to be sent at its time", self.acc.id, item.id);
                self.kept_here(item);
                true
            }
            Err(e) => {
                log::info!("{}: message {} not handed to the server: {e}", self.acc.id, item.id);
                self.not_sent(item, e)
            }
        }
    }

    /// `item` marked to wait for its time in Quatrelle's Outbox ([`super::outbox::KEPT_HERE`]),
    /// not handed to the server again; the engine told it's still waiting. Not a refusal: what's
    /// kept with it says only that the server didn't keep the time.
    fn kept_here(&mut self, item: &mut OutboxItem) {
        item.error = Some(format!("{}{TIME_NOT_KEPT}", super::outbox::KEPT_HERE));
        if self.store.outbox_update(&self.acc.id, item).is_err() {
            log::warn!("{}: message {}: that it waits here couldn't be kept in the Outbox", self.acc.id, item.id);
            self.outbox_done.insert(item.id, Untold::Marked(Box::new(item.clone())));
        }
        self.sink.emit(Event::Queued { account: self.id(), id: item.id, error: TIME_NOT_KEPT.into() });
    }

    /// An Outbox message held back whose time has passed, about to be sent from here: looked for
    /// on the server first, which may have been handed it before (its leaving here never written,
    /// Quatrelle stopped). `Some(true)`: not there, send it; `Some(false)`: there, so it left
    /// Quatrelle's Outbox; `None`: it couldn't be looked for now (offline, busy), which ends the
    /// round. A server that won't be asked can't have it twice but for that same failed write.
    pub(super) fn may_send_here(&mut self, item: &mut OutboxItem, raw: &[u8]) -> Option<bool> {
        match self.found_on_server(raw) {
            Ok(Some(found)) => {
                log::info!("{}: message {} is on the server already ({found:?}): not sent from here", self.acc.id, item.id);
                self.taken_by_server(item, raw, found);
                Some(false)
            }
            Ok(None) => Some(true),
            Err(e) if e.is_retryable() => {
                self.not_sent(item, e);
                None
            }
            Err(e) => {
                log::warn!("{}: message {} couldn't be looked for on the server before it's sent: {e}", self.acc.id, item.id);
                Some(true)
            }
        }
    }

    /// An Outbox message that may be the server's already (`unconfirmed:`), looked for there by
    /// its Message-ID: in its Outbox, it's held there, and in Sent Items it went; either way it
    /// leaves Quatrelle's Outbox. Not found, or not asked, it stays as it is, for the user's word.
    pub(super) fn look_for_held(&mut self, item: &OutboxItem, raw: &[u8]) {
        match self.found_on_server(raw) {
            Ok(Some(found)) => self.taken_by_server(item, raw, found),
            Ok(None) => log::info!("{}: message {} may have been handed to the server; not found there", self.acc.id, item.id),
            Err(e) => log::info!("{}: message {} may have been handed to the server; it couldn't be looked for: {e}", self.acc.id, item.id),
        }
    }

    /// A message of the Outbox found on the server: waiting in its Outbox, it's held there; in
    /// Sent Items, it went. Either way it leaves Quatrelle's Outbox.
    fn taken_by_server(&mut self, item: &OutboxItem, raw: &[u8], found: Found) {
        match found {
            Found::Waiting => {
                log::info!("{}: message {} found waiting in the server's Outbox", self.acc.id, item.id);
                self.held_by_server(item, item.not_before);
            }
            Found::Sent => {
                log::info!("{}: message {} found in Sent Items: the server sent it", self.acc.id, item.id);
                if self.store.outbox_remove(&self.acc.id, item.id).is_err() {
                    self.outbox_done.insert(item.id, Untold::Sent);
                }
                self.after_sent(item.id, raw, item.sent_folder.clone());
            }
        }
    }

    /// The server holds `item` until `at`: out of the Outbox (told again if it can't be now: it
    /// mustn't go from here too), the engine told, the server's Outbox read now and it and Sent
    /// Items again a moment after its time.
    fn held_by_server(&mut self, item: &OutboxItem, at: i64) {
        if let Err(e) = self.store.outbox_remove(&self.acc.id, item.id) {
            log::error!("{}: message {} is the server's to send, but the Outbox couldn't be told: {e}", self.acc.id, item.id);
            self.outbox_done.insert(item.id, Untold::Sent);
        }
        self.sink.emit(Event::ServerHolds { account: self.id(), id: item.id, at });
        let role = |r: FolderRole| self.folders.iter().find(|f| f.role == r && f.mailbox.is_none()).map(|f| f.path.clone());
        let (outbox, sent) = (role(FolderRole::Outbox), role(FolderRole::Sent));
        if let Some(f) = &outbox
            && self.conn.is_some()
        {
            self.sync_one(f);
        }
        let wait = u64::try_from(at.saturating_sub(now())).unwrap_or(0);
        let then = Instant::now().checked_add(Duration::from_secs(wait).saturating_add(AFTER_ITS_TIME));
        for f in [outbox, sent].into_iter().flatten() {
            if let Some(then) = then
                && self.soon.len() < SOON_MAX
            {
                self.soon.push((then, f));
            }
        }
    }

    /// Hand a message to the server with the time it's to go at; an OAuth token the server
    /// refuses is renewed and the message tried once more ([`Worker::deliver`]).
    fn send_at(&mut self, raw: &[u8], recipients: &[String], at: i64) -> Result<()> {
        match self.send_at_once(raw, recipients, at) {
            Err(NetError::Auth(m)) if self.acc.oauth.is_some() => {
                log::info!("{}: handing a message to the server: token refused ({m}); refreshing it", self.acc.id);
                self.renew_token()?;
                self.send_at_once(raw, recipients, at)
            }
            r => r,
        }
    }

    fn send_at_once(&mut self, raw: &[u8], recipients: &[String], at: i64) -> Result<()> {
        if self.conn.is_none() {
            self.connect()?;
        }
        match &self.conn {
            Some(Conn::Graph(c)) => crate::graph::send_at(c, raw, recipients, at),
            // An EWS server may keep the time it's given and still send the message at once
            // when asked to (it waits only for a MAPI submission): an EWS account's message
            // waits for its time here ([`quatrelle_model::AccountConfig::server_holds_delayed`]).
            Some(Conn::Ews(_)) => Err(NetError::No(TIME_NOT_KEPT.into())),
            _ => Err(NetError::Closed("not connected".into())),
        }
    }

    /// Where a message handed to the server is there, by its Message-ID; an OAuth token the
    /// server refuses is renewed and it's asked once more.
    fn found_on_server(&mut self, raw: &[u8]) -> Result<Option<Found>> {
        match self.found_on_server_once(raw) {
            Err(NetError::Auth(m)) if self.acc.oauth.is_some() => {
                log::info!("{}: looking for a message on the server: token refused ({m}); refreshing it", self.acc.id);
                self.renew_token()?;
                self.found_on_server_once(raw)
            }
            r => r,
        }
    }

    fn found_on_server_once(&mut self, raw: &[u8]) -> Result<Option<Found>> {
        if self.conn.is_none() {
            self.connect()?;
        }
        match &self.conn {
            Some(Conn::Graph(c)) => crate::graph::found_on_server(c, raw),
            Some(Conn::Ews(c)) => crate::ews::found_on_server(c, raw),
            _ => Ok(None),
        }
    }
}
