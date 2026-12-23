// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The second half of a transfer: what was set aside filed in the target's folder, and checked
//! there. That a message is about to be handed over is written before it is, with how the folder
//! stands ([`TransferState::Sending`]); so an answer that never comes, or that says anything but
//! the truth, is settled by what the folder has gained since ([`sending_verdict`]): the one new
//! copy is ours, none means filing it again, and what can't be told leaves the original alone.
//! A server's « done » is never enough: the copy is looked at where it says it is. A copy is one
//! message's only: one given to a message is never another's, and the session lets no other lot
//! into a folder while a message on its way there is unanswered.

use std::collections::VecDeque;

use quatrelle_model::job::transfer::{
    Event, Halt, JMAP_ONE_PER_MESSAGE_ID, StepOf, TRANSFER_BEFORE_MAX, TRANSFER_DISK_FULL, TRANSFER_GRAPH_BUSY, TRANSFER_GRAPH_LEFT,
    TRANSFER_LOOKS_MAX, TRANSFER_LOST, TRANSFER_MAYBE_TWICE, TRANSFER_QUOTA, TRANSFER_STEP_MESSAGES, TRANSFER_TARGET_CHANGED, TRANSFER_UNCONFIRMED,
    TransferEntry, TransferLot, Verdict, sending_verdict, target_server,
};

use super::*;

/// How long a step lasts, the message in hand aside: what else the account has to do waits for one
/// at most. A message that goes there part by part stops there too, and goes on at the next one.
pub(super) const STEP_WITHIN: Duration = if cfg!(test) { Duration::from_secs(2) } else { Duration::from_secs(15) };

/// How a folder stands before a message goes into it: the UID it gives next, when it says, else
/// the copies of the message it has already.
#[derive(Default)]
pub(super) struct Stands {
    pub uid_next: Option<u32>,
    pub before: Vec<String>,
}

/// What the server said of a message handed over.
pub(super) enum Handed {
    /// Made, with this id.
    Made(String),
    /// It had this message already, and keeps one of each.
    There(String),
    /// No id, or no answer.
    Unsaid,
    /// Not whole yet, and nothing of it in the folder: it goes on at the next step.
    Partly,
    /// The same, once the connection that failed is back.
    Held(NetError),
}

/// An account mail is filed in, as this module needs it: a server's, or one on this computer.
pub(super) trait Target {
    /// How `folder` stands for this message, before it is filed.
    fn stands(&mut self, folder: &str, e: &TransferEntry) -> Result<Stands>;
    /// The message filed, once; its state says how many times it was before.
    fn file(&mut self, folder: &str, e: &TransferEntry, raw: &[u8]) -> Result<Handed>;
    /// Whether the message `id` is there, in `folder`, and is this one, whose source is `raw`:
    /// all of it that such a server keeps.
    fn holds(&mut self, folder: &str, id: &str, e: &TransferEntry, raw: &[u8]) -> Result<bool>;
    /// The copies of the message (its source `raw`, when it's still here) `folder` has now, from
    /// `uid_next` on: their ids; `None` when nothing tells this message from others.
    fn copies(&mut self, folder: &str, e: &TransferEntry, uid_next: Option<u32>, raw: Option<&[u8]>) -> Result<Option<Vec<String>>>;
    /// Whether nothing is left elsewhere of a message given up, whose source is `raw` when it's
    /// still here: what was begun of it is taken away.
    fn tidied(&mut self, _folder: &str, _raw: Option<&[u8]>) -> bool {
        true
    }
    /// The message `id` of `folder` is this one's copy, and no other's from now on.
    fn give(&mut self, _folder: &str, _e: &TransferEntry, _id: &str) {}
    /// The copies in `folder` given so to messages with this one's Message-ID ([`Target::give`]):
    /// a server's list may be a moment behind what it was just handed.
    fn given(&self, _folder: &str, _e: &TransferEntry) -> Vec<String> {
        Vec::new()
    }
}

/// The copies last given to a message ([`Target::give`]): each its folder, the message's
/// Message-ID, and its id.
#[derive(Default)]
pub(in crate::worker) struct Given(VecDeque<(String, Option<String>, String)>);

impl Given {
    /// Enough for what a server's list may be behind by.
    const MAX: usize = 1_000;

    pub(super) fn add(&mut self, folder: &str, e: &TransferEntry, id: &str) {
        if self.0.len() >= Self::MAX {
            self.0.pop_front();
        }
        self.0.push_back((folder.to_string(), e.message_id.clone(), id.to_string()));
    }

    pub(super) fn to(&self, folder: &str, e: &TransferEntry) -> Vec<String> {
        self.0.iter().filter(|(f, mid, _)| f == folder && *mid == e.message_id).map(|(_, _, id)| id.clone()).collect()
    }
}

/// What became of one message.
enum Done {
    Filed(String),
    Kept(String),
    /// Its source set aside is gone: it is read again.
    Unread,
    /// Cancelled meanwhile, or no longer in the carnet.
    Passed,
    /// Nothing changes till later.
    Wait(NetError),
    /// It goes on at the next step, or once the connection is back.
    Partly,
    Held(NetError),
    /// Neither it nor the ones after it go in.
    Full(&'static str),
}

/// Whether the server's (or our own) word is final: asked again, it would be the same.
fn is_refusal(e: &NetError) -> bool {
    matches!(e, NetError::No(_) | NetError::Bad(_) | NetError::Gone(_) | NetError::Refused(_))
}

/// Whether a refusal says the target mailbox has no room left.
fn is_quota(e: &NetError) -> bool {
    let (NetError::No(s) | NetError::Bad(s) | NetError::Refused(s) | NetError::Later(s)) = e else { return false };
    let s = s.to_ascii_lowercase();
    ["overquota", "errorquotaexceeded"].iter().any(|q| s.contains(q))
}

fn disk_full(e: &NetError) -> bool {
    matches!(e, NetError::Store(quatrelle_store::StoreError::Io { source, .. }) if source.kind() == std::io::ErrorKind::StorageFull)
}

/// One step's surroundings: the lot, and the account it goes to.
struct Deposit<'a> {
    store: &'a Store,
    /// The account the lot is kept with.
    from: &'a str,
    lot: u64,
    folder: &'a str,
}

impl Deposit<'_> {
    /// Write an entry's new state, when it still is as `is` says; whether it was.
    fn write(&self, key: &MessageKey, is: impl Fn(&TransferState) -> bool, state: TransferState) -> Result<bool> {
        let written =
            self.store.update_transfer_lot(self.from, self.lot, |l| l.entry_mut(key).filter(|e| is(&e.state)).map(|e| e.state = state).is_some())?;
        Ok(written == Some(true))
    }

    /// Count one more look for a message handed over with no answer, before it's done (whatever
    /// becomes of it is counted); whether there were enough of them.
    fn looked(&self, e: &TransferEntry) -> Result<bool> {
        if !matches!(e.state, TransferState::Sending { .. }) {
            return Ok(false);
        }
        let looks = self.store.update_transfer_lot(self.from, self.lot, |l| {
            l.entry_mut(&e.key).map(|e| {
                e.looks = e.looks.saturating_add(1);
                e.looks
            })
        })?;
        Ok(looks.flatten().is_some_and(|n| n > TRANSFER_LOOKS_MAX))
    }

    /// The server asked to come back later: that look doesn't count. One that isn't taken back only
    /// makes the wait shorter.
    fn not_looked(&self, key: &MessageKey) {
        let back = self.store.update_transfer_lot(self.from, self.lot, |l| l.entry_mut(key).map(|e| e.looks = e.looks.saturating_sub(1)));
        if let Err(e) = back {
            log::warn!("{}: transfer {}: a look is counted all the same: {e}", self.from, self.lot);
        }
    }

    /// Whether the folder had the message `id` before this one was handed over.
    fn had(&self, sending: &TransferState, id: &str) -> bool {
        let TransferState::Sending { before, uid_next, .. } = sending else { return false };
        before.iter().any(|b| b == id) || uid_next.is_some_and(|next| id.parse::<u32>().is_ok_and(|u| u < next))
    }

    /// See one message in: written, handed over, checked; again while nothing arrives. The copies
    /// `taken` are other messages' (of this lot, or given before): never this one's.
    fn one(&self, target: &mut dyn Target, e: &TransferEntry, taken: &[String]) -> Result<Done> {
        let mut state = e.state.clone();
        let raw = e.sha256.as_deref().map(|sha| self.store.staged_source(self.from, self.lot, sha)).transpose()?.flatten();
        // Those first: they are few, and a folder may have as many copies as an entry can name.
        let but_taken = |before: &[String]| -> Vec<String> {
            taken.iter().chain(before.iter().filter(|b| !taken.contains(b))).take(TRANSFER_BEFORE_MAX).cloned().collect()
        };
        loop {
            // Handed over before, how it went unknown: what the folder has gained says it.
            let (stands, tries) = match &state {
                TransferState::Sending { before, uid_next, tries } => {
                    let now = match target.copies(self.folder, e, *uid_next, raw.as_deref()) {
                        Ok(Some(now)) => now,
                        Err(e) if !is_refusal(&e) => return Err(e),
                        // Nothing to look by, or the folder can't be looked in.
                        _ => return Ok(Done::Kept(TRANSFER_UNCONFIRMED.into())),
                    };
                    let before = but_taken(before);
                    match sending_verdict(&before, &now, *tries) {
                        // The only new one, and looked at as one the server names is.
                        Verdict::Filed(id) => match raw.as_deref().map(|raw| target.holds(self.folder, &id, e, raw)) {
                            Some(Ok(true)) => return Ok(Done::Filed(id)),
                            Some(Err(e)) if !is_refusal(&e) => return Err(e),
                            // Not this one, or its source is gone from here and nothing tells.
                            _ => return Ok(Done::Kept(TRANSFER_MAYBE_TWICE.into())),
                        },
                        Verdict::Kept(why) => return Ok(Done::Kept(why.into())),
                        // As it stood the first time: a copy that comes late is still a new one.
                        Verdict::Again => (Stands { uid_next: *uid_next, before }, *tries),
                    }
                }
                _ => match target.stands(self.folder, e) {
                    Ok(stands) => (stands, 0),
                    Err(e) if is_refusal(&e) => return Ok(Done::Kept(e.to_string())),
                    Err(e) => return Err(e),
                },
            };
            let Some(raw) = &raw else { return Ok(Done::Unread) };
            let before = but_taken(&stands.before);
            let sending = TransferState::Sending { before, uid_next: stands.uid_next, tries: tries.saturating_add(1) };
            if !self.write(&e.key, |s| *s == state, sending.clone())? {
                return Ok(Done::Passed);
            }
            let was = std::mem::replace(&mut state, sending);
            let handed = target.file(self.folder, &TransferEntry { state: state.clone(), ..e.clone() }, raw);
            let named = match &handed {
                // The id of a copy that was there before isn't this one's, whatever the server says.
                Ok(Handed::Made(id)) if !self.had(&state, id) => Some(id),
                // Nor the one copy a server keeps for two messages: the other's original may be gone.
                Ok(Handed::There(id)) if self.had(&state, id) => return Ok(Done::Kept(JMAP_ONE_PER_MESSAGE_ID.into())),
                Ok(Handed::There(id)) => Some(id),
                _ => None,
            };
            if let Some(id) = named {
                match target.holds(self.folder, id, e, raw) {
                    Ok(true) => return Ok(Done::Filed(id.clone())),
                    Err(e) if !is_refusal(&e) => return Err(e),
                    _ => {}
                }
            }
            match handed {
                // Not there, for sure: as if it hadn't been tried.
                Ok(Handed::Partly) => {
                    self.write(&e.key, |s| *s == state, was)?;
                    return Ok(Done::Partly);
                }
                Ok(Handed::Held(why)) => {
                    self.write(&e.key, |s| *s == state, was)?;
                    return Ok(Done::Held(why));
                }
                // Said done and not found, or not said: looked for.
                Ok(_) | Err(NetError::Unconfirmed(_)) => {}
                Err(e) if is_quota(&e) => return Ok(Done::Full(TRANSFER_QUOTA)),
                Err(NetError::Refused(why)) if why == TRANSFER_GRAPH_BUSY => return Ok(Done::Full(TRANSFER_GRAPH_BUSY)),
                Err(e) if disk_full(&e) => return Ok(Done::Full(TRANSFER_DISK_FULL)),
                Err(why) if is_refusal(&why) => return Ok(Done::Kept(why.to_string())),
                // Not taken, for now: as if it hadn't been tried.
                Err(why @ NetError::Later(_)) => {
                    self.write(&e.key, |s| *s == state, was)?;
                    return Ok(Done::Wait(why));
                }
                // Whether it went can't be told: it stays as being sent.
                Err(why) => return Ok(Done::Wait(why)),
            }
        }
    }
}

/// Every entry of the lot `f` takes stays where it is, for `why`; their keys and why.
fn keep_all(l: &mut TransferLot, why: &str, f: impl Fn(&TransferState) -> bool) -> Vec<(MessageKey, String)> {
    let mut kept = Vec::new();
    for e in l.entries.iter_mut().filter(|e| f(&e.state)) {
        e.keep(why);
        kept.push((e.key.clone(), why.to_string()));
    }
    kept
}

/// The answer for a lot whose target isn't there as the user chose it: what isn't in it stays.
pub(super) fn target_gone(store: &Store, account: &str, from: &str, lot: u64) -> Event {
    let open = |s: &TransferState| !matches!(s, TransferState::Filed { .. } | TransferState::Kept { .. });
    let kept = store.update_transfer_lot(from, lot, |l| keep_all(l, TRANSFER_TARGET_CHANGED, open)).ok().flatten().unwrap_or_default();
    let halt = Some(Halt::Refuse { why: TRANSFER_TARGET_CHANGED.into() });
    Event::Filed { account: account.to_string(), from: from.to_string(), lot, filed: Vec::new(), numbers: Vec::new(), kept, more: false, halt }
}

/// File the next messages of the lot `lot` of `from` in the account `to`: those whose answer was
/// lost first. The event, and the error that stopped it, for the connection to be seen to.
pub(super) fn file_step(store: &Store, to: &AccountConfig, from: &str, lot: u64, target: &mut dyn Target) -> (Event, Option<NetError>) {
    let (mut filed, mut kept) = (Vec::new(), Vec::new());
    let said =
        |filed, kept, more, halt| Event::Filed { account: to.id.clone(), from: from.to_string(), lot, filed, numbers: Vec::new(), kept, more, halt };
    let wait = |why: String| Some(Halt::Wait { why });
    let refuse = |why: &str| Some(Halt::Refuse { why: why.to_string() });
    let l = match store.transfer_lot(from, lot) {
        Ok(Some(l)) => l,
        Ok(None) => return (said(filed, kept, false, refuse(TRANSFER_LOST)), None),
        Err(e) => return (said(filed, kept, true, wait(e.to_string())), None),
    };
    // The account's server isn't the one the user chose any more: nothing goes to the new one.
    if l.to_account != to.id || l.target_server != target_server(to) {
        return (target_gone(store, &to.id, from, lot), None);
    }
    let sending = l.entries.iter().enumerate().filter(|(_, e)| matches!(e.state, TransferState::Sending { .. })).map(|(i, _)| i);
    let work: Vec<usize> = sending.chain(l.step(StepOf::Staged)).take(TRANSFER_STEP_MESSAGES).collect();
    let step = Deposit { store, from, lot, folder: &l.to_folder };
    // Whose copy is whose, those of this lot not put in order yet first (read back after a stop).
    let mut ours: Vec<(Option<String>, String)> = Vec::new();
    for e in &l.entries {
        if let TransferState::Filed { id } = &e.state {
            ours.push((e.message_id.clone(), id.clone()));
        }
    }
    let limits = super::limits::kept(store, &to.id);
    let (mut halt, mut stopped, began) = (None, None, Instant::now());
    for this in work.iter().filter_map(|i| l.entries.get(*i)) {
        let e = this;
        let open = |s: &TransferState| matches!(s, TransferState::Staged | TransferState::Sending { .. });
        let mut taken = target.given(step.folder, e);
        taken.extend(ours.iter().filter(|(mid, _)| *mid == e.message_id).map(|(_, id)| id.clone()));
        // Not one handed over already: it may be there.
        let too_large = (e.state == TransferState::Staged).then(|| limits.refuse(to, step.folder, e.size.unwrap_or(0))).flatten();
        let r = match too_large {
            Some(why) => Ok(Done::Kept(why)),
            None => step.looked(e).and_then(|enough| if enough { Ok(Done::Kept(TRANSFER_MAYBE_TWICE.into())) } else { step.one(target, e, &taken) }),
        };
        let r = r.and_then(|done| {
            // Given up with no answer: nothing will look for what was begun of it.
            let done = match done {
                Done::Kept(why) if [TRANSFER_UNCONFIRMED, TRANSFER_MAYBE_TWICE].contains(&why.as_str()) => {
                    let raw = e.sha256.as_deref().and_then(|sha| store.staged_source(from, lot, sha).ok().flatten());
                    Done::Kept(if target.tidied(step.folder, raw.as_deref()) { why } else { TRANSFER_GRAPH_LEFT.into() })
                }
                done => done,
            };
            match &done {
                Done::Filed(id) => {
                    target.give(step.folder, e, id);
                    ours.push((e.message_id.clone(), id.clone()));
                    if step.write(&e.key, open, TransferState::Filed { id: id.clone() })? {
                        filed.push((e.key.clone(), id.clone()));
                    }
                }
                Done::Kept(why) => {
                    let mut gone = e.clone();
                    gone.keep(why);
                    if step.write(&e.key, open, gone.state)? {
                        kept.push((e.key.clone(), why.clone()));
                    }
                }
                Done::Unread => {
                    step.write(&e.key, open, TransferState::Waiting)?;
                }
                Done::Full(why) => {
                    // Those still to be read too; not one whose answer was lost, looked for later.
                    let rest = store.update_transfer_lot(from, lot, |l| {
                        let mut rest = keep_all(l, why, |s| matches!(s, TransferState::Waiting | TransferState::Staged));
                        if let Some(this) = l.entry_mut(&e.key).filter(|e| open(&e.state)) {
                            this.keep(why);
                            rest.push((e.key.clone(), why.to_string()));
                        }
                        rest
                    })?;
                    kept.extend(rest.unwrap_or_default());
                }
                Done::Passed | Done::Wait(_) | Done::Partly | Done::Held(_) => {}
            }
            Ok(done)
        });
        match r {
            Ok(Done::Full(why)) => halt = refuse(why),
            Ok(Done::Wait(e)) | Err(e) => {
                halt = wait(e.to_string());
                if matches!(stopped.insert(e), NetError::Later(_)) {
                    step.not_looked(&this.key);
                }
            }
            // The look before it went on wasn't one for an answer.
            Ok(Done::Partly) => step.not_looked(&this.key),
            Ok(Done::Held(e)) => {
                step.not_looked(&this.key);
                halt = wait(e.to_string());
                stopped = Some(e);
            }
            Ok(_) if began.elapsed() < STEP_WITHIN => continue,
            Ok(_) => {}
        }
        break;
    }
    let more = store
        .transfer_lot(from, lot)
        .is_ok_and(|l| l.is_some_and(|l| l.entries.iter().any(|e| matches!(e.state, TransferState::Staged | TransferState::Sending { .. }))));
    log::info!("{}: transfer {lot} of {from}: {} filed, {} staying", to.id, filed.len(), kept.len());
    (said(filed, kept, more, halt), stopped)
}

#[cfg(test)]
mod tests;
