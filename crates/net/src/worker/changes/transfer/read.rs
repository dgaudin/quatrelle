// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The first half of a transfer: the source's messages read, from the cache or their server, and
//! set aside on this computer under their content's name. What can't go stays where it is, and
//! says why; what can't be read now waits, and doesn't hold back what can. What is read is the
//! message the list showed, by its Message-ID, wherever it comes from.

use quatrelle_model::job::transfer::{
    Event, Halt, SizeLimits, TRANSFER_DISK_FULL, TRANSFER_LOST, TRANSFER_NOT_LISTED, TRANSFER_NOT_MAIL, TRANSFER_SOURCE_CHANGED, TRANSFER_STEP_BYTES,
    TRANSFER_STEP_MESSAGES, TransferEntry, plain_message_id,
};

use super::archive::room_for;
use super::*;

/// Why a message wasn't read.
pub(super) enum Unread {
    /// It can't go: it stays where it is.
    Keep(String),
    /// Not now.
    Later(String),
}

/// What a message's source says of itself: none when it isn't a message; else its Message-ID,
/// when it can be looked for as it is.
type Known = Option<Option<String>>;

/// [`Known`] of a source from a stranger: only its header is looked at.
fn known(raw: &[u8]) -> Known {
    // A message has a header: a field on its first line.
    let line = raw.split(|b| *b == b'\n').next().unwrap_or_default();
    let name = line.split(|b| *b == b':').next().filter(|n| n.len() < line.len()).unwrap_or_default().trim_ascii_end();
    if name.is_empty() || !name.iter().all(u8::is_ascii_graphic) {
        return None;
    }
    // As it is written: one cleaned or cut short on the way would find nothing on a server, and
    // its message would be filed again.
    let id = quatrelle_mime::written_message_id(raw);
    let head = raw.get(..quatrelle_mime::header_end(raw).map_or(raw.len(), |blank| blank.start)).unwrap_or(raw);
    let written = format!("<{id}>");
    let whole = |id: &&str| *id == id.trim() && head.windows(written.len()).any(|w| w == written.as_bytes());
    Some(plain_message_id(&id).filter(whole).map(str::to_string))
}

/// Whether a source is the message listed, by its Message-ID: `None` when one of them has none.
fn is_listed(e: &TransferEntry, raw: &[u8]) -> Option<bool> {
    let listed = e.listed_id.as_deref()?;
    let written = connect::fenced(|| quatrelle_mime::written_message_id(raw))?;
    plain_message_id(&written).map(|id| id == listed)
}

/// Whether an account's messages go by numbers given here (Exchange, Graph, JMAP): an earlier
/// version could give one again, and keep a source under it that is another message's.
fn numbered(a: &AccountConfig) -> bool {
    a.jmap.is_some() || a.ews.is_some() || a.graph.is_some()
}

/// Whether a write failed for want of room.
fn disk_full(e: &quatrelle_store::StoreError) -> bool {
    matches!(e, quatrelle_store::StoreError::Io { source, .. } if source.kind() == std::io::ErrorKind::StorageFull)
}

/// The surroundings of a step, for the tests to stand in for: the room on the disk, and what
/// reads a header.
pub(super) struct Around<'a> {
    pub room: &'a dyn Fn(u64) -> bool,
    pub known: &'a dyn Fn(&[u8]) -> Known,
}

/// Read the next messages of a lot with `read` and set them aside: [`TRANSFER_STEP_MESSAGES`] or
/// [`TRANSFER_STEP_BYTES`]. Each entry is written before the step says so.
pub(super) fn read_step(
    store: &Store,
    account: &str,
    lot: u64,
    around: &Around,
    read: &mut dyn FnMut(&TransferEntry) -> std::result::Result<Vec<u8>, Unread>,
) -> Event {
    let (mut staged, mut kept) = (Vec::new(), Vec::new());
    let mut later: Option<String> = None;
    let mut full = false;
    // What the target takes, as it said: nothing is read that it wouldn't.
    let mut target = (AccountConfig::default(), String::new(), SizeLimits::default());
    let waiting: Vec<TransferEntry> = match store.transfer_lot(account, lot) {
        Ok(Some(l)) => {
            let to = store.load_accounts().unwrap_or_default().into_iter().find(|a| a.id == l.to_account);
            if let Some(to) = to {
                let said = super::limits::kept(store, &to.id);
                target = (to, l.to_folder, said);
            }
            l.entries.into_iter().filter(|e| e.state == TransferState::Waiting).collect()
        }
        Ok(None) => {
            let halt = Some(Halt::Refuse { why: TRANSFER_LOST.into() });
            return Event::Staged { account: account.into(), lot, staged, kept, more: false, halt };
        }
        Err(e) => {
            let halt = Some(Halt::Wait { why: e.to_string() });
            return Event::Staged { account: account.into(), lot, staged, kept, more: true, halt };
        }
    };
    let keep = |key: &MessageKey, why: &str, kept: &mut Vec<(MessageKey, String)>| -> std::result::Result<(), quatrelle_store::StoreError> {
        let was = store
            .update_transfer_lot(account, lot, |l| l.entry_mut(key).filter(|e| e.state == TransferState::Waiting).map(|e| e.keep(why)).is_some())?;
        if was == Some(true) {
            kept.push((key.clone(), why.to_string()));
        }
        Ok(())
    };
    let too_large = |size: u64| target.2.refuse(&target.0, &target.1, size);
    let (mut looked, mut bytes) = (0usize, 0u64);
    for e in &waiting {
        let (key, expected) = (&e.key, e.size.unwrap_or(0));
        if looked >= TRANSFER_STEP_MESSAGES || (looked > 0 && bytes.saturating_add(expected) > TRANSFER_STEP_BYTES) {
            break;
        }
        let done = (|| -> std::result::Result<(), quatrelle_store::StoreError> {
            if let Some(why) = too_large(expected) {
                return keep(key, &why, &mut kept);
            }
            let raw = match read(e) {
                Ok(raw) => raw,
                Err(Unread::Keep(why)) => {
                    looked += 1;
                    return keep(key, &why, &mut kept);
                }
                Err(Unread::Later(why)) => {
                    later.get_or_insert(why);
                    return Ok(());
                }
            };
            looked += 1;
            let n = u64::try_from(raw.len()).unwrap_or(u64::MAX);
            bytes = bytes.saturating_add(n);
            if let Some(why) = too_large(n) {
                return keep(key, &why, &mut kept);
            }
            // One hostile header costs its message, not the lot.
            let Some(message_id) = connect::fenced(|| (around.known)(&raw)).flatten() else {
                return keep(key, TRANSFER_NOT_MAIL, &mut kept);
            };
            // Here, and in the target's cache after it.
            if !(around.room)(n.saturating_mul(2)) {
                full = true;
                return Ok(());
            }
            if store.stage_transfer(account, lot, key, &raw, message_id)? {
                staged.push(key.clone());
            }
            Ok(())
        })();
        match done {
            Err(e) if disk_full(&e) => full = true,
            Err(e) => {
                later = Some(e.to_string());
                break;
            }
            Ok(()) => {}
        }
        if full {
            break;
        }
    }
    let mut halt = later.map(|why| Halt::Wait { why });
    if full {
        let rest = store.update_transfer_lot(account, lot, |l| {
            let rest = l.entries.iter_mut().filter(|e| e.state == TransferState::Waiting);
            rest.map(|e| {
                e.keep(TRANSFER_DISK_FULL);
                e.key.clone()
            })
            .collect::<Vec<_>>()
        });
        match rest {
            Ok(rest) => kept.extend(rest.unwrap_or_default().into_iter().map(|k| (k, TRANSFER_DISK_FULL.to_string()))),
            Err(e) => log::warn!("{account}: the transfer {lot} can't be written: {e}"),
        }
        halt = Some(Halt::Refuse { why: TRANSFER_DISK_FULL.into() });
    }
    // Asked of the carnet, not reckoned: entries may have been cancelled meanwhile.
    let more =
        !full && store.transfer_lot(account, lot).is_ok_and(|l| l.is_some_and(|l| l.entries.iter().any(|e| e.state == TransferState::Waiting)));
    log::info!("{account}: transfer {lot}: {} set aside, {} staying", staged.len(), kept.len());
    Event::Staged { account: account.into(), lot, staged, kept, more, halt }
}

/// The answer for a lot whose messages were listed from another server than the one `source` is
/// on: what isn't read yet stays, and nothing of it is read, from here nor there.
fn source_changed(store: &Store, source: Option<&AccountConfig>, account: &str, lot: u64) -> Option<Event> {
    let l = store.transfer_lot(account, lot).ok().flatten()?;
    if source.is_none_or(|a| l.is_source(a)) {
        return None;
    }
    let kept = store.update_transfer_lot(account, lot, |l| {
        let waiting = l.entries.iter_mut().filter(|e| e.state == TransferState::Waiting);
        waiting
            .map(|e| {
                e.keep(TRANSFER_SOURCE_CHANGED);
                (e.key.clone(), TRANSFER_SOURCE_CHANGED.to_string())
            })
            .collect::<Vec<_>>()
    });
    let kept = kept.ok().flatten().unwrap_or_default();
    let halt = Some(Halt::Refuse { why: TRANSFER_SOURCE_CHANGED.into() });
    Some(Event::Staged { account: account.into(), lot, staged: Vec::new(), kept, more: false, halt })
}

/// A step for an account whose thread isn't running: what the cache keeps whole goes on, the
/// rest waits for the connection. An account without a server has nowhere else to look.
pub(super) fn from_the_cache(store: &Store, account: &str, lot: u64) -> Event {
    let known_accounts = store.load_accounts().unwrap_or_default();
    let of = known_accounts.iter().find(|a| a.id == account);
    if let Some(event) = source_changed(store, of, account, lot) {
        return event;
    }
    let (local, numbered) = (of.is_some_and(AccountConfig::is_local), of.is_none_or(numbered));
    // Its numbering, read for a message nothing else vouches for: not at all if it can't be.
    let numbering = std::cell::OnceCell::new();
    let new_number = |key: &MessageKey| {
        let state = numbering.get_or_init(|| jmap::State::load(store, account).ok());
        state.as_ref().is_some_and(|s| s.to_check(std::slice::from_ref(key)).is_empty())
    };
    read_step(store, account, lot, &Around { room: &|n| room_for(store, n), known: &known }, &mut |e| match store.load_body(&e.key) {
        Ok(Some(raw)) if !numbered || is_listed(e, &raw).unwrap_or_else(|| new_number(&e.key)) => Ok(raw),
        Ok(None) if local => Err(Unread::Keep("this message isn't on this computer".into())),
        Ok(_) => Err(Unread::Later(OFFLINE.into())),
        Err(e) => Err(Unread::Later(e.to_string())),
    })
}

impl Worker {
    pub(super) fn read_transfer(&mut self, lot: u64) -> Event {
        let (store, account, numbered) = (self.store.clone(), self.id(), numbered(&self.acc));
        if let Some(event) = source_changed(&store, Some(&self.acc), &account, lot) {
            return event;
        }
        // Once the server can't be reached, only the cache is asked: one try a step.
        let mut down: Option<String> = self.auth_failed.then(|| OFFLINE.to_string());
        let around = Around { room: &|n| room_for(&store, n), known: &known };
        read_step(&store, &account, lot, &around, &mut |e| {
            let key = &e.key;
            let cached = store.load_body(key).ok().flatten();
            // A number of this version's own is one message's; one from before is asked about,
            // though its source is here ([`Worker::check_old_numbers`]).
            let old = numbered && (self.numbering_unread.is_some() || !self.jstate.to_check(std::slice::from_ref(key)).is_empty());
            let listed = cached.as_deref().filter(|_| numbered).and_then(|raw| is_listed(e, raw));
            let ours = !numbered || listed.unwrap_or(!old);
            let cached = match cached {
                Some(raw) if ours && (!old || down.is_some()) => return Ok(raw),
                cached => cached,
            };
            if let Some(why) = &down {
                return Err(Unread::Later(why.clone()));
            }
            if self.conn.is_none()
                && let Err(e) = self.connect()
            {
                let why = e.to_string();
                self.connect_failed(e);
                down = Some(why.clone());
                // The one listed all the same: its original is checked before it's deleted.
                return cached.filter(|_| ours).ok_or(Unread::Later(why));
            }
            let brought = match cached {
                Some(raw) if ours => self.check_old_numbers(std::slice::from_ref(key)).map(|()| (raw, None)),
                other => {
                    if other.is_some() {
                        // Another message's, or nothing says whose.
                        store.remove_body(key);
                    }
                    self.source(key)
                }
            };
            match brought {
                Ok((raw, _)) if numbered && is_listed(e, &raw) == Some(false) => Err(Unread::Keep(TRANSFER_NOT_LISTED.into())),
                Ok((raw, filled)) => {
                    if let Some(summary) = filled {
                        self.sink.emit(super::Event::Filled { summary: Box::new(summary) });
                    }
                    Ok(raw)
                }
                // The server's word on this message, or an answer that can't be read (one larger
                // than it said among them): it stays, and doesn't break each connection after.
                Err(e @ (NetError::No(_) | NetError::Bad(_) | NetError::Gone(_) | NetError::Refused(_))) => Err(Unread::Keep(e.to_string())),
                Err(e @ NetError::Protocol(_)) => {
                    self.conn = None;
                    Err(Unread::Keep(e.to_string()))
                }
                Err(e) => {
                    let why = e.to_string();
                    self.stopped_by(e);
                    down = Some(why.clone());
                    Err(Unread::Later(why))
                }
            }
        })
    }
}

#[cfg(test)]
mod tests;
