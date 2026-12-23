// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What `teams check --outside` asks of Graph about a person of another organisation: a
//! conversation created with their address, a chat read with its members, a file shared with them,
//! their presence and photo.
//!
//! Each call gives Graph's [`Answer`] whatever its status: the check says statuses and codes, and
//! a refusal is what it came to see. A code is said only when it looks like one ([`code_ok`]):
//! never a GUID or an address a server would put there.
//!
//! An address reaches `users('…')` only once checked ([`outside_address`]), its apostrophes
//! doubled, then percent-encoded whole.

use std::net::IpAddr;

use quatrelle_model::pim::teams::{is_bidi, is_object_id};

use super::*;

/// The longest address taken, and the shortest.
const OUTSIDE_MAX: usize = 254;
const OUTSIDE_MIN: usize = 3;
/// What an address may not hold: what would end the quoted name or start another part of the URL.
const REFUSED: &[char] = &[',', ':', '/', '\\', '?', '#', '&', '=', '%', '"', '<', '>', '(', ')'];
/// Error codes said at most: Graph's, then the ones inside it.
const CODES: usize = 3;
/// Longest code said, and the digits it may have (a GUID or a telephone number has more).
const CODE_MAX: usize = 40;
const CODE_DIGITS: usize = 6;
/// The most bytes of a photo taken (none kept).
const PHOTO_MAX: usize = 8 << 20;

/// An address of someone of another organisation, checked.
#[derive(Clone, PartialEq, Eq)]
pub struct OutsideAddress {
    address: String,
    domain: String,
}

impl OutsideAddress {
    pub fn as_str(&self) -> &str {
        &self.address
    }

    /// Its domain, in small letters.
    pub fn domain(&self) -> &str {
        &self.domain
    }
}

/// An address that may go in `users('…')`: 3 to 254 bytes with one `@`, no white space, control,
/// direction or invisible character nor any of [`REFUSED`]; its domain a DNS name in ASCII of two
/// labels at least, never an IP address. `None` for anything else.
pub fn outside_address(typed: &str) -> Option<OutsideAddress> {
    let a = typed.trim();
    let invisible = |c: char| matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}'..='\u{2064}' | '\u{feff}');
    let bad = |c: char| c.is_whitespace() || c.is_control() || is_bidi(c) || invisible(c) || REFUSED.contains(&c);
    if !(OUTSIDE_MIN..=OUTSIDE_MAX).contains(&a.len()) || a.chars().any(bad) {
        return None;
    }
    let (local, domain) = a.split_once('@')?;
    let label = |l: &str| {
        (1..=63).contains(&l.len()) && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    let labels: Vec<&str> = domain.split('.').collect();
    // No name on the internet ends with a number: `10.1` is an address written short.
    let numeric = labels.last().is_none_or(|l| l.bytes().all(|b| b.is_ascii_digit()));
    if local.is_empty() || labels.len() < 2 || !labels.iter().all(|l| label(l)) || numeric || domain.parse::<IpAddr>().is_ok() {
        return None;
    }
    Some(OutsideAddress { address: a.to_string(), domain: domain.to_ascii_lowercase() })
}

/// Whether a link may be one to a file of a Microsoft 365 organisation: `https`, on
/// `….sharepoint.com` ([`on_microsofts_hosts`]), at most 8 KiB without white space.
pub fn outside_file(link: &str) -> bool {
    link.len() <= MAX_SHARE_URL
        && !link.chars().any(|c| c.is_whitespace() || c.is_control() || is_bidi(c))
        && Url::parse(link).is_ok_and(|mut u| {
            u.host.make_ascii_lowercase();
            on_microsofts_hosts(&u)
        })
}

/// Who a member is bound by: a checked address, or an object id.
#[derive(Clone, Copy)]
pub(crate) enum OutsideWho<'a> {
    Address(&'a OutsideAddress),
    /// The address with its `@` as it is, for a server that wouldn't decode it.
    PlainAt(&'a OutsideAddress),
    Id(&'a str),
}

/// What Graph answered, whatever its status.
pub(crate) struct Answer {
    pub(crate) status: u16,
    /// Its error's codes ([`code_ok`] ones), the outer first.
    codes: Vec<String>,
    /// Its JSON (`Null` when it has none).
    pub(crate) body: Value,
}

impl Answer {
    fn of(status: u16, bytes: &[u8]) -> Answer {
        let body: Value = serde_json::from_slice(bytes).unwrap_or(Value::Null);
        // A share's 207 has its error on the one recipient asked for.
        let codes = [body.get("error"), body.pointer("/value/0/error")].into_iter().flatten().next().map(codes_of).unwrap_or_default();
        Answer { status, codes, body }
    }

    /// Done, for the one person asked for (a 207 is a share that failed for some).
    pub(crate) fn ok(&self) -> bool {
        (200..300).contains(&self.status) && self.status != 207 && self.codes.is_empty()
    }

    /// Its status and codes: `HTTP 400 invalidRequest, sharingFailed`.
    pub(crate) fn said(&self) -> String {
        format!("HTTP {} {}", self.status, self.codes.join(", ")).trim_end().to_string()
    }

    pub(crate) fn text(&self, key: &str) -> Option<&str> {
        self.body.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
    }
}

/// The codes of an error and of the ones inside it.
fn codes_of(error: &Value) -> Vec<String> {
    let mut codes: Vec<String> = Vec::new();
    let mut at = Some(error);
    for _ in 0..CODES {
        let Some(e) = at else { break };
        if let Some(code) = e.get("code").and_then(Value::as_str).filter(|c| code_ok(c))
            && !codes.iter().any(|c| c == code)
        {
            codes.push(code.to_string());
        }
        at = e.get("innerError").or_else(|| e.get("innererror"));
    }
    codes
}

/// Whether an error's code looks like Microsoft's (`Forbidden`, `Request_ResourceNotFound`): a
/// letter, then letters, `_` and a few digits.
pub(crate) fn code_ok(code: &str) -> bool {
    code.len() <= CODE_MAX
        && code.starts_with(|c: char| c.is_ascii_alphabetic())
        && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && code.bytes().filter(u8::is_ascii_digit).count() <= CODE_DIGITS
}

impl TeamsClient {
    /// A request to a path of the API: its answer, whatever its status.
    fn asked(&self, method: &str, path: &str, body: Option<&Value>, again: bool) -> Result<Answer> {
        let resp = self.send(&self.prepared(method, &self.at(path), body, false)?, again)?;
        Ok(Answer::of(resp.status, &resp.body))
    }

    /// Create the one-to-one chat of the signed-in user and someone of the organisation `tenant` (its
    /// GUID or a domain of its), or get the one there is. Not repeated on a 503: it may be made.
    pub(crate) fn outside_chat(&self, me: &str, who: OutsideWho<'_>, tenant: &str) -> Result<Answer> {
        let name = |a: &OutsideAddress| http::pct(&a.address.replace('\'', "''"));
        let bound = match who {
            OutsideWho::Address(a) => name(a),
            OutsideWho::PlainAt(a) => name(a).replace("%40", "@"),
            OutsideWho::Id(id) if is_object_id(id) => id.to_string(),
            OutsideWho::Id(_) => return Err(NetError::Refused("not a person's id".into())),
        };
        if !is_object_id(me) || !quatrelle_model::valid_oauth_tenant(tenant) {
            return Err(NetError::Refused("not people a conversation can be created with".into()));
        }
        let kind = "#microsoft.graph.aadUserConversationMember";
        let body = json!({"chatType": "oneOnOne", "members": [
            {"@odata.type": kind, "roles": ["owner"], "user@odata.bind": format!("{}/users('{me}')", self.base)},
            {"@odata.type": kind, "roles": ["owner"], "user@odata.bind": format!("{}/users('{bound}')", self.base), "tenantId": tenant},
        ]});
        self.asked("POST", "/chats", Some(&body), false)
    }

    /// A chat, with its members when asked (`$expand=members`).
    pub(crate) fn outside_chat_read(&self, chat: &str, members: bool) -> Result<Answer> {
        let chat = chat_segment(chat)?;
        self.asked("GET", &format!("/chats/{chat}{}", if members { "?$expand=members" } else { "" }), None, true)
    }

    /// A chat's members (their first page).
    pub(crate) fn outside_members(&self, chat: &str) -> Result<Answer> {
        self.asked("GET", &format!("/chats/{}/members", chat_segment(chat)?), None, true)
    }

    /// The presence of these people, by object id.
    pub(crate) fn outside_presence(&self, ids: &[&str]) -> Result<Answer> {
        self.asked("POST", "/communications/getPresencesByUserId", Some(&json!({ "ids": ids })), true)
    }

    /// Someone's photo: whether Graph gives it.
    pub(crate) fn outside_photo(&self, id: &str) -> Result<Answer> {
        if !is_object_id(id) {
            return Err(NetError::Refused("not a person's id".into()));
        }
        let url = self.at(&format!("/users/{id}/photo/$value"));
        let resp = self.send(&Request::get(&url, PHOTO_MAX).header("Authorization", &self.bearer()?), true)?;
        Ok(Answer::of(resp.status, if resp.ok() { b"" } else { &resp.body }))
    }

    /// Share a file with this address as [`Self::invite`] does (to read, signed in, without a mail).
    pub(crate) fn outside_invite(&self, item: &str, to: &OutsideAddress) -> Result<Answer> {
        let body = json!({"recipients": [{"email": to.address}], "roles": ["read"], "requireSignIn": true, "sendInvitation": false});
        self.asked("POST", &format!("/me/drive/items/{}/invite", item_segment(item)?), Some(&body), true)
    }

    /// A link to a file, to read it, for this address alone (`createLink`, scope `users`).
    pub(crate) fn outside_link(&self, item: &str, to: &OutsideAddress) -> Result<Answer> {
        let body = json!({"type": "view", "scope": "users", "recipients": [{"email": to.address}]});
        self.asked("POST", &format!("/me/drive/items/{}/createLink", item_segment(item)?), Some(&body), true)
    }

    /// The file of this name in [`UPLOAD_FOLDER`]: its id, when there is one (404: none).
    pub(crate) fn outside_own_file(&self, name: &str) -> Result<Answer> {
        self.asked("GET", &format!("/me/drive/root:/{}/{}?$select=id", seg(UPLOAD_FOLDER), seg(name)), None, true)
    }

    /// A shared file's description, by its link. Read as it is: no `Prefer: redeemSharingLink`,
    /// which would take up the share for the user.
    pub(crate) fn outside_shared(&self, link: &str) -> Result<Answer> {
        if !outside_file(link) {
            return Err(NetError::Refused("not a shared file's address".into()));
        }
        self.asked("GET", &format!("/shares/{}/driveItem?$select=id,size,file", share_id(link)), None, true)
    }
}

fn chat_segment(chat: &str) -> Result<String> {
    if own_segment(chat) { Ok(seg(chat)) } else { Err(NetError::Refused("not a chat's id".into())) }
}

fn item_segment(item: &str) -> Result<String> {
    if own_segment(item) { Ok(seg(item)) } else { Err(NetError::Refused("not a file's id".into())) }
}
