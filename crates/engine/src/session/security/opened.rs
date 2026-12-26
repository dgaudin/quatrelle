// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What was decrypted of messages, held in memory only, in the order it came; a message as it
//! reads with it; and whether a message is kept encrypted.

use std::collections::VecDeque;

use super::*;

/// Whether `raw` is encrypted whole (S/MIME, or OpenPGP in a part of its own), as Quatrelle
/// keeps a draft and sends a message: not text that has an encrypted block in it, which is what
/// its writer put there (a draft with one pasted in never opened again otherwise).
pub(crate) fn is_sealed(raw: &[u8]) -> bool {
    matches!(mime::smime::protection(raw), mime::smime::Protection::Encrypted(_))
        || matches!(mime::pgp::protection(raw), mime::pgp::Protection::Encrypted(_))
}

/// Whether `raw` is encrypted as it stands (S/MIME, or OpenPGP in its own part or in its text).
pub(crate) fn is_encrypted(raw: &[u8]) -> bool {
    if matches!(mime::smime::protection(raw), mime::smime::Protection::Encrypted(_)) {
        return true;
    }
    match mime::pgp::protection(raw) {
        mime::pgp::Protection::Encrypted(_) => true,
        mime::pgp::Protection::Inline { body, .. } => {
            matches!(quatrelle_pgp::inline(&body), Some(quatrelle_pgp::Inline::Message(block)) if quatrelle_pgp::is_encrypted(block))
        }
        _ => false,
    }
}

/// A message's source, wherever it is, and what was decrypted of it: read away from the session (a
/// printing reads hundreds). No `Debug`, as [`Opened`].
#[derive(Clone)]
pub(crate) struct Readable {
    key: MessageKey,
    store: Option<Store>,
    held: Option<Arc<[u8]>>,
    opened: Option<Vec<u8>>,
    /// The message shows the sender named inside its protection.
    theirs: bool,
}

impl Readable {
    /// The message as it reads ([`Session::readable_raw`]).
    pub(crate) fn raw(&self) -> Option<Vec<u8>> {
        let kept = self.store.as_ref().and_then(|s| s.read_body(&self.key)).or_else(|| self.held.as_ref().map(|h| h.to_vec()))?;
        Some(taken_off(kept, self.opened.as_deref(), self.theirs).0)
    }
}

/// `raw` with its protection taken off, `opened` what was decrypted of it ([`Session::as_written`]).
fn taken_off(raw: Vec<u8>, opened: Option<&[u8]>, theirs: bool) -> (Vec<u8>, bool, bool) {
    let mut cur = raw;
    let (mut signed, mut encrypted) = (false, false);
    for _ in 0..4 {
        cur = match mime::smime::protection(&cur) {
            mime::smime::Protection::None => {
                let pgp = !matches!(mime::pgp::protection(&cur), mime::pgp::Protection::None);
                let sealed = is_encrypted(&cur);
                match pgp::readable_pgp(&cur, opened, theirs) {
                    Some(next) => {
                        encrypted |= sealed;
                        signed |= pgp && !sealed;
                        next
                    }
                    None => break,
                }
            }
            mime::smime::Protection::Signed { content, .. } => {
                signed = true;
                put_back(&cur, &content, theirs).0
            }
            mime::smime::Protection::Opaque(cms) => match smime::carried(&cms) {
                Ok(c) => {
                    signed = true;
                    put_back(&cur, &c, theirs).0
                }
                Err(_) => break,
            },
            mime::smime::Protection::Encrypted(_) => match opened {
                Some(entity) => {
                    encrypted = true;
                    mime::smime::with_entity(&cur, entity)
                }
                None => break,
            },
        };
    }
    (cur, signed, encrypted)
}

/// The most decrypted messages held in memory at once.
pub(super) const OPENED_MAX: usize = 64;

/// Decrypted messages: for each, the MIME entity inside and whether it was authenticated, and
/// the order they were decrypted in (oldest first), for the oldest to be let go first. No
/// `Debug`: what was decrypted is never written out.
#[derive(Default)]
pub(crate) struct Opened {
    held: HashMap<MessageKey, (Vec<u8>, bool)>,
    order: VecDeque<MessageKey>,
}

impl Opened {
    /// What was decrypted of `key`, and whether it was authenticated.
    pub(crate) fn get(&self, key: &MessageKey) -> Option<&(Vec<u8>, bool)> {
        self.held.get(key)
    }

    /// Hold what was decrypted of `key`, as the newest. Past [`OPENED_MAX`] the oldest one that
    /// isn't `shown` goes first (none goes while every one is), and is given back.
    pub(super) fn keep(&mut self, key: &MessageKey, entity: Vec<u8>, authenticated: bool, shown: impl Fn(&MessageKey) -> bool) -> Option<MessageKey> {
        let mut gone = None;
        if self.held.contains_key(key) {
            self.order.retain(|k| k != key);
        } else if self.held.len() >= OPENED_MAX
            && let Some(at) = self.order.iter().position(|k| !shown(k))
            && let Some(k) = self.order.remove(at)
        {
            self.held.remove(&k);
            gone = Some(k);
        }
        self.held.insert(key.clone(), (entity, authenticated));
        self.order.push_back(key.clone());
        gone
    }

    /// What was decrypted of `from` kept for `to`, its copy with a subject changed here (issue
    /// #392): the same message, not decrypted again (a card or keychain asked again).
    pub(crate) fn follow(&mut self, from: &MessageKey, to: &MessageKey) {
        if let Some(v) = self.held.remove(from) {
            self.held.insert(to.clone(), v);
            self.order.iter_mut().filter(|k| *k == from).for_each(|k| *k = to.clone());
        }
    }

    /// Those `keep` says no to let go of.
    fn retain(&mut self, keep: impl Fn(&MessageKey) -> bool) {
        self.held.retain(|k, _| keep(k));
        self.order.retain(|k| keep(k));
    }
}

impl Session {
    /// Keep what was decrypted of `key` (the MIME entity inside, and whether it was
    /// authenticated) in memory. Past [`OPENED_MAX`] the oldest goes, with what its OpenPGP
    /// signature said: never one shown, which would ask for its key (a keychain or card prompt)
    /// again.
    pub(super) fn keep_opened(&mut self, key: &MessageKey, entity: Vec<u8>, authenticated: bool) {
        let (reading, windows) = (&self.reading, &self.windows);
        let shown = |k: &MessageKey| reading.as_ref().is_some_and(|r| r.key == *k) || windows.iter().any(|w| w.key == *k);
        if let Some(gone) = self.opened.keep(key, entity, authenticated, shown) {
            self.pgp.forget_message(&gone);
        }
    }

    /// A message as it reads: what [`Session::unwrap`] shows, without checking anything again.
    pub fn readable_raw(&self, key: &MessageKey) -> Option<Vec<u8>> {
        Some(self.as_written(key, self.kept_or_held(key)?).0)
    }

    /// What reading `key` takes, to be taken to another thread: [`Session::readable_raw`] there.
    pub(crate) fn readable(&self, key: &MessageKey) -> Readable {
        Readable {
            key: key.clone(),
            store: self.store.clone(),
            held: self.held_source(key).map(HeldSource::shared),
            opened: self.opened.get(key).map(|(entity, _)| entity.clone()),
            theirs: self.shows_sender_inside(key),
        }
    }

    /// `raw` (message `key`) with its protection taken off as far as it can be (an encryption
    /// not decrypted yet stays), and whether a signature and an encryption were.
    pub(crate) fn as_written(&self, key: &MessageKey, raw: Vec<u8>) -> (Vec<u8>, bool, bool) {
        taken_off(raw, self.opened.get(key).map(|(entity, _)| entity.as_slice()), self.shows_sender_inside(key))
    }

    /// Whether what was decrypted for `key` is to be taken: the answer to its last asking
    /// (`ask`, that asking's number). Each is decrypted on a thread of its own, so answers come
    /// in any order: one to an asking from before its folder's keys moved on (the Outbox's rows)
    /// is another message's, and goes.
    pub(super) fn decrypt_awaited(&mut self, key: &MessageKey, ask: u64) -> bool {
        match self.opening.get(key) {
            Some(&awaited) if awaited == ask => {
                self.opening.remove(key);
                true
            }
            Some(_) => false,
            None => key.folder != OUTBOX,
        }
    }

    /// The number of a new asking to decrypt `key`, if none is awaited for it.
    pub(super) fn ask_opening(&mut self, key: &MessageKey) -> Option<u64> {
        if self.opening.contains_key(key) {
            return None;
        }
        let ask = self.fresh_id();
        self.opening.insert(key.clone(), ask);
        Some(ask)
    }

    /// What was decrypted, and what's being, of the messages in `folder` is forgotten: its keys
    /// name other messages now (the Outbox's count its rows). An answer still to come for one
    /// asked before is that message's, not the one its key names now: it goes when it comes.
    pub(crate) fn forget_opened_in(&mut self, folder: &str) {
        self.opened.retain(|k| k.folder != folder);
        self.opening.retain(|k, _| k.folder != folder);
        self.decrypt_errors.retain(|k, _| k.folder != folder);
        self.pgp.forget_folder(folder);
    }
}
