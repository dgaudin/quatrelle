// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The accounts mail from another one is filed in ([`Target`]): one with a server (IMAP, JMAP,
//! Exchange, Microsoft Graph), on its thread; and one whose mail is on this computer only.

use quatrelle_model::Flags;
use quatrelle_model::job::transfer::{JMAP_ONE_PER_MESSAGE_ID, TransferEntry, TransferMarks};

use super::archive::{file_new, flag_list};
use super::deposit::{Handed, Stands, Target};
use super::*;
use crate::graph::Filing;
use crate::jmap::Imported;

/// The most messages without a Message-ID whose source is read to find ours among them.
const COMPARED_MAX: usize = 20;

/// The Message-ID a server can be asked for.
fn asked(e: &TransferEntry) -> Option<&str> {
    e.message_id.as_deref().and_then(searched)
}

fn sha256(raw: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, raw).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether a message said to be `size` bytes may be this one: as big as its source, or as big as
/// that is with other line ends.
fn as_big(size: u64, e: &TransferEntry, raw: Option<&[u8]>) -> bool {
    let count = |of: u8| raw.map_or(0, |raw| u64::try_from(raw.iter().filter(|b| **b == of).count()).unwrap_or(u64::MAX));
    let least = e.size.unwrap_or(0).saturating_sub(count(b'\r'));
    Some(size) == e.size || (raw.is_some() && (least..=least.saturating_add(count(b'\n'))).contains(&size))
}

/// Whether the copy a server made again of the source `raw` has all its files, by what `read`
/// says of them: read back (`copy`) when the message has any.
fn files_kept<K: Copy + Eq + std::hash::Hash>(
    raw: &[u8],
    read: impl Fn(&[u8]) -> quatrelle_mime::Files<K>,
    copy: impl FnOnce() -> Result<Vec<u8>>,
) -> Result<bool> {
    // The source is a stranger's: one that breaks its reading leaves the original alone.
    let Some(ours) = connect::fenced(|| read(raw)) else { return Ok(false) };
    if ours.is_empty() {
        return Ok(true);
    }
    match copy() {
        Ok(theirs) => Ok(connect::fenced(|| ours.all_in(&read(&theirs))) == Some(true)),
        // An answer without a source: nothing says the files are there.
        Err(NetError::Protocol(_)) => Ok(false),
        Err(e) => Err(e),
    }
}

/// [`files_kept`] to the byte, and what is signed or encrypted is as it was.
fn kept_whole(raw: &[u8], copy: impl FnOnce() -> Result<Vec<u8>>) -> Result<bool> {
    let sha = |b: &[u8]| <[u8; 32]>::try_from(ring::digest::digest(&ring::digest::SHA256, b).as_ref()).unwrap_or_default();
    let read = |raw: &[u8]| quatrelle_mime::files_by(raw, sha);
    if connect::fenced(|| quatrelle_mime::smime::is_protected(raw)) == Some(false) {
        return files_kept(raw, read, copy);
    }
    let theirs = match copy() {
        Ok(theirs) => theirs,
        Err(NetError::Protocol(_)) => return Ok(false),
        Err(e) => return Err(e),
    };
    let same = connect::fenced(|| quatrelle_mime::smime::same_protection(raw, &theirs)) == Some(true);
    Ok(same && files_kept(raw, read, || Ok(theirs))?)
}

/// Whether the copy Microsoft 365 made of `raw` has as many files as it was given (`there`: how
/// many it has): one more isn't the message either.
fn as_many_files(raw: &[u8], there: impl FnOnce() -> Result<usize>) -> Result<bool> {
    match connect::fenced(|| crate::graph::files_given(raw)).flatten() {
        Some(0) => Ok(true),
        Some(given) => Ok(there()? == given),
        None => Ok(false),
    }
}

/// A message's marks as the cache keeps them, and IMAP writes them.
fn flags_of(m: &TransferMarks) -> Flags {
    Flags {
        seen: m.seen,
        flagged: m.flagged,
        answered: m.answered,
        forwarded: m.forwarded,
        draft: m.draft,
        keywords: m.categories.iter().map(|(k, _)| k.clone()).collect(),
        ..Default::default()
    }
}

/// The marks as JMAP's keywords (RFC 8621 §4.1.1), in lower case as they are kept there.
fn keywords_of(m: &TransferMarks) -> Vec<String> {
    let known = [(m.seen, "$seen"), (m.flagged, "$flagged"), (m.answered, "$answered"), (m.forwarded, "$forwarded"), (m.draft, "$draft")];
    let mut out: Vec<String> = known.iter().filter(|(on, _)| *on).map(|(_, k)| (*k).to_string()).collect();
    out.extend(m.categories.iter().map(|(k, _)| k.to_ascii_lowercase()));
    out
}

/// An account whose mail is on this computer only: Archives, a data file, a POP account.
pub(super) struct Here<'a> {
    pub store: &'a Store,
    pub account: &'a str,
}

impl Here<'_> {
    /// Whether the message numbered `uid` of `folder` is this one, byte for byte.
    fn same(&self, folder: &str, uid: u32, validity: u32, e: &TransferEntry) -> Result<bool> {
        let key = MessageKey { account: self.account.to_string(), folder: folder.to_string(), validity, uid };
        Ok(self.store.load_body(&key)?.is_some_and(|raw| Some(sha256(&raw)) == e.sha256))
    }
}

impl Target for Here<'_> {
    fn stands(&mut self, folder: &str, _: &TransferEntry) -> Result<Stands> {
        let next = self.store.load_folder(self.account, folder)?.free_uid(self.account, folder)?;
        Ok(Stands { uid_next: Some(next), before: Vec::new() })
    }

    fn file(&mut self, folder: &str, e: &TransferEntry, raw: &[u8]) -> Result<Handed> {
        let key = file_new(self.store, self.account, folder, raw, flags_of(&e.marks), e.marks.received.unwrap_or(0))?;
        Ok(Handed::Made(key.uid.to_string()))
    }

    fn holds(&mut self, folder: &str, id: &str, e: &TransferEntry, _: &[u8]) -> Result<bool> {
        let list = self.store.load_folder(self.account, folder)?;
        let Some(uid) = id.parse().ok().filter(|u| list.find(*u).is_some()) else { return Ok(false) };
        self.same(folder, uid, list.validity, e)
    }

    fn copies(&mut self, folder: &str, e: &TransferEntry, uid_next: Option<u32>, _: Option<&[u8]>) -> Result<Option<Vec<String>>> {
        let list = self.store.load_folder(self.account, folder)?;
        let new = list.messages.iter().filter(|m| m.key.uid >= uid_next.unwrap_or(0) && Some(u64::from(m.size)) == e.size);
        let mut found = Vec::new();
        for m in new {
            if self.same(folder, m.key.uid, list.validity, e)? {
                found.push(m.key.uid.to_string());
            }
        }
        Ok(Some(found))
    }
}

/// An account with a server, connected.
impl Target for Worker {
    fn give(&mut self, folder: &str, e: &TransferEntry, id: &str) {
        self.given.add(folder, e, id);
    }

    fn given(&self, folder: &str, e: &TransferEntry) -> Vec<String> {
        self.given.to(folder, e)
    }

    fn stands(&mut self, folder: &str, e: &TransferEntry) -> Result<Stands> {
        if let Some(Conn::Imap(c)) = self.conn.as_mut()
            && let Some((_, next, _)) = c.status_next(folder)?.filter(|(_, next, _)| *next > 0)
        {
            return Ok(Stands { uid_next: Some(next), before: Vec::new() });
        }
        let before = match asked(e) {
            Some(mid) => self.copies_now(folder, mid)?.into_iter().map(|(id, _)| id).collect(),
            None => Vec::new(),
        };
        Ok(Stands { uid_next: None, before })
    }

    fn file(&mut self, folder: &str, e: &TransferEntry, raw: &[u8]) -> Result<Handed> {
        let made = |id: Option<String>| id.map_or(Handed::Unsaid, Handed::Made);
        match self.conn.as_mut() {
            Some(Conn::Imap(c)) => {
                let uid = c.append_dated(folder, &flag_list(&flags_of(&e.marks)), e.marks.received, raw)?;
                Ok(made(uid.map(|u| u.to_string())))
            }
            Some(Conn::Jmap(c)) => match jmap::import_dated(c, &self.jstate, folder, raw, &keywords_of(&e.marks), e.marks.received)? {
                Imported::Made { id } => Ok(Handed::Made(id)),
                // One without a Message-ID can't be told from what was there before.
                Imported::Exists { id } if asked(e).is_some() && jmap::filed_there(c, &self.jstate, folder, &id)?.is_some() => Ok(Handed::There(id)),
                Imported::Exists { .. } => Err(NetError::Refused(JMAP_ONE_PER_MESSAGE_ID.into())),
            },
            Some(Conn::Ews(c)) => crate::ews::file_transfer(c, &self.jstate, folder, raw, &e.marks).map(made),
            Some(Conn::Graph(c)) => Ok(match crate::graph::file_transfer(c, &self.jstate, folder, raw, &e.marks, &mut self.going)? {
                Filing::Made(id) => Handed::Made(id),
                Filing::Partly => Handed::Partly,
                Filing::Held(e) => Handed::Held(e),
            }),
            Some(Conn::Pop) | None => Err(NetError::Closed("not connected".into())),
        }
    }

    fn tidied(&mut self, folder: &str, raw: Option<&[u8]>) -> bool {
        if self.acc.graph.is_none() {
            return true;
        }
        let (Some(Conn::Graph(c)), Some(raw)) = (self.conn.as_ref(), raw) else { return false };
        crate::graph::tidied(c, &self.jstate, folder, raw)
    }

    fn holds(&mut self, folder: &str, id: &str, e: &TransferEntry, raw: &[u8]) -> Result<bool> {
        match self.conn.as_mut() {
            Some(Conn::Imap(c)) => {
                let Ok(uid) = id.parse::<u32>() else { return Ok(false) };
                let validity = c.select(folder, true)?.validity;
                let found = c.uid_fetch(&uid.to_string(), "UID RFC822.SIZE BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)]", "")?;
                let Some(m) = found.into_iter().find(|f| f.uid == uid) else { return Ok(false) };
                let id = quatrelle_mime::written_message_id(m.header.as_deref().unwrap_or_default());
                if e.message_id.as_deref().is_some_and(|mid| mid != id) {
                    return Ok(false);
                }
                if Some(u64::from(m.size)) == e.size {
                    return Ok(true);
                }
                // It may count its line ends otherwise: read back, when it's no bigger than that.
                if !as_big(u64::from(m.size), e, Some(raw)) {
                    return Ok(false);
                }
                let key = MessageKey { account: self.acc.id.clone(), folder: folder.to_string(), validity, uid };
                Ok(quatrelle_mime::same_source(raw, &crate::sync::fetch_source(c, &key)?))
            }
            Some(Conn::Jmap(c)) => Ok(jmap::filed_there(c, &self.jstate, folder, id)? == e.size),
            Some(Conn::Ews(c)) => Ok(crate::ews::filed_there(c, &self.jstate, folder, id, asked(e), e.marks.seen)?
                && files_kept(raw, quatrelle_mime::file_sizes, || crate::ews::source_there(c, &self.jstate, folder, id))?),
            Some(Conn::Graph(c)) => Ok(crate::graph::filed_there(c, &self.jstate, folder, id, asked(e), e.marks.draft)?
                && as_many_files(raw, || crate::graph::files_there(c, &self.jstate, folder, id))?
                && kept_whole(raw, || crate::graph::source_there(c, &self.jstate, folder, id))?),
            Some(Conn::Pop) | None => Err(NetError::Closed("not connected".into())),
        }
    }

    fn copies(&mut self, folder: &str, e: &TransferEntry, uid_next: Option<u32>, raw: Option<&[u8]>) -> Result<Option<Vec<String>>> {
        if let Some(mid) = asked(e) {
            let now = self.copies_now(folder, mid)?.into_iter().map(|(id, _)| id);
            let now = now.filter(|id| uid_next.is_none_or(|next| id.parse::<u32>().is_ok_and(|u| u >= next))).collect();
            return Ok(Some(now));
        }
        // No Message-ID to look by: on IMAP, what came since is told by its size, then its source.
        let (Some(next), Some(Conn::Imap(c))) = (uid_next, self.conn.as_mut()) else { return Ok(None) };
        if c.status_next(folder)?.is_some_and(|(_, now, _)| now == next) {
            return Ok(Some(Vec::new()));
        }
        let validity = c.select(folder, true)?.validity;
        let sizes = c.uid_fetch(&format!("{next}:*"), "UID RFC822.SIZE", "")?;
        let like: Vec<u32> = sizes.iter().filter(|f| f.uid >= next && as_big(u64::from(f.size), e, raw)).map(|f| f.uid).collect();
        if like.len() > COMPARED_MAX {
            return Ok(None);
        }
        let mut found = Vec::new();
        for uid in like {
            let key = MessageKey { account: self.acc.id.clone(), folder: folder.to_string(), validity, uid };
            let there = crate::sync::fetch_source(c, &key)?;
            if Some(sha256(&there)) == e.sha256 || raw.is_some_and(|raw| quatrelle_mime::same_source(raw, &there)) {
                found.push(uid.to_string());
            }
        }
        Ok(Some(found))
    }
}
