// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: the messages its server was given to send at their time (Delay
//! Delivery), as written down on this computer ([`HeldThere`]), and the user's last word on
//! them. A message deleted, taken back to be changed or asked for now while it's being handed
//! over isn't handed; the server having it already, it's taken back from there. What couldn't be
//! is said, never passed over.
//!
//! Each is written down before it's submitted, so a stop at any moment forgets neither what the
//! server may have nor what the user said of it.

use super::delayed::{AFTER_ITS_TIME, SOON_MAX, STILL_THERE};
use super::*;
use crate::exchange::delayed::{Recalled, Word};
use quatrelle_store::{Handed, Left};
use serde::{Deserialize, Serialize};

/// Where an account keeps them.
const HELD: &str = "held-there.json";
/// The most kept (a few whole mail merges), the oldest let go of first, and the longest file read.
const HELD_MAX: usize = 4096;
const HELD_BYTES: u64 = 1 << 20;
/// How long before a message the server couldn't be asked back for is asked for again.
const ASKED_BACK_AGAIN: Duration = Duration::from_secs(60);
/// This close to its time (seconds), a message isn't left in the server's Outbox for that: taken
/// out of there, it may still not go. Longer than the tries take, which something long (the
/// calendars read in full) can hold up.
const TOO_CLOSE: i64 = 300;

/// Said when a message deleted from the Outbox, or taken back to be changed, was sent already.
pub(crate) const WENT_ALREADY: &str = "a message deleted from the Outbox, or taken back to be changed, had already been sent by the server";
/// Said when such a message is the server's and it won't give it back, or nothing tells where it is.
pub(crate) const MAY_STILL_GO: &str = "a message deleted from the Outbox, or taken back to be changed, couldn't be taken back from the server and may still be sent; check the account's Outbox and Sent Items";
/// Said when the server couldn't be asked for it back for now.
pub(crate) const NOT_BACK_YET: &str = "a message deleted from the Outbox, or taken back to be changed, couldn't be taken back from the server yet and may still be sent; it's tried again as soon as the server answers";
/// Said when it's taken back from there after all, the user told before that it might still go.
pub(crate) const BACK_NOW: &str =
    "a message deleted from the Outbox, or taken back to be changed, has now been taken back from the server: it won't be sent";
/// Kept with a message asked for now that the server won't give back: sent from here, it would go twice.
pub(crate) const HELD_THERE: &str = "the server has it to send at its time and wouldn't give it back, so it wasn't sent now; delete it from the account's Outbox on the server, then send it again";
/// Kept with a message asked for now that the server took, and has nowhere any more.
pub(crate) const NOWHERE_THERE: &str = "the server took it to send at its time, and it's neither in its Outbox nor in Sent Items any more";

/// Kept with a message asked for now that's out of the server's Outbox, but that it didn't say it won't send.
pub(crate) const NOT_CALLED_OFF: &str = "it was taken back from the server, which didn't say it won't send it at its time, so it wasn't sent now; if it isn't in Sent Items after that time, send it again";

/// A message this account's server was given to send at its time, or may have been.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(in crate::worker) struct HeldThere {
    /// Its number in Quatrelle's Outbox.
    pub(in crate::worker) id: u64,
    /// Its Message-ID, without its angle brackets; empty when it has none.
    pub(in crate::worker) message_id: String,
    /// When it's to go.
    pub(in crate::worker) at: i64,
    /// The server said it has it (else its submission began, and nothing says how it ended).
    pub(in crate::worker) taken: bool,
    /// The user has another word since: it's to be taken back from there.
    pub(in crate::worker) recall: bool,
    /// The user was told it may have gone, or that it couldn't be taken back yet.
    pub(in crate::worker) told: bool,
}

impl HeldThere {
    /// How long until its server is asked what became of it: none once its time is well past.
    fn due_in(&self) -> Duration {
        let after = i64::try_from(AFTER_ITS_TIME.as_secs()).unwrap_or(i64::MAX);
        Duration::from_secs(u64::try_from(self.at.saturating_add(after).saturating_sub(now())).unwrap_or(0))
    }
}

/// When the server's Outbox (among `folders`) is to be read for the messages it was given before
/// Quatrelle last closed: a moment after each one's time.
pub(in crate::worker) fn read_again(held: &[HeldThere], folders: &[Folder]) -> Vec<(Instant, String)> {
    let Some(outbox) = folders.iter().find(|f| f.role == FolderRole::Outbox && f.mailbox.is_none()) else { return Vec::new() };
    held.iter().take(SOON_MAX).filter_map(|h| Some((Instant::now().checked_add(h.due_in())?, outbox.path.clone()))).collect()
}

/// The messages written down for `account`, none on an account whose server keeps none.
pub(in crate::worker) fn load(store: &Store, acc: &AccountConfig) -> Vec<HeldThere> {
    if !acc.server_holds_delayed() {
        return Vec::new();
    }
    store.outbox_forget_handed(&acc.id);
    let mut held: Vec<HeldThere> = store.load_account_doc_within(&acc.id, HELD, HELD_BYTES).unwrap_or_else(|e| {
        log::warn!("{}: what the server was given to send later couldn't be read: {e}", acc.id);
        Vec::new()
    });
    held.truncate(HELD_MAX);
    held
}

/// A message being handed over, and where what becomes of it is written down.
pub(super) struct Handing<'a> {
    pub(super) store: &'a Store,
    pub(super) account: &'a str,
    pub(super) item: &'a OutboxItem,
    pub(super) message_id: &'a str,
    pub(super) held: &'a mut Vec<HeldThere>,
}

impl Word for Handing<'_> {
    fn still(&self) -> bool {
        self.store.outbox_item(self.account, self.item.id).is_some_and(|i| i.not_before == self.item.not_before)
    }

    fn going(&mut self) -> bool {
        if !self.still() {
            return false;
        }
        let (id, at) = (self.item.id, self.item.not_before);
        self.held.retain(|h| h.id != id);
        self.held.push(HeldThere { id, message_id: self.message_id.to_string(), at, ..Default::default() });
        save(self.store, self.account, self.held);
        // The user's word while it was written down.
        if self.still() {
            return true;
        }
        self.held.retain(|h| h.id != id);
        save(self.store, self.account, self.held);
        false
    }
}

fn save(store: &Store, account: &str, held: &mut Vec<HeldThere>) {
    if held.len() > HELD_MAX {
        held.drain(..held.len() - HELD_MAX);
    }
    let saved = if held.is_empty() { store.remove_account_doc(account, HELD) } else { store.save_account_doc(account, HELD, held) };
    if let Err(e) = saved {
        log::warn!("{account}: what the server was given to send later couldn't be written down: {e}");
    }
}

/// What's asked of a server again that couldn't be asked, for now, not to send messages it has.
#[derive(Default)]
pub(in crate::worker) struct AsksAgain {
    /// When. The messages taken back are asked for again then too ([`Worker::withdraw_all`]).
    at: Option<Instant>,
    /// A change waits for it that takes some out of the server's Outbox.
    pub(in crate::worker) change: bool,
    /// The user was told so.
    pub(in crate::worker) said: bool,
    /// So does a message asked for now.
    send: bool,
}

impl AsksAgain {
    /// Whether it's not time yet.
    pub(in crate::worker) fn is_waiting(&self) -> bool {
        self.at.is_some_and(|at| Instant::now() < at)
    }

    /// Whether it's time, which is then past.
    pub(in crate::worker) fn is_due(&mut self) -> bool {
        self.at.take_if(|at| *at <= Instant::now()).is_some()
    }

    /// Connected anew: no more waiting.
    pub(in crate::worker) fn at_once(&mut self) {
        self.at = self.at.map(|_| Instant::now());
    }
}

/// What came of a message asked back from the server.
enum Back {
    /// It has it no more, and won't send it.
    Here,
    /// It sent it.
    Went,
    /// It isn't there, neither waiting nor sent.
    Nowhere,
    /// It won't send it, but a copy of it stays in its Outbox: why.
    Left(String),
    /// It's out of its Outbox, but nothing says it won't send it.
    Unsure,
    /// It keeps it, or won't be asked.
    Refused(String),
    /// It couldn't be asked for now.
    Later(NetError),
}

/// Whether a message to go `at` may stay in the server's Outbox while it can't be asked not to send
/// it: it isn't about to go. One whose time isn't known may be.
pub(in crate::worker) fn may_stay_there(at: Option<i64>) -> bool {
    at.is_some_and(|at| at > now().saturating_add(TOO_CLOSE))
}

impl Worker {
    pub(in crate::worker) fn save_held(&mut self) {
        // Not once the account was removed: its files would come back.
        let (store, account, held) = (&self.store, &self.acc.id, &mut self.held_there);
        store.while_kept(account, self.removals, || save(store, account, held));
    }

    /// The server has nothing (more) of the message `id`.
    pub(super) fn not_there(&mut self, id: u64) {
        if self.held_there.iter().any(|h| h.id == id) {
            self.held_there.retain(|h| h.id != id);
            self.save_held();
        }
    }

    /// `id` as it's written down, changed.
    fn write_down(&mut self, id: u64, change: impl FnOnce(&mut HeldThere)) {
        if let Some(h) = self.held_there.iter_mut().find(|h| h.id == id) {
            let was = h.clone();
            change(h);
            if *h != was {
                self.save_held();
            }
        }
    }

    /// The user was told the message `id` may have gone.
    pub(super) fn told_maybe_gone(&mut self, id: u64) {
        self.write_down(id, |h| h.told = true);
    }

    /// The server has `item` (source `raw`), to send at its time: out of the Outbox, unless the
    /// user had another word meanwhile, which is then done. Whether it's the server's.
    pub(super) fn left_to_server(&mut self, item: &OutboxItem, raw: &[u8]) -> bool {
        let message_id = crate::exchange::delayed::message_id(raw).unwrap_or_default();
        let id = item.id;
        self.held_there.retain(|h| h.id != id);
        self.held_there.push(HeldThere { id, message_id, at: item.not_before, taken: true, ..Default::default() });
        self.save_held();
        match self.store.outbox_hand(&self.acc.id, item) {
            Ok(Handed::Taken) => true,
            Ok(Handed::Gone) => {
                let _ = self.withdraw(id);
                false
            }
            // Asked for now: the round that word asked for takes it back and sends it.
            Ok(Handed::Changed) => {
                log::info!("{}: message {id} was asked for now as the server took it", self.acc.id);
                false
            }
            Err(e) => {
                log::error!("{}: message {id} is the server's to send, but the Outbox couldn't be told: {e}", self.acc.id);
                self.outbox_done.insert(id, Untold::Sent);
                true
            }
        }
    }

    /// The messages the user deleted or took back to change that the server may have, taken back
    /// from there. Those it couldn't be asked for a moment ago wait for their time to be asked
    /// again, or for the next connection. Those of a mail merge stopped, a few at a time
    /// ([`super::merges`]).
    pub(in crate::worker) fn withdraw_all(&mut self) {
        let merged = self.store.outbox_mailings_left(&self.acc.id, Left::AskedBack);
        let asked = self.store.outbox_recalls(&self.acc.id);
        let not_yet = self.conn.is_some() && self.asks_again.is_waiting();
        let mut ids: Vec<u64> = Vec::new();
        for h in &mut self.held_there {
            if merged.contains(&h.id) || (not_yet && h.recall && h.told) {
                continue;
            }
            // One whose submission began and that's no longer here was taken out by the user:
            // the server's word on it is written down before it leaves.
            if h.recall || asked.contains(&h.id) || (!h.taken && self.store.outbox_item(&self.acc.id, h.id).is_none()) {
                h.recall = true;
                ids.push(h.id);
            }
        }
        if !ids.is_empty() {
            self.save_held();
        }
        // Written down with the others: the marks have said what they had to.
        for id in asked {
            self.store.outbox_recalled(&self.acc.id, id);
        }
        for id in ids {
            let _ = self.withdraw(id);
        }
        if !merged.is_empty() && !not_yet {
            self.withdraw_merged(merged);
        }
    }

    /// The next few of `ids`, a stopped mail merge's messages the server has, taken back from
    /// there. The server not answering, the others aren't asked for before it's time again.
    fn withdraw_merged(&mut self, ids: HashSet<u64>) {
        let (mut there, lost): (Vec<u64>, Vec<u64>) = ids.into_iter().partition(|id| self.held_there.iter().any(|h| h.id == *id));
        there.sort_unstable();
        // Nothing tells where they are any more.
        if !lost.is_empty() {
            self.merge_left(&lost.iter().map(|id| (*id, Some(Left::MayGo))).collect::<Vec<_>>());
        }
        let mut waiting = there.into_iter();
        for id in waiting.by_ref().take(super::merges::STEP) {
            if !self.withdraw(id) {
                return;
            }
        }
        self.merges.left |= waiting.next().is_some();
    }

    /// The message `id`, which the user deleted or took back to change, taken back from the
    /// server; said when it can't be, or not yet (`false`). A mail merge's is counted with the
    /// others instead, once for all.
    fn withdraw(&mut self, id: u64) -> bool {
        self.write_down(id, |h| h.recall = true);
        let Some(h) = self.held_there.iter().find(|h| h.id == id).cloned() else { return true };
        let back = self.ask_back(&h.message_id);
        match &back {
            Back::Here => log::info!("{}: message {id}, deleted or taken back here, was taken back from the server", self.acc.id),
            Back::Refused(why) | Back::Left(why) => log::warn!("{}: message {id} couldn't be taken back from the server: {why}", self.acc.id),
            Back::Later(e) => log::warn!("{}: message {id} couldn't be taken back from the server for now: {e}", self.acc.id),
            Back::Went | Back::Nowhere | Back::Unsure => {}
        }
        let became = match &back {
            Back::Here => None,
            Back::Went => Some(Left::Sent),
            Back::Later(_) => Some(Left::AskedBack),
            Back::Nowhere | Back::Unsure | Back::Refused(_) | Back::Left(_) => Some(Left::MayGo),
        };
        let merged = self.merge_left(&[(id, became)]);
        match back {
            Back::Later(e) if merged => {
                let mailings = self.store.outbox_mailings(&self.acc.id);
                let mailing = mailings.iter().find(|m| m.messages.contains(&id)).map(|m| m.id).unwrap_or_default();
                self.sink.emit(Event::MailingWaits { account: self.id(), mailing, error: e.to_string(), again: true });
            }
            _ if merged => {}
            Back::Here if h.told => self.notice(BACK_NOW),
            Back::Here => {}
            Back::Went => self.notice(WENT_ALREADY),
            // Its submission had no answer, which the user knew.
            Back::Nowhere if !h.taken && h.told => {}
            Back::Nowhere | Back::Unsure | Back::Refused(_) | Back::Left(_) => self.notice(MAY_STILL_GO),
            Back::Later(_) if !h.told => self.notice(NOT_BACK_YET),
            Back::Later(_) => {}
        }
        if became == Some(Left::AskedBack) {
            self.write_down(id, |h| h.told = true);
            self.ask_back_soon();
            return false;
        }
        self.not_there(id);
        true
    }

    /// The server's Outbox looked at again in a while, and what's to be taken back with it.
    pub(in crate::worker) fn ask_back_soon(&mut self) {
        let now = Instant::now();
        let Some(mut at) = now.checked_add(ASKED_BACK_AGAIN) else { return };
        if let Some(f) = self.folders.iter().find(|f| f.role == FolderRole::Outbox && f.mailbox.is_none()).map(|f| f.path.clone()) {
            // Not one whose time is past, still to be read (a full sync goes on): that would be at once.
            match self.soon.iter().filter(|(t, g)| *g == f && *t > now && *t <= at).map(|(t, _)| *t).min() {
                Some(sooner) => at = sooner,
                None => self.soon.push((at, f)),
            }
        }
        self.asks_again.at = Some(at);
    }

    /// The Outbox sent again once the server is asked again.
    pub(super) fn send_again_soon(&mut self) {
        self.asks_again.send = true;
        self.ask_back_soon();
    }

    /// The server asked again once it's time: the messages taken back, the change that waits for it
    /// made, the message asked for now sent.
    pub(in crate::worker) fn ask_again_when_due(&mut self) {
        if !self.asks_again.is_due() {
            return;
        }
        self.withdraw_all();
        // Not connected, both are at the next connection.
        if self.conn.is_some() && std::mem::take(&mut self.asks_again.change) {
            let first = |w: &Worker| w.store.first_op(&w.acc.id).ok().flatten();
            let before = first(self);
            self.replay();
            // Undone meanwhile (the one that waits is the first): the next to wait is said.
            if !self.asks_again.change && (before.is_none() || first(self) != before) {
                self.asks_again.said = false;
            }
        }
        if self.conn.is_some() && std::mem::take(&mut self.asks_again.send) {
            self.flush_outbox();
        }
    }

    /// The messages the server was given whose time is past, Quatrelle open or not when it came:
    /// each is looked for there. One still in its Outbox wasn't sent, and the user is told, once;
    /// one that went, or that the user took out of there, is forgotten. Not to be asked now, the
    /// server is again in a while, or at the next start.
    pub(in crate::worker) fn late_on_server(&mut self) {
        let asked = self.store.outbox_mailings_left(&self.acc.id, Left::AskedBack);
        let is_due = |h: &HeldThere| h.taken && !h.recall && !asked.contains(&h.id) && h.due_in().is_zero();
        let due: Vec<HeldThere> = self.held_there.iter().filter(|h| is_due(h)).cloned().collect();
        if due.is_empty() || self.conn.is_none() || self.asks_again.is_waiting() {
            return;
        }
        let theirs = self.store.outbox_mailings_left(&self.acc.id, Left::Held);
        let (merged, due): (Vec<HeldThere>, Vec<HeldThere>) = due.into_iter().partition(|h| theirs.contains(&h.id));
        if !merged.is_empty() {
            self.merges_late(&merged);
        }
        let mut late = false;
        for h in due {
            match self.waits_there(&h.message_id) {
                Ok(there) => late |= there,
                Err(e) if e.is_retryable() => {
                    log::info!("{}: what became of a message the server was given couldn't be asked: {e}", self.acc.id);
                    self.ask_back_soon();
                    break;
                }
                Err(e) => log::warn!("{}: what became of a message the server was given can't be told: {e}", self.acc.id),
            }
            self.held_there.retain(|x| x.id != h.id);
        }
        self.save_held();
        if late {
            self.notice(STILL_THERE);
        }
    }

    /// Whether the message `message_id` is still in the server's Outbox.
    fn waits_there(&self, message_id: &str) -> Result<bool> {
        match &self.conn {
            _ if message_id.is_empty() => Ok(false),
            Some(Conn::Graph(c)) => crate::graph::waits_there(c, message_id),
            Some(Conn::Ews(c)) => crate::ews::waits_there(c, message_id),
            _ => Err(NetError::Closed("not connected".into())),
        }
    }

    /// An Outbox message asked for now that the server may have to send at its time: taken back
    /// from there first. `Some(true)`: send it; `Some(false)`: it went, or it may go yet (kept,
    /// and said); `None`: the server couldn't be asked, which ends the round.
    pub(super) fn may_send_now(&mut self, item: &mut OutboxItem, raw: &[u8]) -> Option<bool> {
        let Some(h) = self.held_there.iter().find(|h| h.id == item.id).cloned() else { return Some(true) };
        let why = match self.ask_back(&h.message_id) {
            Back::Here => {
                log::info!("{}: message {} was taken back from the server, to go now", self.acc.id, item.id);
                self.not_there(item.id);
                return Some(true);
            }
            // Called off, it goes from here; its copy there never does.
            Back::Left(why) => {
                log::warn!("{}: message {} was called off, to go now; its copy stays in the server's Outbox: {why}", self.acc.id, item.id);
                self.not_there(item.id);
                return Some(true);
            }
            Back::Went => {
                self.taken_by_server(item, raw, crate::exchange::delayed::Found::Sent);
                return Some(false);
            }
            Back::Later(e) => {
                self.not_sent(item, e);
                self.send_again_soon();
                return None;
            }
            // Told already that it may have gone, the user asked for it again: their word.
            Back::Nowhere if h.told => {
                self.not_there(item.id);
                return Some(true);
            }
            Back::Nowhere => NOWHERE_THERE.to_string(),
            Back::Unsure => NOT_CALLED_OFF.to_string(),
            Back::Refused(why) => {
                log::warn!("{}: message {} couldn't be taken back from the server to go now: {why}", self.acc.id, item.id);
                HELD_THERE.to_string()
            }
        };
        self.not_sent(item, NetError::Unconfirmed(why));
        Some(false)
    }

    /// Whether the message `raw` waits for another with its Message-ID to be taken back from the
    /// server: there, the one would be taken for the other.
    pub(super) fn behind_another(&self, id: u64, raw: &[u8]) -> bool {
        if !self.held_there.iter().any(|h| h.recall && h.id != id) {
            return false;
        }
        let mid = crate::exchange::delayed::message_id(raw).unwrap_or_default();
        self.held_there.iter().any(|h| h.recall && h.id != id && h.message_id == mid)
    }

    /// When the message `message_id` is to go from the server, as it's written down here.
    pub(in crate::worker) fn goes_at(&self, message_id: &str) -> Option<i64> {
        self.held_there.iter().find(|h| h.message_id == message_id && !message_id.is_empty()).map(|h| h.at)
    }

    /// The message `message_id` asked back from the server.
    fn ask_back(&mut self, message_id: &str) -> Back {
        if message_id.is_empty() {
            return Back::Refused("it has no Message-ID to find it by".into());
        }
        let asked = match self.ask_back_once(message_id) {
            Err(NetError::Auth(m)) if self.acc.oauth.is_some() => {
                log::info!("{}: taking a message back from the server: token refused ({m}); refreshing it", self.acc.id);
                self.renew_token().and_then(|_| self.ask_back_once(message_id))
            }
            r => r,
        };
        match asked {
            Ok(Recalled::Back) => Back::Here,
            Ok(Recalled::Sent) => Back::Went,
            Ok(Recalled::Nowhere) => Back::Nowhere,
            Ok(Recalled::Left(why)) => Back::Left(why),
            Ok(Recalled::Unsure) => Back::Unsure,
            Ok(Recalled::Still(why)) => Back::Refused(why),
            Err(e) if e.is_retryable() => Back::Later(e),
            Err(e) => Back::Refused(e.to_string()),
        }
    }

    fn ask_back_once(&mut self, message_id: &str) -> Result<Recalled> {
        if self.conn.is_none() {
            self.connect()?;
        }
        let can_wait = may_stay_there(self.goes_at(message_id));
        match &self.conn {
            Some(Conn::Graph(c)) => crate::graph::recall(c, message_id),
            Some(Conn::Ews(c)) => crate::ews::recall(c, &mut self.mapi, message_id, can_wait),
            _ => Err(NetError::Closed("not connected".into())),
        }
    }
}
