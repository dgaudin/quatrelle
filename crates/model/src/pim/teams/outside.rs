// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! People of other organisations in Teams: who can be written to and by what name Graph is given
//! them, whose OneDrive a file is on, the link that begins a conversation in Teams itself, and
//! which conversation goes with a meeting. What nobody has confirmed on a real account is in
//! [`assumed`], and only there.
//!
//! What is hostile here: the address (typed, pasted, or an AI agent's), which goes inside the
//! quotes of `users('…')` and into links; the organisation, the id and the address a conversation's
//! members come with (another organisation's word); a file's host and a meeting's link (a
//! stranger's). Each check gives a yes or nothing: what doesn't pass is never cleaned up into
//! something that would, and is never sent.

use std::collections::HashSet;
use std::net::IpAddr;

use super::{Attachment, Member, NEW_CHAT_PEOPLE, Person, TeamsSettings, is_invisible, is_object_id, one_line, person_name_ok, plain_address};
use crate::addr::trust::url_host;
use crate::ical::{is_teams_chat_link, launchable_link};

pub mod assumed;
mod meetings;

pub use meetings::{chat_of_meeting, same_meeting};

/// The shortest and the longest address of someone outside, in bytes.
pub const OUTSIDE_MIN: usize = 3;
pub const OUTSIDE_MAX: usize = 254;
/// The longest domain, in bytes, and the longest of its labels.
const DOMAIN_MAX: usize = 253;
const LABEL_MAX: usize = 63;
/// What an address may not hold: what would end the quoted name, or begin another part of a link.
const REFUSED: &[char] = &[',', ':', '/', '\\', '?', '#', '&', '=', '%', '"', '<', '>', '(', ')'];
/// Where every organisation's OneDrive and SharePoint are.
const SHAREPOINT: &str = ".sharepoint.com";
/// What the name of a file ends with when its image is shown with its message: the kinds the window draws.
const SHOWN_TYPES: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];

/// Whether `label` is one of a DNS name's: 1 to 63 ASCII letters, digits and `-`, none at an end.
fn label_ok(label: &str) -> bool {
    (1..=LABEL_MAX).contains(&label.len())
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// A domain in small letters, when it is one an organisation may have: a DNS name in ASCII of two
/// labels at least, [`DOMAIN_MAX`] bytes at most, never an IP address (nor one written short:
/// no name on the internet ends with a number).
pub fn plain_domain(domain: &str) -> Option<String> {
    let numeric = domain.rsplit('.').next().is_none_or(|last| last.bytes().all(|b| b.is_ascii_digit()));
    let name = domain.len() <= DOMAIN_MAX && domain.contains('.') && domain.split('.').all(label_ok);
    (name && !numeric && domain.parse::<IpAddr>().is_err()).then(|| domain.to_ascii_lowercase())
}

/// An address of someone outside, checked: the only thing that goes in the quotes of `users('…')`.
#[derive(Clone, Debug, PartialEq, Eq)]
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

    /// The address as a request names it inside `users('…')`: its apostrophes doubled, then all of
    /// it percent-encoded, so that it is one name whatever it holds (its `@` as [`assumed::AT_ENCODED`]
    /// says).
    pub fn bound(&self) -> String {
        self.bound_as(assumed::AT_ENCODED)
    }

    /// [`OutsideAddress::bound`], its `@` percent-encoded or not: what `teams check --outside` tries
    /// one after the other.
    pub fn bound_as(&self, at_encoded: bool) -> String {
        let name = encoded(&self.address.replace('\'', "''"));
        if at_encoded { name } else { name.replace("%40", "@") }
    }
}

/// `text` percent-encoded whole: only ASCII letters, digits, `-`, `.`, `_` and `~` stay as they are.
fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// An address that may go in `users('…')` and in a link: [`OUTSIDE_MIN`] to [`OUTSIDE_MAX`] bytes with
/// one `@`, no white space, control, direction or invisible character nor any of [`REFUSED`], and a
/// [`plain_domain`]. White space around it is let go. `None` for anything else.
pub fn outside_address(typed: &str) -> Option<OutsideAddress> {
    let a = typed.trim();
    let bad = |c: char| c.is_whitespace() || c.is_control() || is_invisible(c) || REFUSED.contains(&c);
    if !(OUTSIDE_MIN..=OUTSIDE_MAX).contains(&a.len()) || a.chars().any(bad) {
        return None;
    }
    // A second `@` would be in the domain, which can't hold one.
    let domain = a.split_once('@').filter(|(user, _)| !user.is_empty()).map(|(_, domain)| domain)?;
    Some(OutsideAddress { address: a.to_string(), domain: plain_domain(domain)? })
}

/// Whether `address` is one [`outside_address`] takes just as it is: what an address Graph gives must be.
pub fn outside_address_ok(address: &str) -> bool {
    outside_address(address).is_some_and(|a| a.as_str() == address)
}

/// How Graph is told of a person a conversation is begun with ([`Person::reached`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reached<'a> {
    /// Someone of the organisation's directory, by their object id: a colleague, or a guest, who
    /// must switch to the organisation in Teams to see the conversation.
    Directory { id: &'a str, guest: bool },
    /// Someone of another organisation met in a conversation, in their own Teams: by their object id
    /// and their organisation's (both GUIDs), as Microsoft documents.
    Met { id: &'a str, organisation: &'a str },
    /// Someone known by the address typed alone, in their own Teams: who they are, only Graph's
    /// answer says, and asking it sends them a request ([`assumed::TYPED_BY`]).
    Typed { address: OutsideAddress },
}

impl Person {
    /// How they are reached; `None` for one who can't be: neither an id nor an address that goes with
    /// an organisation, or parts that don't agree. Nothing half known is ever used: a member of
    /// another organisation whose id, organisation or address isn't a plain one can't be written to.
    pub fn reached(&self) -> Option<Reached<'_>> {
        match self.tenant.as_deref() {
            None => (is_object_id(&self.id) && plain_address(&self.address)).then_some(Reached::Directory { id: &self.id, guest: self.guest }),
            // Of another organisation: never a guest of this one, which is another identity.
            Some(_) if self.guest => None,
            Some(t) if self.id.is_empty() => {
                outside_address(&self.address).filter(|a| a.as_str() == self.address && a.domain() == t).map(|address| Reached::Typed { address })
            }
            Some(t) => (is_object_id(&self.id) && is_object_id(t) && outside_address_ok(&self.address))
                .then_some(Reached::Met { id: &self.id, organisation: t }),
        }
    }

    /// Whether they are of another organisation, in their own Teams. A guest isn't: they are reached
    /// in this organisation.
    pub fn outside(&self) -> bool {
        self.tenant.is_some()
    }
}

/// Whether a person can be used: a name that is its own [`one_line`] and not empty, and a way to
/// reach them ([`Person::reached`]).
pub fn person_ok(p: &Person) -> bool {
    person_name_ok(&p.name) && p.reached().is_some()
}

/// What tells a person from the others, in small letters: their id, else their address. An id never
/// has an `@`: one isn't taken for the other.
pub fn person_key(p: &Person) -> String {
    if p.id.is_empty() { p.address.to_ascii_lowercase() } else { p.id.to_ascii_lowercase() }
}

/// Whom a conversation's member is for one to be begun with, `ours` being the user's organisation: a
/// colleague or a guest of its directory, or someone of another organisation, in their own Teams
/// ([`Reached::Met`]). `None` for one Graph doesn't say enough of: no organisation said, which is never taken
/// for ours; not an organisation's account (a personal one, someone anonymous); another organisation's
/// guest, whose id is that one's; an id, an organisation or an address that isn't a plain one. A
/// colleague's address that isn't one is left out: their id is enough.
pub fn member_person(m: &Member, ours: &str) -> Option<Person> {
    let tenant = m.tenant_id.as_deref()?;
    if m.kind != "aadUserConversationMember" || ours.is_empty() {
        return None;
    }
    let inside = tenant.eq_ignore_ascii_case(ours);
    let address = m.address.trim();
    let address = if inside && !plain_address(address) { "" } else { address };
    let name = Some(one_line(&m.name)).filter(|n| !n.is_empty()).unwrap_or_else(|| one_line(address));
    let p = Person {
        id: m.user_id.clone(),
        name,
        address: address.to_string(),
        guest: m.roles.iter().any(|r| r.eq_ignore_ascii_case("guest")),
        tenant: (!inside).then(|| tenant.to_string()),
    };
    person_ok(&p).then_some(p)
}

/// Whether each of these people is there once: by what tells them ([`person_key`]), and those of other
/// organisations by their address too, which is all that is known of some.
pub fn once_each(people: &[Person]) -> bool {
    let mut seen = HashSet::new();
    let mut outside = HashSet::new();
    people.iter().all(|p| seen.insert(person_key(p)) && (!p.outside() || outside.insert(p.address.to_ascii_lowercase())))
}

/// The domains known to be the organisation's: the user's address's, and the one Teams is signed in
/// to when File › Options › Teams names it so. An organisation may have others: someone of one of
/// those is found in the directory.
pub fn own_domains(t: &TeamsSettings) -> Vec<String> {
    let of_address = t.address.rsplit_once('@').and_then(|(_, d)| plain_domain(d));
    let mut out: Vec<String> = of_address.into_iter().chain(plain_domain(&t.tenant)).collect();
    out.dedup();
    out
}

/// The person `text` names when it is a whole address of another organisation: known by it alone
/// ([`Reached::Typed`]), under the address itself, never a name anyone chose. `None` for what isn't
/// an address, one of the organisation's own domains (`own`, [`own_domains`]: the directory has its
/// people), or a personal one ([`personal_address`]). Nothing is asked of anyone.
pub fn typed_person(text: &str, own: &[String]) -> Option<Person> {
    let a = outside_address(text)?;
    if own.iter().any(|d| d.eq_ignore_ascii_case(a.domain())) || assumed::personal(a.domain()) {
        return None;
    }
    let name = one_line(a.as_str());
    let p = Person { id: String::new(), name, address: a.address, guest: false, tenant: Some(a.domain) };
    person_ok(&p).then_some(p)
}

/// `text` when it is a whole address at one of the big mail services: a personal account, which can
/// be reached from Teams itself or by mail only ([`assumed::personal`]).
pub fn personal_address(text: &str) -> Option<OutsideAddress> {
    outside_address(text).filter(|a| assumed::personal(a.domain()))
}

/// Whether `host` is the user's own OneDrive (`drive`, its host) or their organisation's SharePoint
/// (the same name without `-my`).
pub fn own_drive(host: &str, drive: &str) -> bool {
    let site = drive.split_once('.').and_then(|(first, rest)| Some(format!("{}.{rest}", first.strip_suffix("-my")?)));
    !drive.is_empty() && (host.eq_ignore_ascii_case(drive) || site.is_some_and(|s| host.eq_ignore_ascii_case(&s)))
}

/// The host of an `https` address, when it is that host alone (no port, nobody before an `@`), the same
/// whoever reads it ([`url_host`]: no `\`, which a browser takes for a `/`).
fn https_host(url: &str) -> Option<&str> {
    let rest = url.get(..8).filter(|s| s.eq_ignore_ascii_case("https://")).and_then(|_| url.get(8..));
    let host = rest.and_then(|r| r.split(['/', '?', '#', '\\']).next()).unwrap_or_default();
    (plain_domain(host).is_some() && url_host(url).as_deref() == Some(host)).then_some(host)
}

/// Whether `url` is a page on the user's own OneDrive (`drive`, its host) a browser may be handed: what
/// Graph says the page of a file of theirs is must be one. That host alone ([`https_host`]), and
/// [`launchable_link`].
pub fn own_drive_page(url: &str, drive: &str) -> bool {
    https_host(url).is_some_and(|host| host.eq_ignore_ascii_case(drive)) && launchable_link(url)
}

/// The address of `a`, a file shared in a message, when its image is shown with the message, without a
/// click: named as one the window can draw ([`SHOWN_TYPES`]), and on the user's own OneDrive or their
/// organisation's SharePoint (`drive`, the host of that OneDrive: [`own_drive`]). Its sender wrote the
/// address: one of another organisation, or of any other site, would tell someone there that the message
/// is read. So without the user's own host nothing is shown. What the file is, only its bytes will say.
pub fn shown_image<'a>(a: &'a Attachment, drive: Option<&str>) -> Option<&'a str> {
    let Attachment::File { id, name, url, .. } = a else { return None };
    let drawn = name.rsplit_once('.').is_some_and(|(_, e)| SHOWN_TYPES.iter().any(|t| e.eq_ignore_ascii_case(t)));
    let ours = drive.is_some_and(|drive| https_host(url).is_some_and(|host| own_drive(host, drive)));
    (drawn && ours && !id.is_empty()).then_some(url)
}

/// Whether a file's `host` is another organisation's OneDrive or SharePoint: a name under
/// `sharepoint.com`, on a label's boundary, that isn't the user's own ([`own_drive`]). Without the
/// user's own host nothing is said of another's: a colleague's file would be taken for a stranger's.
pub fn foreign_drive(host: &str, own: Option<&str>) -> bool {
    let theirs = plain_domain(host).is_some_and(|h| h.strip_suffix(SHAREPOINT).is_some_and(|name| !name.is_empty()));
    theirs && own.is_some_and(|own| !own.is_empty() && !own_drive(host, own))
}

/// The link that begins a conversation with these people in Teams itself, which can do what Graph
/// doesn't (a personal account, an invitation): `addresses`, 1 to [`NEW_CHAT_PEOPLE`], each one
/// [`outside_address`] takes, once whatever its capitals; `organisation`, the user's own id. `None`
/// when one isn't, or when the link is longer than a browser is handed. Each address is encoded whole:
/// it can't add a person or an option. Nothing is sent until the user does it there.
pub fn teams_new_chat_link(addresses: &[&str], organisation: &str) -> Option<String> {
    let mut seen: Vec<String> = Vec::new();
    let mut users: Vec<String> = Vec::new();
    for a in addresses {
        let a = outside_address(a)?;
        let key = a.as_str().to_ascii_lowercase();
        if !seen.contains(&key) {
            seen.push(key);
            users.push(encoded(a.as_str()));
        }
    }
    if users.is_empty() || users.len() > NEW_CHAT_PEOPLE || !is_object_id(organisation) {
        return None;
    }
    let link = format!("{}?tenantId={organisation}&users={}", assumed::NEW_CHAT_LINK, users.join(","));
    is_teams_chat_link(&link).then_some(link)
}

#[cfg(test)]
mod tests;
