// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: Delay Delivery on Microsoft 365 and Exchange, as Outlook leaves it to
//! Exchange ([`crate::exchange::delayed`]). A message held back in Quatrelle's Outbox goes to the
//! server at once with its time, and the server keeps it in the account's Outbox until then; it
//! leaves Quatrelle's only once the server said it has it. Offline, it stays here and is handed
//! over at the next connection, or sent then if its time has passed (`outbox.rs`). An Exchange
//! server takes it through MAPI over HTTP ([`crate::exchange::mapi`]); where that's refused, the
//! message waits here for its time.
//!
//! The rules, first first: never before its time (only the server's taking it with its time
//! takes it out of here; refused, or anything unclear, it stays here, held), never twice (an
//! answer lost on the way marks it `unconfirmed:`, and it's only looked for on the server
//! after, never handed again by itself), never lost (it leaves here only for the server's
//! Outbox or Sent Items).
//!
//! The user's last word goes before all of it: a message deleted, taken back to be changed or
//! asked for now while it's being handed over isn't the server's to send ([`super::held`]).

use super::held::{Handing, HeldThere};
use super::*;
use crate::exchange::delayed::{Found, TIME_NOT_KEPT, not_any_more};

/// The most folders asked to be read again at a held message's time (`Worker::soon`).
const SOON_MAX: usize = 64;

/// After a held message's time, how long before its Outbox and Sent Items are read again: the
/// server sends it, then files it, a moment after.
const AFTER_ITS_TIME: Duration = Duration::from_secs(90);

/// Said when a message given to the server to send at its time is still in its Outbox a moment
/// after it.
pub(crate) const STILL_THERE: &str = "a message the server was to send is still in its Outbox after its time; open the Outbox to check it";

/// Said (in the log, and kept with the message) when a copy that wasn't submitted couldn't be
/// taken out of the server's Outbox, or had left it.
const COPY_THERE: &str = "a copy of it in the server's Outbox couldn't be taken back";

/// What the server has of a message, once its copies that were never submitted are taken back.
enum OnServer {
    /// It's the server's: waiting in its Outbox, or sent.
    Taken(Found),
    /// Only copies never submitted, taken out: it isn't, and won't be.
    TakenBack,
    Nowhere,
}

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
        match self.on_server(item.id, raw) {
            Ok(OnServer::Taken(found)) => {
                log::info!("{}: message {} is on the server already ({found:?}): not handed again", self.acc.id, item.id);
                self.taken_by_server(item, raw, found);
                return true;
            }
            Ok(OnServer::TakenBack | OnServer::Nowhere) => {}
            Err(e) if e.is_retryable() || matches!(e, NetError::Unconfirmed(_)) => return self.not_sent(item, e),
            // Not to be looked for on this server (a search it refuses): it can't be there twice
            // but for a disk that failed with Quatrelle stopping just then.
            Err(e) => log::warn!("{}: message {} couldn't be looked for on the server before it's handed over: {e}", self.acc.id, item.id),
        }
        let at = item.not_before;
        let dated = quatrelle_mime::with_date(raw, at);
        let r = match self.send_at(item, &dated) {
            // Exchange answers as it takes it: there, it's the server's.
            Err(NetError::Unconfirmed(why)) => match self.on_server(item.id, &dated) {
                Ok(OnServer::Taken(found)) => {
                    log::info!("{}: message {}: its answer was lost, and the server has it", self.acc.id, item.id);
                    self.taken_by_server(item, &dated, found);
                    return true;
                }
                // It never was submitted, and nothing of it is left there.
                Ok(OnServer::TakenBack) => Err(NetError::No(TIME_NOT_KEPT.into())),
                _ => Err(NetError::Unconfirmed(why)),
            },
            r => r,
        };
        // Unclear, what may be there stays written down; anything else, nothing is.
        if r.as_ref().is_err_and(|e| !matches!(e, NetError::Unconfirmed(_))) {
            self.not_there(item.id);
        }
        match r {
            Ok(()) => {
                log::info!("{}: message {} handed to the server, to be sent at {at}", self.acc.id, item.id);
                self.held_by_server(item, &dated);
                true
            }
            // Deleted, taken back to be changed, or asked for now (which has a round of its own).
            Err(e) if not_any_more(&e) => {
                log::info!("{}: message {} not handed to the server: deleted or changed here meanwhile", self.acc.id, item.id);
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
        match self.mark(item) {
            Ok(true) => {}
            // The user had another word on it meanwhile.
            Ok(false) => return,
            Err(_) => {
                log::warn!("{}: message {}: that it waits here couldn't be kept in the Outbox", self.acc.id, item.id);
                self.outbox_done.insert(item.id, Untold::Marked(Box::new(item.clone())));
            }
        }
        self.sink.emit(Event::Queued { account: self.id(), id: item.id, error: TIME_NOT_KEPT.into() });
    }

    /// An Outbox message held back whose time has passed, about to be sent from here: looked for
    /// on the server first, which may have been handed it before (its leaving here never written,
    /// Quatrelle stopped). `Some(true)`: not there, send it; `Some(false)`: there, so it left
    /// Quatrelle's Outbox; `None`: it couldn't be looked for now (offline, busy), which ends the
    /// round. A server that won't be asked can't have it twice but for that same failed write.
    pub(super) fn may_send_here(&mut self, item: &mut OutboxItem, raw: &[u8]) -> Option<bool> {
        match self.on_server(item.id, raw) {
            Ok(OnServer::Taken(found)) => {
                log::info!("{}: message {} is on the server already ({found:?}): not sent from here", self.acc.id, item.id);
                self.taken_by_server(item, raw, found);
                Some(false)
            }
            Ok(OnServer::TakenBack | OnServer::Nowhere) => Some(true),
            Err(e) if e.is_retryable() => {
                self.not_sent(item, e);
                None
            }
            // A copy there may go yet, or went: the user's word.
            Err(e @ NetError::Unconfirmed(_)) => {
                self.not_sent(item, e);
                Some(false)
            }
            Err(e) => {
                log::warn!("{}: message {} couldn't be looked for on the server before it's sent: {e}", self.acc.id, item.id);
                Some(true)
            }
        }
    }

    /// An Outbox message that may be the server's already (`unconfirmed:`), looked for there by
    /// its Message-ID: submitted in its Outbox, it's held there, and in Sent Items it went; either
    /// way it leaves Quatrelle's Outbox. Not found, or not asked, it stays as it is, for the
    /// user's word. Found never submitted, it's taken back from there and marked to go from here:
    /// `true`.
    pub(super) fn look_for_held(&mut self, item: &mut OutboxItem, raw: &[u8]) -> bool {
        match self.on_server(item.id, raw) {
            Ok(OnServer::Taken(found)) => self.taken_by_server(item, raw, found),
            Ok(OnServer::TakenBack) => {
                self.kept_here(item);
                return true;
            }
            Ok(OnServer::Nowhere) => log::info!("{}: message {} may have been handed to the server; not found there", self.acc.id, item.id),
            Err(e) => log::info!("{}: message {} may have been handed to the server; it couldn't be looked for: {e}", self.acc.id, item.id),
        }
        false
    }

    /// What the server has of the message `id`, whose source is `raw`. Copies left in its Outbox
    /// without having been submitted ([`Found::Unsent`]) are taken back first, so the message can
    /// go from here or be handed over again without going twice. One that can't be, or that left
    /// meanwhile without being found in Sent Items, may have gone or may go:
    /// [`NetError::Unconfirmed`].
    fn on_server(&mut self, id: u64, raw: &[u8]) -> Result<OnServer> {
        let copies = match self.found_on_server(raw)? {
            Some(Found::Unsent(copies)) => copies,
            Some(found) => return Ok(OnServer::Taken(found)),
            None => return Ok(OnServer::Nowhere),
        };
        log::info!("{}: message {id} is in the server's Outbox but was never submitted: taken back from there", self.acc.id);
        let taken = match &self.conn {
            Some(Conn::Ews(c)) => crate::ews::take_back(c, &copies),
            _ => Err(NetError::Closed("not connected".into())),
        };
        match taken {
            Ok(true) => {
                self.not_there(id);
                Ok(OnServer::TakenBack)
            }
            Ok(false) => match self.found_on_server(raw)? {
                Some(found @ (Found::Waiting | Found::Sent)) => Ok(OnServer::Taken(found)),
                Some(Found::Unsent(_)) | None => Err(NetError::Unconfirmed(COPY_THERE.into())),
            },
            Err(e) if e.is_retryable() => Err(e),
            Err(e) => {
                log::warn!("{}: message {id}: {COPY_THERE}: {e}", self.acc.id);
                Err(NetError::Unconfirmed(COPY_THERE.into()))
            }
        }
    }

    /// A message of the Outbox found on the server: waiting in its Outbox, it's held there; in
    /// Sent Items, it went. Either way it leaves Quatrelle's Outbox.
    pub(super) fn taken_by_server(&mut self, item: &OutboxItem, raw: &[u8], found: Found) {
        match found {
            Found::Waiting => {
                log::info!("{}: message {} found waiting in the server's Outbox", self.acc.id, item.id);
                self.held_by_server(item, raw);
            }
            Found::Sent => {
                log::info!("{}: message {} found in Sent Items: the server sent it", self.acc.id, item.id);
                if self.store.outbox_remove(&self.acc.id, item.id).is_err() {
                    self.outbox_done.insert(item.id, Untold::Sent);
                }
                self.not_there(item.id);
                self.after_sent(item.id, raw, item.sent_folder.clone());
            }
            // Never the server's ([`Worker::on_server`] took it back): it stays here.
            Found::Unsent(_) => {}
        }
    }

    /// The server holds `item` until its time: out of the Outbox (told again if it can't be now:
    /// it mustn't go from here too), the engine told, the server's Outbox read now and it and Sent
    /// Items again a moment after its time. Another word of the user's on it meanwhile, it's
    /// taken back from there instead ([`Worker::left_to_server`]).
    fn held_by_server(&mut self, item: &OutboxItem, raw: &[u8]) {
        let at = item.not_before;
        if !self.left_to_server(item, raw) {
            return;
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

    /// The messages an Exchange server was given whose time is past, its Outbox just read again:
    /// one still there wasn't sent, and the user is told, once.
    pub(in crate::worker) fn late_on_server(&mut self) {
        let after = i64::try_from(AFTER_ITS_TIME.as_secs()).unwrap_or(i64::MAX);
        let past = now();
        let is_due = |h: &HeldThere| h.taken && !h.recall && h.at.saturating_add(after) <= past;
        let due: Vec<HeldThere> = self.held_there.iter().filter(|h| is_due(h)).cloned().collect();
        if due.is_empty() {
            return;
        }
        self.held_there.retain(|h| !is_due(h));
        self.save_held();
        let outbox = self.folders.iter().find(|f| f.role == FolderRole::Outbox && f.mailbox.is_none()).map(|f| f.path.clone());
        let Some(listed) = outbox.and_then(|f| self.store.load_folder(&self.acc.id, &f).ok()) else { return };
        let late = |d: &HeldThere| listed.messages.iter().any(|m| crate::exchange::delayed::same_id(&m.message_id, &d.message_id));
        if self.acc.ews.is_some() && due.iter().any(late) {
            self.notice(STILL_THERE);
        }
    }

    /// Hand a message to the server with the time it's to go at; an OAuth token the server
    /// refuses is renewed and the message tried once more ([`Worker::deliver`]).
    fn send_at(&mut self, item: &OutboxItem, raw: &[u8]) -> Result<()> {
        match self.send_at_once(item, raw, false) {
            Err(NetError::Auth(m)) if self.acc.oauth.is_some() => {
                log::info!("{}: handing a message to the server: token refused ({m}); refreshing it", self.acc.id);
                self.renew_token()?;
                self.send_at_once(item, raw, true)
            }
            r => r,
        }
    }

    /// `renewed`: the token was just renewed for this.
    fn send_at_once(&mut self, item: &OutboxItem, raw: &[u8], renewed: bool) -> Result<()> {
        if self.conn.is_none() {
            self.connect()?;
        }
        let message_id = crate::exchange::delayed::message_id(raw).unwrap_or_default();
        let (to, at) = (&item.recipients, item.not_before);
        let mut word = Handing { store: &self.store, account: &self.acc.id, item, message_id: &message_id, held: &mut self.held_there };
        match &self.conn {
            Some(Conn::Graph(c)) => crate::graph::send_at(c, raw, to, at, &mut word),
            // Made there by EWS, submitted through MAPI over HTTP; refused, it waits here.
            Some(Conn::Ews(c)) => crate::exchange::mapi::submit::send_at(c, &mut self.mapi, raw, to, at, renewed, &mut word),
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
