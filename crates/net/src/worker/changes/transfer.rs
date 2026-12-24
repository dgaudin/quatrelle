// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Mail going to another account, a step at a time ([`transfer::Job`]): read where it is and set
//! aside on this computer ([`read`]), then filed in its target and checked there. The state of
//! each message is in the carnet before what it announces is done; the events only say what the
//! carnet has already.

use std::collections::BTreeMap;

use quatrelle_model::job::transfer::{self, TransferState};

use super::*;

mod deposit;
mod find;
mod limits;
mod read;
mod targets;
mod verify;

pub(in crate::worker) use deposit::Given;
pub(super) use verify::searched;

/// Why a step waits when its account has no connection.
pub(crate) const OFFLINE: &str = "the account is offline";
/// Why a step that panicked waits: it goes again at the account's next connection.
const UNEXPECTED: &str = "it stopped unexpectedly";

/// `work` for `job`, its answer said whatever happens: the session waits for one.
fn answered(sink: &Sink, job: transfer::Job, work: impl FnOnce(&transfer::Job) -> Option<transfer::Event>) {
    let event = connect::fenced(|| work(&job)).unwrap_or_else(|| {
        log::error!("{}: a step of a transfer failed unexpectedly", job.account());
        job.waits(UNEXPECTED)
    });
    if let Some(event) = event {
        sink.emit(Event::Transfer { event });
    }
}

/// The finished entries `keys` of a lot out of its carnet: never one that isn't settled.
fn settle(store: &Store, account: &str, lot: u64, keys: &[MessageKey]) -> transfer::Event {
    let keys: BTreeSet<&MessageKey> = keys.iter().collect();
    let done = store.update_transfer_lot(account, lot, |l| {
        l.entries.retain(|e| !(e.settled() && keys.contains(&e.key)));
        l.entries.is_empty()
    });
    let done = done.unwrap_or_else(|e| {
        log::warn!("{account}: the transfer {lot} can't be put in order: {e}");
        Some(false)
    });
    transfer::Event::Settled { account: account.to_string(), lot, done: done.unwrap_or(true) }
}

/// A step done on this computer alone, with the changes to the cache (the pool's thread for
/// them): the source read from the cache while its account is offline, the carnet put in order.
pub(crate) fn transfer_here(store: &Store, sink: &Sink, job: transfer::Job) {
    answered(sink, job, |job| match job {
        transfer::Job::Read { account, lot } => Some(read::from_the_cache(store, account, *lot)),
        transfer::Job::File { account, from, lot, .. } => {
            let known = store.load_accounts().ok().and_then(|all| all.into_iter().find(|a| a.id == *account));
            match known {
                Some(to) if to.is_local() || to.pop.is_some() => Some(file_here(store, sink, &to, from, *lot)),
                // One with a server gets its mail there, by its own thread.
                Some(_) => job.clone().waits(OFFLINE),
                // Removed meanwhile: nothing goes anywhere.
                None => Some(deposit::target_gone(store, account, from, *lot)),
            }
        }
        transfer::Job::Settle { account, lot, keys } => Some(settle(store, account, *lot, keys)),
        transfer::Job::Find { account, folder, undo, ids, .. } => Some(find::in_the_cache(store, account, folder, *undo, ids)),
        // Of an account with a server: its list here may be old.
        transfer::Job::Check { account, folder, undo, keys } => Some(find::originals(store, account, folder, *undo, keys, false)),
    });
}

/// The next messages filed in an account whose mail is on this computer, its list told of them.
fn file_here(store: &Store, sink: &Sink, to: &AccountConfig, from: &str, lot: u64) -> transfer::Event {
    let folder = store.transfer_lot(from, lot).ok().flatten().map(|l| l.to_folder);
    let (event, _) = deposit::file_step(store, to, from, lot, &mut targets::Here { store, account: &to.id });
    if let (Some(folder), true) = (folder, gained(&event)) {
        sink.emit(Event::FolderChanged { account: to.id.clone(), folder });
    }
    event
}

/// Whether a step filed something.
fn gained(event: &transfer::Event) -> bool {
    matches!(event, transfer::Event::Filed { filed, .. } if !filed.is_empty())
}

impl Worker {
    /// The next messages filed on the account's server; one that can't be reached is seen to as
    /// for any job.
    fn file_transfer(&mut self, from: &str, lot: u64) -> Option<transfer::Event> {
        let (store, to) = (self.store.clone(), self.acc.clone());
        if to.pop.is_some() {
            return Some(file_here(&store, &self.sink, &to, from, lot));
        }
        let waits = |why: &str| transfer::Job::File { account: to.id.clone(), from: from.into(), lot, local: false }.waits(why);
        if self.conn.is_none() {
            if self.auth_failed {
                return waits(OFFLINE);
            }
            if let Err(e) = self.connect() {
                let why = e.to_string();
                self.connect_failed(e);
                return waits(&why);
            }
        }
        // Asked again now, for what was read before the folder's limit was known.
        if let Some(l) = store.transfer_lot(from, lot).ok().flatten() {
            self.ask_folder_limit(&l.to_folder);
            if self.conn.is_none() {
                return waits(OFFLINE);
            }
        }
        self.going.begin(deposit::STEP_WITHIN, self.rest.stop_flag());
        let (mut event, stopped) = deposit::file_step(&store, &to, from, lot, self);
        self.number_copies(from, lot, &mut event);
        // A step that had nothing to do with it, or the last one: cancelled, say.
        if self.going.is_forsaken() || matches!(event, transfer::Event::Filed { more: false, .. }) {
            self.give_up_begun();
        }
        if let Some(e) = stopped {
            self.stopped_by(e);
        }
        Some(event)
    }

    /// The numbers the copies just filed have in this account's lists from now on, said with them where
    /// ids aren't numbers: the session knows them by it from other mail of the same Message-ID as they
    /// come in. Kept before they are said where new mail is looked for: read back after a stop, the
    /// numbering gives them no other. (Elsewhere the folder's sync, next, keeps them.)
    fn number_copies(&mut self, from: &str, lot: u64, event: &mut transfer::Event) {
        let transfer::Event::Filed { filed, numbers, .. } = event else { return };
        if filed.is_empty() || !self.acc.is_api() {
            return;
        }
        for (_, id) in filed.iter() {
            match self.jstate.number(id) {
                Ok(n) => numbers.push((id.clone(), n)),
                // The session does without: the first to come in is taken for it.
                Err(e) => log::warn!("{}: a copy has no number yet: {e}", self.acc.id),
            }
        }
        let folder = self.store.transfer_lot(from, lot).ok().flatten().map(|l| l.to_folder);
        let looked_at = |f: &quatrelle_model::Folder| Some(&f.path) == folder.as_ref() && matches!(f.role, FolderRole::Inbox | FolderRole::Junk);
        if self.folders.iter().any(looked_at) {
            self.save_jstate();
        }
    }

    /// A step stopped by `e`: the connection is made again, at once or after the server's while,
    /// and the session goes on with its transfers once it is.
    fn stopped_by(&mut self, e: NetError) {
        if e.is_fatal() || e.is_refused_sign_in() {
            self.failed(e);
        } else {
            // Too many requests, or an error of another kind (the carnet not written): never left
            // at that, or nothing would ask for the rest again.
            log::info!("{}: a transfer waits: {e}", self.acc.id);
            self.conn = None;
            self.next_attempt = Instant::now() + LATER_EVERY;
        }
    }

    /// What was begun in Microsoft 365 and nobody asks for any more is taken away.
    fn give_up_begun(&mut self) {
        if let Some(Conn::Graph(c)) = self.conn.as_ref() {
            c.give_up(&mut self.going);
        }
    }

    /// When the step the server asked to wait for goes.
    pub(in crate::worker) fn parked_until(&self) -> Option<Instant> {
        self.parked.as_ref().and_then(|_| self.going.held())
    }

    /// Do the step kept for later, once the server's while is over; with no connection, it waits
    /// for one as any does. Whether there was one to see to.
    pub(in crate::worker) fn unpark(&mut self) -> bool {
        // Nobody came back for it: cancelled while there was no connection.
        if self.parked.is_none() && self.going.is_stale() {
            self.give_up_begun();
        }
        if self.conn.is_some() && self.going.held().is_some() {
            return false;
        }
        let Some(job) = self.parked.take() else { return false };
        if self.conn.is_some() {
            self.transfer(job);
        } else if let Some(event) = job.waits(OFFLINE) {
            self.sink.emit(Event::Transfer { event });
        }
        true
    }

    /// The account stops: the step kept for later is answered, and what was begun taken away, as
    /// nothing goes on with it from here.
    pub(in crate::worker) fn leave_transfers(&mut self) {
        if let Some(event) = self.parked.take().and_then(|job| job.waits(OFFLINE)) {
            self.sink.emit(Event::Transfer { event });
        }
        self.give_up_begun();
    }

    pub(super) fn transfer(&mut self, job: transfer::Job) {
        // The server asked to wait: this goes then, and everything else the account does goes on.
        if matches!(job, transfer::Job::File { .. }) && self.conn.is_some() && self.going.held().is_some() {
            self.parked = Some(job);
            return;
        }
        // The folder is read again once the last of a lot is in it, or as much as could be.
        let folder = match &job {
            transfer::Job::File { from, lot, .. } => self.store.transfer_lot(from, *lot).ok().flatten().map(|l| l.to_folder),
            _ => None,
        };
        // Their keywords that aren't categories, which a mailbox of Microsoft 365 has nowhere for:
        // kept here on the copies. (Its categories are given by name, and its listing says them.)
        let named = match &job {
            transfer::Job::File { from, lot, .. } if self.acc.graph.is_some() => self.keywords_to_keep(from, *lot),
            _ => Vec::new(),
        };
        let mut filed: Vec<(MessageKey, String)> = Vec::new();
        let mut look = false;
        let sink = self.sink.clone();
        answered(&sink, job, |job| match job {
            transfer::Job::Read { lot, .. } => Some(self.read_transfer(*lot)),
            transfer::Job::File { from, lot, .. } => {
                let event = self.file_transfer(from, *lot);
                look = event.as_ref().is_some_and(gained);
                if let Some(transfer::Event::Filed { filed: those, .. }) = &event {
                    filed.clone_from(those);
                }
                event
            }
            transfer::Job::Settle { account, lot, keys } => Some(settle(&self.store, account, *lot, keys)),
            transfer::Job::Find { folder, undo, ids, .. } => Some(self.find_copies(folder, *undo, ids)),
            transfer::Job::Check { folder, undo, keys, .. } => Some(self.check_originals(folder, *undo, keys)),
        });
        if let Some(folder) = folder.filter(|_| look && self.conn.is_some() && self.acc.pop.is_none()) {
            self.sync_one(&folder);
            self.keep_keywords(&folder, &filed, &named);
        }
    }

    /// The keywords of each message of a lot on its way to a mailbox whose listing says none.
    fn keywords_to_keep(&self, from: &str, lot: u64) -> Vec<(MessageKey, Vec<(String, String)>)> {
        let own = |k: &str| [quatrelle_model::FOLLOW_UP_COMPLETE, quatrelle_model::REPLIED_ALL].iter().any(|o| k.eq_ignore_ascii_case(o));
        let entries = self.store.transfer_lot(from, lot).ok().flatten().map(|l| l.entries).unwrap_or_default();
        let kept = |marks: transfer::TransferMarks| {
            marks.categories.into_iter().filter(|(k, n)| !k.is_empty() && n.is_empty() && !own(k)).collect::<Vec<_>>()
        };
        entries.into_iter().map(|e| (e.key, kept(e.marks))).filter(|(_, k)| !k.is_empty()).collect()
    }

    /// Those of the messages just `filed` in `folder`, put on their copies in its list.
    fn keep_keywords(&self, folder: &str, filed: &[(MessageKey, String)], named: &[(MessageKey, Vec<(String, String)>)]) {
        let mut on: BTreeMap<(&str, &str), Vec<MessageKey>> = BTreeMap::new();
        for (key, id) in filed {
            let Some((_, keywords)) = named.iter().find(|(k, _)| k == key) else { continue };
            let Some(uid) = self.jstate.known(id) else { continue };
            let copy = MessageKey { account: self.acc.id.clone(), folder: folder.to_string(), validity: crate::jmap::VALIDITY, uid };
            for (keyword, name) in keywords {
                on.entry((keyword, name)).or_default().push(copy.clone());
            }
        }
        if on.is_empty() {
            return;
        }
        for ((keyword, name), keys) in on {
            let name = Some(name).filter(|n| !n.is_empty()).map(str::to_string);
            if let Err(e) = self.store.apply_op(&self.acc.id, &Op::SetKeyword { keys, keyword: keyword.into(), on: true, name }) {
                log::warn!("{}: the categories of mail brought from another account weren't kept: {e}", self.acc.id);
            }
        }
        self.sink.emit(Event::FolderChanged { account: self.acc.id.clone(), folder: folder.to_string() });
    }
}
