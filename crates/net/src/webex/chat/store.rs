// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The local copy of the spaces and messages of whoever is signed in, as Talk's is kept: a data file
//! through the store, under a pseudo-account of its own per person (`webex-<16 hex digits>`,
//! [`account_name`]). Its keys:
//!
//! * `identity.json`: whose copy it is ([`Identity`]). A file of someone else, or one that can't be
//!   read, is set aside (`webex-<..>-<short hash>.quatrelle.old`), none of its records read;
//! * `list.json`: how far the list was read ([`spaces::ListRecord`]);
//! * `names.json`: the people met, at most `MAX_NAMES`;
//! * `spaces/<hash>.json`: a space, how far its copy has come, how far it is read, its settings
//!   ([`spaces::SpaceRecord`]); at most `MAX_SPACES`;
//! * `members/<hash>.json`: its members, at most `MAX_SPACE_MEMBERS`;
//! * `messages/<hash>/<n>.json`: its messages ([`pages`]), at most `MAX_KEPT`;
//! * `outbox/<n>.json`: what is going out ([`outbox`]), at most `OUTBOX_MAX`.
//!
//! The file is as hostile as a server: every record carries what it is for (one under another's key is
//! passed over), is read within a size cap, and a record that can't be read is left out, never fatal.

use std::path::PathBuf;

use quatrelle_model::pim::webex::WebexMe;
use quatrelle_store::{DATA_FILE_EXTENSION, Result, Store, StoreError};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub(super) mod outbox;
pub(super) mod pages;
pub(super) mod spaces;

/// The most bytes of a record read back: more is a damaged or hostile file.
const MAX_RECORD: usize = 16 << 20;
/// The longest `identity.json` read.
const MAX_IDENTITY: usize = 64 << 10;
const IDENTITY: &str = "identity.json";
/// Where the spaces' records are: a file without an identity that has some is someone's.
pub(super) const SPACES: &str = "spaces";

/// Whose copy it is: their id alone, which says no name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Identity {
    id: String,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The first 16 hex digits of the SHA-256 of `text`: how a person, or a space, names a file, a record or
/// a line of the log.
pub(super) fn hashed(text: &str) -> String {
    hex(Sha256::digest(text.as_bytes()).get(..8).unwrap_or_default())
}

/// The pseudo-account `me`'s copy is kept under.
pub(crate) fn account_name(me: &WebexMe) -> String {
    format!("webex-{}", hashed(&me.id))
}

/// What [`Copy::open`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Opened {
    /// No copy yet: an empty one is begun.
    New,
    /// The copy made for this person.
    Same,
    /// Someone else's copy, or one that couldn't be read, was set aside there, unread; an empty one is
    /// begun.
    SetAside(PathBuf),
}

/// The copy of one person's spaces.
pub(crate) struct Copy {
    store: Store,
    account: String,
    /// How many records were read, for the tests.
    #[cfg(test)]
    reads: std::cell::Cell<usize>,
}

pub(super) fn json<T: Serialize + ?Sized>(what: &str, v: &T) -> Result<Vec<u8>> {
    serde_json::to_vec(v).map_err(|source| StoreError::Json { path: what.into(), source })
}

impl Copy {
    /// The copy in `store` for `me`.
    pub(crate) fn open(store: Store, me: &WebexMe) -> Result<(Copy, Opened)> {
        let account = account_name(me);
        if !me.usable() {
            let source = std::io::Error::new(std::io::ErrorKind::InvalidInput, "no one to keep the copy for");
            return Err(StoreError::Io { path: account, source });
        }
        let copy = Copy {
            store,
            account,
            #[cfg(test)]
            reads: Default::default(),
        };
        // One past its cap is refused as it is read: damaged, whose it is can't be told.
        let kept = match copy.store.account_file_within(&copy.account, IDENTITY, MAX_IDENTITY) {
            Err(e) if e.too_large() => Some(Vec::new()),
            kept => kept?,
        };
        let whose = match &kept {
            Some(bytes) => match serde_json::from_slice::<Identity>(bytes) {
                Ok(who) if who.id == me.id => return Ok((copy, Opened::Same)),
                Ok(who) => Some(hashed(&who.id)),
                Err(_) => Some(hex(&Sha256::digest(bytes))),
            },
            // Nothing says whose it is: kept aside only when it holds spaces.
            None if !copy.store.account_files(&copy.account, SPACES)?.is_empty() => Some(hashed("")),
            None => None,
        };
        let mut opened = Opened::New;
        if let Some(whose) = whose {
            let name = format!("{}-{}.{DATA_FILE_EXTENSION}.old", copy.account, whose.get(..8).unwrap_or(&whose));
            if let Some(to) = copy.store.set_aside_data_file(&copy.account, &name)? {
                opened = Opened::SetAside(to);
            }
        }
        if opened == Opened::New {
            copy.store.delete_account(&copy.account)?;
        }
        copy.write(&[(IDENTITY.to_string(), json(IDENTITY, &Identity { id: me.id.clone() })?)])?;
        Ok((copy, opened))
    }

    /// The copy in `store` kept for `me` deleted, open or not: its data file and the copy of it set aside
    /// as damaged. What was set aside for the user (`.old`) stays.
    pub(crate) fn delete_in(store: &Store, me: &WebexMe) -> Result<()> {
        let account = account_name(me);
        let beside = store.data_file(&account).map(|f| f.with_extension(format!("{DATA_FILE_EXTENSION}.damaged")));
        store.delete_account(&account)?;
        match beside.map(std::fs::remove_file) {
            Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => Err(StoreError::Io { path: account, source: e }),
            _ => Ok(()),
        }
    }

    /// Records written, all of them or none.
    pub(super) fn write(&self, files: &[(String, Vec<u8>)]) -> Result<()> {
        if files.is_empty() { Ok(()) } else { self.store.write_account_files(&self.account, files) }
    }

    /// A record's bytes, when there are some and not too many; a record that can't be read is passed
    /// over.
    pub(super) fn read(&self, key: &str) -> Option<Vec<u8>> {
        self.read_within(key, MAX_RECORD)
    }

    /// [`Copy::read`], of `max` bytes at most.
    pub(super) fn read_within(&self, key: &str, max: usize) -> Option<Vec<u8>> {
        #[cfg(test)]
        self.reads.set(self.reads.get() + 1);
        match self.store.account_file_within(&self.account, key, max) {
            Ok(bytes) => bytes,
            Err(e) => {
                log::warn!("webex copy: a record couldn't be read: {}", if e.too_large() { "too large".to_string() } else { short(&e) });
                None
            }
        }
    }

    #[cfg(test)]
    pub(super) fn reads(&self) -> usize {
        self.reads.get()
    }

    /// A record deleted, or all those under it.
    pub(super) fn remove(&self, key: &str) -> Result<()> {
        self.store.remove_account_files(&self.account, key)
    }

    /// The names of the records in a folder.
    pub(super) fn names(&self, folder: &str) -> Vec<String> {
        self.store.account_files(&self.account, folder).unwrap_or_else(|e| {
            log::warn!("webex copy: a folder couldn't be listed: {}", short(&e));
            Vec::new()
        })
    }
}

/// How an error of the copy reads in the log: no path, as it names a space.
pub(super) fn short(e: &StoreError) -> String {
    match e {
        StoreError::Io { source, .. } | StoreError::NamesUnreadable { source, .. } => format!("{:?}", source.kind()),
        _ => "damaged".to_string(),
    }
}

/// A hostile copy (the `webex_store` fuzz target): a memory store filled from `data`, then opened for one
/// person and read. `data` is pairs of a key and its bytes, split at NUL bytes; the keys are under their
/// copy. `Err` says what doesn't hold.
pub fn fuzz_copy(data: &[u8]) -> std::result::Result<(), String> {
    let me = WebexMe { id: "UEVPUExFL2FuYQ".into(), ..WebexMe::default() };
    let account = account_name(&me);
    let parts: Vec<&[u8]> = data.split(|b| *b == 0).collect();
    let files: Vec<(String, Vec<u8>)> =
        parts.chunks(2).filter_map(|kv| Some((format!("{account}/{}", String::from_utf8_lossy(kv.first()?)), kv.get(1)?.to_vec()))).collect();
    let named = |key: &str| files.iter().rev().find(|(k, _)| *k == format!("{account}/{key}")).map(|(_, bytes)| bytes.clone());
    let mine = named(IDENTITY).is_some_and(|b| serde_json::from_slice::<Identity>(&b).is_ok_and(|who| who.id == me.id));
    let store = Store::memory_from(files);
    let Ok((copy, opened)) = Copy::open(store, &me) else { return Ok(()) };
    if (opened == Opened::Same) != mine {
        return Err(format!("{opened:?} for a copy that is theirs: {mine}"));
    }
    if opened != Opened::Same && !copy.names(SPACES).is_empty() {
        return Err("someone else's spaces are read".into());
    }
    for name in copy.names(SPACES).iter().take(1_000) {
        if copy.read(&format!("{SPACES}/{name}")).is_some_and(|b| b.len() > MAX_RECORD) {
            return Err("a record past its cap".into());
        }
    }
    copy_holds(&copy, &me.id)
}

/// What is read back of a hostile copy, then written to: each space under its own record, its messages in
/// order, its own, within their counts.
fn copy_holds(copy: &Copy, me: &str) -> std::result::Result<(), String> {
    use pages::key_of;
    use quatrelle_model::pim::teams::ChatMessage;
    use quatrelle_model::pim::webex::{MAX_KEPT, MAX_NAMES, MAX_SPACE_MEMBERS, MAX_SPACES};
    let check = |ok: bool, what: &str| if ok { Ok(()) } else { Err(what.to_string()) };
    let _ = copy.list();
    check(copy.people().len() <= MAX_NAMES, "too many names")?;
    outbox::holds(copy, me)?;
    let spaces = copy.spaces();
    check(spaces.len() <= MAX_SPACES, "too many spaces")?;
    for mut r in spaces.into_iter().take(20) {
        let id = r.space.id.clone();
        check(copy.members(&id).len() <= MAX_SPACE_MEMBERS, "too many members")?;
        let sound = |all: &[ChatMessage]| {
            all.iter().all(|m| m.chat == id && m.created > 0) && all.len() <= MAX_KEPT && all.is_sorted_by(|a, b| key_of(a) < key_of(b))
        };
        check(sound(&copy.last_pages(&r, MAX_KEPT)), "messages of another space, too many, or out of their order")?;
        check(copy.before(&r, r.mark.at, 50).len() <= 50, "more messages than asked for")?;
        let _ = copy.unread(&r, me);
        let at = r.space.activity.clamp(1, 253_402_300_799_999);
        let new = ChatMessage { id: "TkVX".into(), chat: id.clone(), created: at, ..ChatMessage::default() };
        copy.upsert(&mut r, vec![new], at).map_err(|e| format!("a message not put: {}", short(&e)))?;
        let found = copy.message(&r, "TkVX").is_some_and(|m| m.chat == id);
        // Before a copy that is full, it isn't kept.
        check(found || r.more_before, "a message put and not found")?;
        copy.delete_messages(&mut r, &["TkVX".to_string()], at).map_err(|e| format!("a message not deleted: {}", short(&e)))?;
        check(copy.message(&r, "TkVX").is_none_or(|m| m.deleted.is_some()), "a message deleted and still there")?;
        let from = copy.last_pages(&r, 3).first().map(key_of).unwrap_or_default();
        copy.cut_before(&mut r, &from).map_err(|e| format!("not cut: {}", short(&e)))?;
        check(copy.last_pages(&r, MAX_KEPT).iter().all(|m| key_of(m) >= from), "messages kept before the cut")?;
    }
    Ok(())
}
