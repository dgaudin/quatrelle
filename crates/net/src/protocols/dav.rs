// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Calendars and address books on the account's server: CalDAV (RFC 4791) and CardDAV
//! (RFC 6352) over WebDAV (RFC 4918), found as RFC 6764 describes (an SRV record, then the
//! domain's `/.well-known/` addresses), signed in with the account's password. Nothing at all
//! goes to a site the account doesn't trust ([`Trust`]): a request there is `Untrusted`. The
//! password is never sent first: it answers a server that asks for it (a 401 offering Basic),
//! and only one on a site of the account's servers, or one the user allowed. On those sites,
//! what discovery, a server's answer (a principal, a home, a collection) or a redirect names is
//! asked only on a host of the account's own ([`Trust::owns`]): at a shared host a neighbour on
//! the same site gets nothing (GHSA-fqq8-f723-24r4).
//!
//! A sync first sends what changed here (deletions, then edits and new items, each guarded by
//! the item's etag so a newer copy on the server is never overwritten), then reads every
//! collection whose version (`getctag`) moved: the items' etags, and the data of those that are
//! new or changed (`multiget`). The engine merges the result ([`DavSync`]). Each sync also asks
//! the calendars' home whether the server sends meeting messages itself (RFC 6638), and the
//! user's meetings it stores then tell it to leave them to Quatrelle (`scheduling`).
//!
//! And the user's work time, which a server that schedules keeps on their inbox (RFC 7953).
//!
//! Server answers are hostile: sizes are capped and XML is read without entities beyond XML's
//! own.

mod answers;
mod availability;
mod crossing;
mod discovery;
mod rooms;
mod scheduling;
mod sharing;
mod storing;
mod syncing;
mod tasks;
#[cfg(test)]
mod tests;

use quatrelle_model::AccountConfig;
use quatrelle_model::addr::trust::{Service, Trust, on_address_site, site, url_host};
use quatrelle_model::ical::CalEvent;
use quatrelle_model::pim::{Pim, StoredEvent};
use quatrelle_shield::{Sealed, Zeroizing};

use crate::http::{self, Request, Response, Url};
use crate::{NetError, Result};
pub use answers::{Item, multistatus};
pub use availability::KEEPS_NONE;
#[doc(hidden)]
pub use availability::proppatch_status;
pub use rooms::{precondition_in, refusal_in, rooms_in};
pub use scheduling::Me;
pub use sharing::{
    Dialect, InvitationState, Invitations, NO_SHARING, NOT_SHAREABLE, NOT_THE_OWNER, Sharing, invitation_in, notifications_in, reply_xml, share_xml,
    sharees_in, sharing_in,
};
pub use syncing::{sync, sync_as};

/// Largest answer read.
const MAX_BODY: usize = 32 << 20;
/// Items fetched per `multiget`.
const BATCH: usize = 50;
const DAV: &str = "DAV:";
const CALDAV: &str = "urn:ietf:params:xml:ns:caldav";
const CARDDAV: &str = "urn:ietf:params:xml:ns:carddav";

/// What a collection holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Calendars,
    Contacts,
}

impl Kind {
    fn well_known(self) -> &'static str {
        match self {
            Kind::Calendars => "/.well-known/caldav",
            Kind::Contacts => "/.well-known/carddav",
        }
    }
    fn srv(self) -> &'static str {
        match self {
            Kind::Calendars => "_caldavs._tcp",
            Kind::Contacts => "_carddavs._tcp",
        }
    }
    fn home(self) -> &'static str {
        match self {
            Kind::Calendars => "calendar-home-set",
            Kind::Contacts => "addressbook-home-set",
        }
    }
}

/// A signed-in DAV session.
pub struct Dav {
    /// The `Authorization` header value, sealed.
    auth: Sealed,
    /// The sites a request may go to at all.
    trust: Trust,
    /// The sites the password may answer: `trust`'s, less the address's own domain when no
    /// server of the account is on it and the user didn't allow it.
    password: Trust,
    /// The servers (origins) that asked for the password and had it, this session: the next
    /// requests there carry it.
    signed_in: std::sync::Mutex<std::collections::BTreeSet<String>>,
    /// The neighbours of the account's servers whose calendars or contacts an earlier version
    /// read ([`homes_from_before`]): refused as any other, until a server of the account's names
    /// one again.
    before: Vec<String>,
    /// Those one of the account's servers named again, this session.
    named_again: std::sync::Mutex<std::collections::BTreeSet<String>>,
}

/// The most servers a session remembers being signed in to.
const SERVERS_MAX: usize = 64;

/// What an account's DAV session trusts: its own servers and allowed domains, and the homes
/// found and saved before (`pim`'s), where the password has already gone, unless the user
/// withdrew their site since.
pub fn trust_of(acc: &AccountConfig, pim: &Pim) -> Trust {
    let homes = saved_homes(acc, pim);
    Trust::of(acc, &homes.iter().map(String::as_str).collect::<Vec<_>>())
}

/// Where an account's password may answer a DAV server that asks for it: the sites of its
/// servers, the domains the user allowed and the homes saved before, not the address's own
/// domain for being the address's (`Trust::of_servers`).
pub fn password_trust_of(acc: &AccountConfig, pim: &Pim) -> Trust {
    let homes = saved_homes(acc, pim);
    Trust::of_servers(acc, &homes.iter().map(String::as_str).collect::<Vec<_>>())
}

/// The homes saved before that the account's session trusts as its own: all of them once a sync
/// that gives discovery's addresses the password only on the account's own hosts checked them
/// ([`Pim::dav_homes_checked`]); until then, not one on a neighbour of the account's servers (an
/// earlier version took what a server named there, GHSA-fqq8): that one is looked for again. Unless
/// it is on the site of the address's own domain and has been read since: an organisation's server
/// beside the subdomain its addresses are on (`cloud.corp.example` for `ana@eu.corp.example`).
fn saved_homes(acc: &AccountConfig, pim: &Pim) -> Vec<String> {
    let base = Trust::of(acc, &[]);
    homes(pim).filter(|h| !on_a_neighbour_from_before(&base, pim, h) || (on_address_site(acc, h) && read_from(pim, h))).cloned().collect()
}

/// The hosts of the homes an earlier version found on a neighbour of the account's mail server
/// and has read since. Some are a provider's own under a name of its choosing
/// (`webmail.hoster.example`): once a server of the account's redirects there, or names it, as it
/// did then, the home goes on with nothing asked. The website of the address's domain, or its
/// DNS, naming it says nothing: that's how a neighbour would have been put there.
fn homes_from_before(acc: &AccountConfig, pim: &Pim) -> Vec<String> {
    let base = Trust::of(acc, &[]);
    homes(pim).filter(|h| on_a_neighbour_from_before(&base, pim, h) && read_from(pim, h)).filter_map(|h| url_host(h)).collect()
}

fn homes(pim: &Pim) -> impl Iterator<Item = &String> {
    [&pim.caldav_home, &pim.carddav_home].into_iter().flatten().filter(|h| !h.is_empty())
}

fn on_a_neighbour_from_before(base: &Trust, pim: &Pim, home: &str) -> bool {
    !pim.dav_homes_checked && url_host(home).is_some_and(|host| base.allows(&host) && !base.owns(&host, Service::Dav))
}

/// Whether a calendar, a task list or an address book kept in `pim` was read from `home`'s host.
fn read_from(pim: &Pim, home: &str) -> bool {
    let host = url_host(home);
    let kept = pim.calendars.iter().map(|c| &c.id).chain(pim.task_lists.iter().map(|l| &l.id)).chain(pim.books.iter().map(|b| &b.id));
    host.is_some() && kept.map(|id| url_host(id)).any(|h| h == host)
}

impl Dav {
    /// A session whose password may answer any site of `trust`.
    pub fn new(user: &str, password: &str, trust: Trust) -> Dav {
        let pair = Zeroizing::new(format!("{user}:{password}"));
        let auth = Zeroizing::new(format!("Basic {}", Zeroizing::new(crate::imap::base64(pair.as_bytes())).as_str()));
        Dav {
            auth: Sealed::new(auth.as_bytes()),
            password: trust.clone(),
            trust,
            signed_in: std::sync::Mutex::default(),
            before: Vec::new(),
            named_again: std::sync::Mutex::default(),
        }
    }

    /// An account's session: requests go to the sites it trusts ([`trust_of`]), the password
    /// to those of [`password_trust_of`].
    pub fn for_account(user: &str, password: &str, acc: &AccountConfig, pim: &Pim) -> Dav {
        Dav { password: password_trust_of(acc, pim), before: homes_from_before(acc, pim), ..Dav::new(user, password, trust_of(acc, pim)) }
    }

    /// The `Authorization` header value, in a copy that wipes itself. An error for a secret that
    /// can't be opened: nothing goes out with an empty one.
    fn authorization(&self) -> Result<Zeroizing<String>> {
        crate::oauth::unsealed(&self.auth)
    }

    /// Send a request to `here`, without the password unless this server asked for it before.
    /// A server that asks (a 401 offering Basic) is answered when its site may have the
    /// password, and is `Untrusted` otherwise: nothing more goes there until the user allows
    /// the site. Any other 401 is the caller's to read (no sign-in Quatrelle can make).
    fn send(&self, req: Request, here: &Url) -> Result<Response> {
        let origin = here.origin();
        let known = self.signed_in.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(&origin);
        if known {
            return http::send(&req.header("Authorization", &self.authorization()?));
        }
        let resp = http::send(&req)?;
        if resp.status != 401 || !offers_basic(&resp) {
            return Ok(resp);
        }
        let Some(host) = safe_host(here) else {
            return Err(NetError::Protocol("the server named an address that can't be read safely".into()));
        };
        if !self.password.allows(&host) {
            return Err(NetError::Untrusted { site: site(&host) });
        }
        let resp = http::send(&req.header("Authorization", &self.authorization()?))?;
        if resp.status != 401 {
            let mut known = self.signed_in.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            // A session talks to a handful of servers; a cap all the same.
            if known.len() < SERVERS_MAX {
                known.insert(origin);
            }
        }
        Ok(resp)
    }

    /// One request, following redirects (WebDAV methods keep their method and body), signed in
    /// as [`Dav::send`] does. Each address, the first and those the redirects give, is one of the
    /// account's ([`Dav::sendable`]): nothing at all goes to a site it doesn't trust (`Untrusted`
    /// names it instead), nor to a neighbour of its servers. A redirect is a server's to give, as
    /// an address in its answer is, and often the website's of the address's domain, kept by
    /// someone else than the mail.
    fn request(&self, method: &str, url: &str, depth: Option<&str>, body: &str, extra: &[(&str, &str)]) -> Result<(Response, String)> {
        match self.answered(method, url, depth, body, extra)? {
            (resp, _) if resp.status == 403 => Err(refused_sign_in()),
            r => Ok(r),
        }
    }

    /// [`Dav::request`], a 403 given back as it came: of one collection among the home's, it's
    /// that one's refusal (shared before, no longer), not the account's password's.
    fn answered(&self, method: &str, url: &str, depth: Option<&str>, body: &str, extra: &[(&str, &str)]) -> Result<(Response, String)> {
        let mut url = url.to_string();
        for _ in 0..6 {
            let here = Url::parse(&url)?;
            self.sendable(&here)?;
            let mut req = if body.is_empty() {
                Request { method: method.into(), url: url.clone(), max: MAX_BODY, ..Default::default() }
            } else {
                Request {
                    method: method.into(),
                    url: url.clone(),
                    headers: vec![("Content-Type".into(), "application/xml; charset=utf-8".to_string().into())],
                    body: body.as_bytes().to_vec().into(),
                    max: MAX_BODY,
                    ..Default::default()
                }
            };
            if let Some(d) = depth {
                req = req.header("Depth", d);
            }
            for (k, v) in extra {
                req = req.header(k, v);
            }
            let resp = self.send(req, &here)?;
            if matches!(resp.status, 301 | 302 | 303 | 307 | 308)
                && let Some(loc) = resp.header("Location")
            {
                let next = here.join(loc)?;
                if here.https && !next.https {
                    return Err(NetError::Tls("redirected from https to http".into()));
                }
                self.note_named(&here, &next);
                url = format!("{}{}", next.origin(), next.path);
                continue;
            }
            if resp.status == 401 {
                return Err(refused_sign_in());
            }
            return Ok((resp, url));
        }
        Err(NetError::Protocol("too many redirects".into()))
    }

    fn propfind(&self, url: &str, depth: &str, props: &str) -> Result<(Vec<Item>, String)> {
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><d:propfind xmlns:d=\"{DAV}\" xmlns:c=\"{CALDAV}\" xmlns:card=\"{CARDDAV}\" xmlns:cs=\"http://calendarserver.org/ns/\" xmlns:a=\"http://apple.com/ns/ical/\"><d:prop>{props}</d:prop></d:propfind>"
        );
        let (resp, at) = self.request("PROPFIND", url, Some(depth), &body, &[])?;
        if resp.status != 207 {
            return Err(NetError::No(format!("PROPFIND answered HTTP {}", resp.status)));
        }
        Ok((multistatus(&String::from_utf8_lossy(&resp.body)), at))
    }

    /// Store an item: a new one (`etag` `None`) only if nothing is there, else only if it is
    /// unchanged on the server. Returns the new etag (empty when the server doesn't say).
    pub fn put(&self, url: &str, content_type: &str, data: &str, etag: Option<&str>) -> Result<String> {
        self.put_unless_changed(url, content_type, data, etag)?.ok_or_else(|| NetError::No("changed on the server meanwhile".into()))
    }

    /// [`Dav::put`], an item changed on the server since it was read (412) told apart: `None`.
    pub fn put_unless_changed(&self, url: &str, content_type: &str, data: &str, etag: Option<&str>) -> Result<Option<String>> {
        match self.store(url, content_type, data, etag)? {
            Stored::Yes(etag) => Ok(Some(etag)),
            Stored::Changed => Ok(None),
            Stored::Refused(why) => Err(NetError::No(format!("not allowed ({why})"))),
        }
    }

    /// [`Dav::put_unless_changed`], an item refused for itself alone (403) told apart: the
    /// account's password and the rest of the sync have nothing to do with it.
    pub fn store(&self, url: &str, content_type: &str, data: &str, etag: Option<&str>) -> Result<Stored> {
        self.store_as(url, content_type, data, etag, false)
    }

    /// [`Dav::store`]; `quiet`: a server that schedules is asked to tell the meeting's organizer
    /// nothing (`Schedule-Reply: F`, which RFC 6638 §8.1 has for a deletion, and SabreDAV reads
    /// here as well). The others leave it aside, and go by what the copy says (`SCHEDULE-AGENT`).
    pub(super) fn store_as(&self, url: &str, content_type: &str, data: &str, etag: Option<&str>, quiet: bool) -> Result<Stored> {
        let here = Url::parse(url)?;
        self.sendable(&here)?;
        let cond = match etag {
            Some(e) if !e.is_empty() => ("If-Match", e.to_string()),
            _ => ("If-None-Match", "*".to_string()),
        };
        let mut req = Request {
            method: "PUT".into(),
            url: url.into(),
            headers: vec![("Content-Type".into(), content_type.to_string().into())],
            body: data.as_bytes().to_vec().into(),
            max: 1 << 20,
            ..Default::default()
        };
        req = req.header(cond.0, &cond.1);
        if quiet {
            req = req.header("Schedule-Reply", "F");
        }
        let resp = self.send(req, &here)?;
        match resp.status {
            200..=299 => Ok(Stored::Yes(resp.header("ETag").unwrap_or_default().to_string())),
            401 => Err(NetError::Auth("the calendar server refused the user name or password".into())),
            403 => Ok(Stored::Refused(forbidden(&resp.body))),
            412 => Ok(Stored::Changed),
            // A booking turned down as the meeting is stored (SOGo's room taken at that time).
            s => Err(NetError::No(match refusal_in(s, &resp.body) {
                Some(why) => format!("the server turned it down: {why}"),
                None => format!("the server didn't store it (HTTP {s})"),
            })),
        }
    }

    /// Whether the server sends meeting invitations and answers itself as events are stored
    /// (RFC 6638 §2: `calendar-auto-schedule` in the `DAV` header of its `OPTIONS` answer). Asked
    /// of `url` alone (the account's calendar home): a redirect isn't followed and, as any answer
    /// but a success with a `DAV` header, says nothing (an error); a password refused is `Auth`.
    /// The answer is hostile: its head is capped as every answer's is.
    pub fn schedules(&self, url: &str) -> Result<bool> {
        let here = Url::parse(url)?;
        self.sendable(&here)?;
        let req = Request { method: "OPTIONS".into(), url: url.into(), max: 1 << 16, ..Default::default() };
        let resp = self.send(req, &here)?;
        // Without any `DAV` header the answer isn't the calendar server's (a proxy in front of it
        // answering for it, as a CORS rule does): a DAV server always says one (RFC 4918 §10.1).
        let dav = resp.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("DAV"));
        match resp.status {
            200..=299 if dav => Ok(schedules_in(&resp.headers)),
            200..=299 => Err(NetError::No("OPTIONS answered without a DAV header".into())),
            401 => Err(NetError::Auth("the calendar server refused the user name or password".into())),
            s => Err(NetError::No(format!("OPTIONS answered HTTP {s}"))),
        }
    }

    pub fn delete(&self, url: &str, etag: &str) -> Result<()> {
        self.delete_as(url, etag, false)
    }

    /// [`Dav::delete`]; `quiet`: a server that schedules tells the meeting's organizer nothing of
    /// it (`Schedule-Reply: F`, RFC 6638 §8.1).
    pub(super) fn delete_as(&self, url: &str, etag: &str, quiet: bool) -> Result<()> {
        let here = Url::parse(url)?;
        self.sendable(&here)?;
        let mut req = Request { method: "DELETE".into(), url: url.into(), max: 1 << 20, ..Default::default() };
        if !etag.is_empty() {
            req = req.header("If-Match", etag);
        }
        if quiet {
            req = req.header("Schedule-Reply", "F");
        }
        let resp = self.send(req, &here)?;
        match resp.status {
            200..=299 | 404 | 410 => Ok(()),
            401 => Err(NetError::Auth("the calendar server refused the user name or password".into())),
            403 => Err(NetError::No(format!("the server won't let it be deleted ({})", forbidden(&resp.body)))),
            s => Err(NetError::No(format!("the server didn't delete it (HTTP {s})"))),
        }
    }
}

/// The meeting `parts` (the user's copy) and the server's copy `theirs` crossing it, merged as a
/// sync merges them after a 412 (`crossing`): for the fuzz target, which feeds it hostile copies.
#[doc(hidden)]
pub fn merge_crossing(me: Me<'_>, pim: &Pim, parts: &[&StoredEvent], theirs: &[CalEvent]) -> Option<Vec<CalEvent>> {
    crossing::merged(me, pim, parts, theirs)
}

/// What became of an item stored ([`Dav::store`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stored {
    /// Stored: its new etag (empty when the server doesn't say).
    Yes(String),
    /// Changed on the server since it was read, or there already when stored as new (412).
    Changed,
    /// Refused for this item alone (403: a condition of the server's, RFC 4791 §5.3.2.1 and
    /// RFC 6638 §3.2.4), said as the status and the condition's name.
    Refused(String),
}

/// A 403 said: its status, and the condition the server names (`<D:error>`), when it names one.
fn forbidden(body: &[u8]) -> String {
    match precondition_in(body) {
        Some(name) => format!("HTTP 403: {name}"),
        None => "HTTP 403".into(),
    }
}

/// Whether `DAV` headers say `calendar-auto-schedule` (each may list several, comma-separated).
pub fn schedules_in(headers: &[(String, String)]) -> bool {
    headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("DAV"))
        .any(|(_, v)| v.split(',').any(|t| t.trim().eq_ignore_ascii_case("calendar-auto-schedule")))
}

/// Whether a 401 asks for the one sign-in a DAV session has: a `WWW-Authenticate` naming Basic.
fn offers_basic(resp: &Response) -> bool {
    resp.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("WWW-Authenticate")).any(|(_, v)| {
        // One header may list several challenges, each starting with its scheme.
        v.split(',').any(|c| c.trim_start().get(..5).is_some_and(|s| s.eq_ignore_ascii_case("basic")))
    })
}

pub(crate) fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

impl Dav {
    /// Whether the password, or anything at all, may go to this address: its host's site is
    /// one the account trusts. `Untrusted` names the site otherwise.
    fn reachable(&self, url: &Url) -> Result<()> {
        // A host two parsers could read differently (`evil.example\.good.example`, whose site
        // reads `good.example`) goes nowhere, and is no domain to ask about either.
        let Some(host) = safe_host(url) else {
            return Err(NetError::Protocol("the server named an address that can't be read safely".into()));
        };
        if self.trust.allows(&host) { Ok(()) } else { Err(NetError::Untrusted { site: site(&host) }) }
    }

    /// Whether an address the account didn't set may be asked at all: [`Dav::reachable`], and on
    /// a host of the account's own ([`Trust::owns`]). A neighbour on the site of one of the
    /// account's servers is refused, nothing sent there: at a shared host anyone may rent one
    /// (GHSA-fqq8-f723-24r4), but for a home from before that one of them named again
    /// ([`Dav::note_named`]).
    fn sendable(&self, url: &Url) -> Result<()> {
        self.reachable(url)?;
        let host = safe_host(url).unwrap_or_default();
        let named_again = || self.named_again.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(&host);
        if self.trust.owns(&host, Service::Dav) || named_again() { Ok(()) } else { Err(neighbour(&host)) }
    }

    /// `from` names `to`, in a redirect or an answer: a home from before, named by one of the
    /// account's servers (which has the password), is the account's again ([`homes_from_before`]).
    fn note_named(&self, from: &Url, to: &Url) {
        let (Some(from), Some(to)) = (safe_host(from), safe_host(to)) else { return };
        if self.before.contains(&to) && self.password.owns(&from, Service::Dav) {
            self.named_again.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(to);
        }
    }

    /// Whether a saved address is on a neighbour of the account's servers: on a site it trusts,
    /// not on a host of its own ([`Dav::sendable`] refuses it).
    fn on_a_neighbour(&self, url: &str) -> bool {
        Url::parse(url).is_ok_and(|u| matches!(self.sendable(&u), Err(NetError::Refused(_))))
    }

    /// An href (absolute, or a path) made absolute against the address it came from. The
    /// server's answer is no reason to go elsewhere: an href on a site the account doesn't
    /// trust is `Untrusted`, one on a neighbour of its servers refused ([`Dav::sendable`]), and
    /// one from https down to plain http refused.
    fn absolute(&self, base: &str, href: &str) -> Result<String> {
        let from = Url::parse(base)?;
        let u = from.join(href.trim())?;
        if from.https && !u.https {
            return Err(NetError::Tls("an address the server gave goes from https down to http".into()));
        }
        self.note_named(&from, &u);
        self.sendable(&u)?;
        Ok(format!("{}{}", u.origin(), u.path))
    }
}

fn refused_sign_in() -> NetError {
    NetError::Auth("the calendar server refused the user name or password".into())
}

/// A server's address on a neighbour of the account's servers, refused: said so, with what the
/// user can do when it is in fact their provider's.
fn neighbour(host: &str) -> NetError {
    NetError::Refused(format!(
        "{host} isn't one of this account's servers, though on the same site as one (at a shared host, another customer's may be there): nothing was sent there; if it is your provider's, allow {} in the account's server settings",
        site(host)
    ))
}

/// The host of an address as the trust writes it, when it reads one way only. (`Url` keeps an
/// IPv6 address without its brackets; the trust, and `site`, write it with them, as a URL does.)
fn safe_host(url: &Url) -> Option<String> {
    url_host(&if url.host.contains(':') { format!("[{}]", url.host) } else { url.host.clone() })
}

/// Whether an address saved here can be sent at all: a web address whose host reads one way only.
fn readable(url: &str) -> bool {
    Url::parse(url).is_ok_and(|u| safe_host(&u).is_some())
}

/// The path of an absolute address (multiget names items by path).
fn path_of(url: &str) -> String {
    Url::parse(url).map(|u| u.path).unwrap_or_else(|_| url.to_string())
}
