// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! MAPI over HTTP: where a mailbox is reached, from the server's Autodiscover answer
//! ([MS-OXDSCLI] 2.2.4.1.1.2.6: the `mapiHttp` protocol's `MailStore`). Of the address it names
//! only the mailbox is kept: the requests, which carry the account's sign-in, go to the very
//! server its EWS is on, whatever host the answer says.

use super::{Fail, Read};
use crate::ews::{El, parse};

/// The path every server answers at ([MS-OXCMAPIHTTP] 2.2.2.1).
const PATH: &str = "/mapi/emsmdb/";
/// The address book's ([MS-OXCMAPIHTTP] 2.2.2.1).
const BOOK_PATH: &str = "/mapi/nspi/";
/// Longest `MailboxId` taken.
pub const MAX_MAILBOX_ID: usize = 256;

/// Where a mailbox is reached through MAPI, and the X.500 name its user signs on with.
#[derive(Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub url: String,
    pub dn: String,
}

/// Neither the mailbox nor its user is shown.
impl std::fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Endpoint(<a mailbox>)")
    }
}

/// The mailbox an Autodiscover answer (`xml`) says is reached through MAPI, on the server at
/// `ews_url`: the address outside the organisation first, else the one inside.
pub fn endpoint(ews_url: &str, xml: &str) -> Read<Endpoint> {
    let url = named(ews_url, xml, "MailStore", PATH)?;
    let (dn, _) = crate::ews::autodiscover_legacy_dn(xml).ok_or(Fail::NotOffered("Autodiscover gives no LegacyDN"))?;
    Ok(Endpoint { url, dn })
}

/// Where the organisation's address book is reached (the protocol's `AddressBook`,
/// [MS-OXDSCLI] 2.2.4.1.1.2.6), by the same rule.
pub fn address_book(ews_url: &str, xml: &str) -> Read<String> {
    named(ews_url, xml, "AddressBook", BOOK_PATH)
}

/// The address an answer names in the `mapiHttp` protocol's element `part`, on the server at
/// `ews_url`: its `path` and mailbox alone are kept.
fn named(ews_url: &str, xml: &str, part: &str, path: &str) -> Read<String> {
    let doc = parse(xml);
    let account = doc.find("Response").and_then(|r| r.child("Account"));
    let said_there = account
        .and_then(|a| {
            a.children("Protocol").find(|p| p.attr("Type").map(str::trim) == Some("mapiHttp") && p.attr("Version").map(str::trim) == Some("1"))
        })
        .and_then(|p| p.child(part))
        .ok_or(Fail::NotOffered("Autodiscover names no MAPI over HTTP"))?;
    let id = said(said_there, "ExternalUrl", path)
        .or_else(|| said(said_there, "InternalUrl", path))
        .ok_or(Fail::NotOffered("an address Quatrelle doesn't take"))?;
    let ews = crate::http::Url::parse(ews_url).map_err(Fail::Net)?;
    Ok(format!("{}{path}?MailboxId={id}", ews.origin()))
}

/// The `MailboxId` of the address in `store`'s element `name`, when it's one to be asked at: over
/// https, the protocol's own path, an id of plain characters.
fn said(store: &El, name: &str, at: &str) -> Option<String> {
    let url = crate::http::Url::parse(store.text_of(name)?).ok()?;
    let local = matches!(url.host.as_str(), "127.0.0.1" | "localhost");
    if !url.https && !local {
        return None;
    }
    let (path, query) = url.path.split_once('?')?;
    if !path.eq_ignore_ascii_case(at) {
        return None;
    }
    let (_, id) = query.split('&').filter_map(|p| p.split_once('=')).find(|(k, _)| k.eq_ignore_ascii_case("MailboxId"))?;
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"@.{}_-".contains(&b);
    (!id.is_empty() && id.len() <= MAX_MAILBOX_ID && id.bytes().all(plain)).then(|| id.to_string())
}
