// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Exchange's offline address book: the organisation's whole address book as files the server
//! prepares each day, taken over HTTP to be kept on this computer. Autodiscover says where
//! (`OABUrl`, [MS-OXDSCLI]); `oab.xml` there lists the address books and their files
//! ([MS-OXWOAB] 2.2.5, [`manifest`]); the full details file is compressed by blocks
//! ([MS-OXOAB] 2.11, [`blocks`]) and holds one record a person (2.9, [`records`]). Written from
//! Microsoft's open specifications alone.
//!
//! What's hostile: the address (only its path is kept: the sign-in goes to the server the
//! account is on), and all of the files. Every size is bounded before anything is kept: the
//! manifest, the file, what it unpacks to, a block, a record, the people, their text. A file that
//! says less than it holds, or more, is refused whole: a copy that misses half of the
//! organisation would pass for all of it.

use quatrelle_model::addr::directory::book::BookFile;

use crate::ews::{Client, El, parse};
use crate::http::{Request, Url};
use crate::{NetError, Result};

pub mod blocks;
pub mod records;

/// The largest `oab.xml` and file taken, and the most the file unpacks to.
pub const MAX_MANIFEST: usize = 1 << 20;
pub const MAX_FILE: usize = 128 << 20;
pub const MAX_UNPACKED: u64 = 1 << 30;
/// The most the whole download lasts.
const LASTS: std::time::Duration = std::time::Duration::from_secs(1800);

/// Why there's no copy.
#[derive(Debug)]
pub enum No {
    /// The server offers none, or none Quatrelle reads.
    Offered(&'static str),
    /// The file isn't right.
    File(&'static str),
    Net(NetError),
}

/// The full details file of the Global Address List, as the manifest has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Full {
    pub file: String,
    /// The number of this version: one more at each.
    pub seq: u32,
    pub size: usize,
}

/// Where the address books are, from an Autodiscover answer: on the server at `ews_url`, at the
/// path the answer says (`/OAB/<id>/`).
pub fn address(ews_url: &str, xml: &str) -> Option<String> {
    let doc = parse(xml);
    let account = doc.find("Account")?;
    let protocols: Vec<&El> = account.children("Protocol").collect();
    let said = ["EXPR", "EXCH"].iter().find_map(|kind| {
        let p = protocols.iter().find(|p| p.text_of("Type").map(str::trim) == Some(kind))?;
        path_of(p.text_of("OABUrl")?)
    })?;
    Some(format!("{}{said}", Url::parse(ews_url).ok()?.origin()))
}

/// The path of an `OABUrl`, when it's one the protocol has: `/OAB/` and an id, plain characters.
fn path_of(url: &str) -> Option<String> {
    let url = Url::parse(url.trim()).ok()?;
    let path = url.path.trim_end_matches('/');
    let (root, id) = path.rsplit_once('/')?;
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
    (root.eq_ignore_ascii_case("/oab") && !id.is_empty() && id.len() <= 64 && id.bytes().all(plain)).then(|| format!("/OAB/{id}/"))
}

/// The Global Address List's full details file in `oab.xml` (its address list's name is `/`),
/// in the one format there is since Exchange 2007 (version 4, `ver="32"`).
pub fn manifest(xml: &str) -> Option<Full> {
    let doc = parse(xml);
    let mut lists = Vec::new();
    doc.all("OAL", &mut lists);
    let gal = lists.iter().find(|l| l.attr("dn").map(str::trim) == Some("/"))?;
    let full = gal.children("Full").find(|f| f.attr("ver").map(str::trim) == Some("32"))?;
    let file = full.text.trim();
    // A name in that folder, never a path.
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.');
    let named = !file.is_empty() && file.len() <= 200 && file.bytes().all(plain) && file.to_ascii_lowercase().ends_with(".lzx");
    let number = |k: &str| full.attr(k)?.trim().parse::<u64>().ok();
    let size = number("size").and_then(|n| usize::try_from(n).ok()).filter(|n| (1..=MAX_FILE).contains(n))?;
    (named && number("uncompressedsize").is_none_or(|n| n <= MAX_UNPACKED)).then_some(())?;
    Some(Full { file: file.to_string(), seq: u32::try_from(number("seq")?).ok()?, size })
}

/// The copy the server offers `c`'s account, taken at `now`; `None` when it's the one there is
/// already (`known`).
pub(crate) fn take(c: &Client, known: Option<u32>, now: i64) -> std::result::Result<Option<BookFile>, No> {
    let said = c.discovered().ok_or(No::Net(NetError::No("Autodiscover didn't answer".into())))?;
    let base = address(c.url(), &said).ok_or(No::Offered("Autodiscover names no offline address book"))?;
    let there = c.beside(&base).map_err(No::Net)?.lasting(LASTS);
    let xml = get(&there, &format!("{base}oab.xml"), MAX_MANIFEST).map_err(No::Net)?;
    let Some(xml) = xml else { return Err(No::Offered("no oab.xml")) };
    let full = manifest(&String::from_utf8_lossy(&xml)).ok_or(No::Offered("no full details file of the Global Address List"))?;
    if known == Some(full.seq) {
        return Ok(None);
    }
    let file = get(&there, &format!("{base}{}", full.file), full.size).map_err(No::Net)?.ok_or(No::File("the file isn't there"))?;
    if file.len() != full.size {
        return Err(No::File("another length than the list says"));
    }
    records::people(blocks::Blocks::new(&file).map_err(No::File)?, full.seq, now).map(Some).map_err(No::File)
}

/// A file of the address book's folder, `max` bytes at most; `None` when it isn't there.
fn get(c: &Client, url: &str, max: usize) -> Result<Option<Vec<u8>>> {
    let resp = c.signed(Request::get(url, max))?;
    match resp.status {
        200 => Ok(Some(resp.body.to_vec())),
        403 | 404 | 410 => Ok(None),
        n => Err(NetError::Protocol(format!("the offline address book answered HTTP {n}"))),
    }
}

/// The whole file read, for the fuzz target.
#[doc(hidden)]
pub fn read(file: &[u8]) -> std::result::Result<BookFile, &'static str> {
    records::people(blocks::Blocks::new(file)?, 1, 0)
}

#[cfg(test)]
pub(crate) mod tests;
