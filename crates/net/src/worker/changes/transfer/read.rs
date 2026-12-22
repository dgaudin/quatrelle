// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The first half of a transfer: the source's messages read, from the cache or their server, and
//! set aside on this computer under their content's name. What can't go stays where it is, and
//! says why; what can't be read now waits, and doesn't hold back what can.

use quatrelle_model::job::transfer::{
    Event, Halt, TRANSFER_DISK_FULL, TRANSFER_LOST, TRANSFER_MAX_BYTES, TRANSFER_NOT_MAIL, TRANSFER_STEP_BYTES, TRANSFER_STEP_MESSAGES,
    TRANSFER_TOO_BIG, plain_message_id,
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
    read: &mut dyn FnMut(&MessageKey) -> std::result::Result<Vec<u8>, Unread>,
) -> Event {
    let (mut staged, mut kept) = (Vec::new(), Vec::new());
    let mut later: Option<String> = None;
    let mut full = false;
    let waiting: Vec<(MessageKey, Option<u64>)> = match store.transfer_lot(account, lot) {
        Ok(Some(l)) => l.entries.into_iter().filter(|e| e.state == TransferState::Waiting).map(|e| (e.key, e.size)).collect(),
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
    let (mut looked, mut bytes) = (0usize, 0u64);
    for (key, size) in &waiting {
        let expected = size.unwrap_or(0);
        if looked >= TRANSFER_STEP_MESSAGES || (looked > 0 && bytes.saturating_add(expected) > TRANSFER_STEP_BYTES) {
            break;
        }
        let done = (|| -> std::result::Result<(), quatrelle_store::StoreError> {
            if expected > TRANSFER_MAX_BYTES {
                return keep(key, TRANSFER_TOO_BIG, &mut kept);
            }
            let raw = match read(key) {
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
            if n > TRANSFER_MAX_BYTES {
                return keep(key, TRANSFER_TOO_BIG, &mut kept);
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

/// A step for an account whose thread isn't running: what the cache keeps whole goes on, the
/// rest waits for the connection. An account without a server has nowhere else to look.
pub(super) fn from_the_cache(store: &Store, account: &str, lot: u64) -> Event {
    let local = store.load_accounts().is_ok_and(|all| all.iter().any(|a| a.id == account && a.is_local()));
    read_step(store, account, lot, &Around { room: &|n| room_for(store, n), known: &known }, &mut |key| match store.load_body(key) {
        Ok(Some(raw)) => Ok(raw),
        Ok(None) if local => Err(Unread::Keep("this message isn't on this computer".into())),
        Ok(None) => Err(Unread::Later(OFFLINE.into())),
        Err(e) => Err(Unread::Later(e.to_string())),
    })
}

impl Worker {
    pub(super) fn read_transfer(&mut self, lot: u64) -> Event {
        let (store, account) = (self.store.clone(), self.id());
        // Once the server can't be reached, only the cache is asked: one try a step.
        let mut down: Option<String> = self.auth_failed.then(|| OFFLINE.to_string());
        let around = Around { room: &|n| room_for(&store, n), known: &known };
        read_step(&store, &account, lot, &around, &mut |key| {
            if let Ok(Some(raw)) = store.load_body(key) {
                return Ok(raw);
            }
            if let Some(why) = &down {
                return Err(Unread::Later(why.clone()));
            }
            if self.conn.is_none()
                && let Err(e) = self.connect()
            {
                let why = e.to_string();
                self.failed(e);
                down = Some(why.clone());
                return Err(Unread::Later(why));
            }
            match self.source(key) {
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
                    if e.is_fatal() || e.is_refused_sign_in() {
                        self.failed(e);
                    }
                    down = Some(why.clone());
                    Err(Unread::Later(why))
                }
            }
        })
    }
}

#[cfg(test)]
mod tests;
