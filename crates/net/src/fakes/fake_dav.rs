// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An in-memory CalDAV / CardDAV server for tests: the well-known redirect, a principal with
//! its homes, one calendar and one address book, PROPFIND, multiget REPORTs, conditional PUT
//! and DELETE, Basic authentication; and a room and equipment among its principals, found by a
//! `principal-property-search` (as Stalwart answers one) or by listing their own collection (as
//! Nextcloud keeps them). When it schedules, its inbox keeps a work time
//! (`calendar-availability`), as Nextcloud's and Stalwart's do (`fake_dav/availability.rs`).

mod availability;
pub mod invitations;
mod sharing;
mod tasks;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use super::Stop;
pub use availability::INBOX;
pub use invitations::Invites;
pub use sharing::{Given, Shares};
pub use tasks::{LIST, Odd, TaskCollection};

pub const USER: &str = "me@studio.example";
pub const PASSWORD: &str = "pw";
pub const CAL: &str = "/dav/cal/work/";
pub const BOOK: &str = "/dav/card/main/";
/// A second calendar of events, listed after the first when [`Data::home`] says so.
pub const HOME: &str = "/dav/cal/home/";

#[derive(Default)]
pub struct Data {
    /// href → (etag, data)
    pub items: BTreeMap<String, (String, String)>,
    pub ctag: u32,
    pub log: Vec<String>,
    /// Each request's host (its `Host` header, without the port) and whether it carried the
    /// password: two names of this one server told apart.
    pub seen: Vec<(String, bool)>,
    /// Where the well-known addresses redirect (`/dav/` when not set).
    pub well_known: Option<String>,
    /// Put before the principal's href, and before the homes' (another site's base: a server
    /// naming another site in its answers).
    pub principal_at: String,
    pub homes_at: String,
    /// Put before the collections' hrefs in their home's listing.
    pub collections_at: String,
    /// The address books besides [`BOOK`] (made by `MKCOL`), by path, with their names.
    pub books: BTreeMap<String, String>,
    /// The vCard versions its address books say they take (none: it doesn't say).
    pub card_versions: Vec<String>,
    /// [`BOOK`]'s name when a `PROPPATCH` changed it.
    pub book_name: Option<String>,
    /// What `MKCOL`, `PROPPATCH` and a collection's `DELETE` answer instead (a status line).
    pub refuse_books: Option<String>,
    /// The principal search finds the rooms; otherwise it isn't offered (501) and the rooms are
    /// listed in `/dav/principals/rooms/` alone.
    pub rooms_searchable: bool,
    /// It schedules (RFC 6638): its principal names its inbox ([`INBOX`]), it says so
    /// (`calendar-auto-schedule`), and it mails guests itself: what it would mail is in
    /// `would_mail` (`scheduling`).
    pub schedules: bool,
    /// The work time its inbox keeps (`calendar-availability`, RFC 7953), as set.
    pub availability: Option<String>,
    /// What setting one answers instead (a status line: SOGo's 403, a 500 that passes).
    pub refuses_availability: Option<&'static str>,
    /// What reading the inbox's work time answers instead (a status line: a 503 that passes).
    pub availability_unread: Option<&'static str>,
    /// Name this (an absolute address, another server's) as the user's inbox.
    pub inbox_elsewhere: Option<String>,
    /// The inbox answers with a redirect to this address.
    pub inbox_moved: Option<String>,
    /// What `OPTIONS` answers instead: a status line and headers.
    pub options: Option<(String, Vec<(String, String)>)>,
    /// The messages a server that schedules would send itself as items are stored or deleted
    /// (`REQUEST uid`, `REPLY uid`, `CANCEL uid`).
    pub would_mail: Vec<String>,
    /// Every item stored is found changed meanwhile (412), as on a server writing it again and
    /// again.
    pub refuse_puts: bool,
    /// The next item stored is taken, and the connection closed before the answer (it's lost).
    pub cut_after_put: bool,
    /// The items (by path) whose storing is refused for themselves alone: 403, naming the
    /// condition, as RFC 6638 servers refuse a scheduling change.
    pub forbidden: Vec<String>,
    /// A second calendar of events, "Home" ([`HOME`]), listed after the first.
    pub home: bool,
    /// A collection whose tag the server fails to give (500), alone or in its home's listing
    /// (as a server did over a calendar subscribed to that was gone).
    pub broken_tag: Option<String>,
    /// A collection (by path) that answers this status instead: to the listing of its items, or
    /// to the reading of them.
    pub broken: Option<(String, Broken, &'static str)>,
    /// Says who the user is, and where their homes are, whatever the password (a server that
    /// lets anyone look): only the homes ask for the right one.
    pub open_principals: bool,
    /// Its other collections, by path: lists of tasks, or calendars that take both (`tasks`).
    pub task_lists: BTreeMap<String, TaskCollection>,
    /// The kinds of items the first calendar says it takes (none: it doesn't say).
    pub work_comps: Vec<&'static str>,
    /// What it answers wrongly about its tasks.
    pub odd: Odd,
    /// How it shares its collections, and with whom (`sharing`).
    pub shares: Shares,
    /// The calendars shared with its user that wait for their answer (`invitations`).
    pub invites: Invites,
}

/// What a broken collection doesn't answer ([`Data::broken`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Broken {
    Listing,
    Reading,
}

/// The principals of the rooms collection: a room, equipment, and a person among them.
const PRINCIPALS: [(&str, &str, &str, &str); 3] = [
    ("/dav/principals/rooms/harbour/", "Harbour room", "ROOM", "harbour@example.com"),
    ("/dav/principals/rooms/beamer/", "Beamer", "RESOURCE", "beamer@example.com"),
    ("/dav/principals/rooms/ann/", "Ann", "INDIVIDUAL", "ann@example.com"),
];

/// A principal's answer: its name, kind and addresses.
fn principal(href: &str, name: &str, kind: &str, email: &str) -> String {
    response(
        href,
        &format!(
            "<d:displayname>{}</d:displayname><c:calendar-user-type>{kind}</c:calendar-user-type><c:calendar-user-address-set><d:href>{href}</d:href><d:href>mailto:{email}</d:href></c:calendar-user-address-set>",
            esc(name)
        ),
    )
}

/// The `displayname` a request's body sets.
fn displayname(body: &str) -> String {
    let raw = body.split("<d:displayname>").nth(1).and_then(|x| x.split("</d:displayname>").next()).unwrap_or_default();
    raw.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

impl Data {
    pub fn put(&mut self, href: &str, data: &str) -> String {
        self.ctag += 1;
        let etag = format!("\"e{}\"", self.ctag);
        self.items.insert(href.to_string(), (etag.clone(), data.to_string()));
        etag
    }
}

pub struct Server {
    pub base: String,
    pub data: Arc<Mutex<Data>>,
    /// Ends the listening thread when the server is dropped.
    pub(crate) _stop: Stop,
}

/// An item's UID, as its first `UID:` line says (unfolded).
fn uid_of(data: &str) -> Option<String> {
    data.replace("\r\n ", "").lines().find_map(|l| l.strip_prefix("UID:")).map(|u| u.trim().to_string())
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn respond(s: &mut impl Write, status: &str, headers: &[(&str, String)], body: &str) {
    let mut head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    let _ = s.write_all(head.as_bytes());
    let _ = s.write_all(body.as_bytes());
}

fn multistatus(responses: &[String]) -> String {
    format!(
        "<?xml version=\"1.0\"?><d:multistatus xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\" xmlns:card=\"urn:ietf:params:xml:ns:carddav\" xmlns:cs=\"http://calendarserver.org/ns/\">{}</d:multistatus>",
        responses.concat()
    )
}

fn response(href: &str, props: &str) -> String {
    format!(
        "<d:response><d:href>{}</d:href><d:propstat><d:prop>{props}</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
        esc(href)
    )
}

pub fn serve() -> Server {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    let data = Arc::new(Mutex::new(Data::default()));
    let shared = data.clone();
    let auth = format!("Basic {}", crate::imap::base64(format!("{USER}:{PASSWORD}").as_bytes()));
    let stop = Stop::new(&l);
    let done = stop.flag();
    std::thread::spawn(move || {
        for conn in l.incoming() {
            if done.load(Ordering::SeqCst) {
                break;
            }
            let Ok(mut s) = conn else { continue };
            let mut reader = BufReader::new(s.try_clone().unwrap());
            let mut first = String::new();
            if reader.read_line(&mut first).unwrap_or(0) == 0 {
                continue;
            }
            let (mut len, mut authorized, mut if_match, mut if_none) = (0usize, false, None::<String>, false);
            let mut host = String::new();
            // Asked to tell the organizer nothing (`Schedule-Reply: F`, RFC 6638 §8.1).
            let mut quiet = false;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                let lower = line.to_ascii_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
                if line.split_once(':').is_some_and(|(k, v)| k.eq_ignore_ascii_case("authorization") && v.trim() == auth) {
                    authorized = true;
                }
                if let Some(v) = line.strip_prefix("If-Match:") {
                    if_match = Some(v.trim().to_string());
                }
                if let Some(v) = lower.strip_prefix("schedule-reply:") {
                    quiet = v.trim() == "f";
                }
                if lower.starts_with("if-none-match:") {
                    if_none = true;
                }
                if let Some(v) = lower.strip_prefix("host:") {
                    host = v.trim().split(':').next().unwrap_or_default().to_string();
                }
            }
            let mut body = vec![0u8; len];
            let _ = reader.read_exact(&mut body);
            let body = String::from_utf8_lossy(&body).to_string();
            let mut parts = first.split_whitespace();
            let (method, path) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("/").to_string());
            let mut d = shared.lock().unwrap();
            d.log.push(format!("{method} {path}"));
            d.seen.push((host.clone(), authorized));
            let open = d.open_principals && !path.starts_with("/dav/cal/") && !path.starts_with("/dav/card/");
            if !authorized && !open {
                respond(&mut s, "401 Unauthorized", &[("WWW-Authenticate", "Basic realm=\"dav\"".into())], "");
                continue;
            }
            if let Some((status, headers, reply)) = d.inbox_answer(&method, &path, &body) {
                respond(&mut s, &status, &headers, &reply);
                continue;
            }
            if let Some((status, headers, reply)) = d.sharing_answer(&method, &path, &body) {
                // No status: done, its answer lost.
                if !status.is_empty() {
                    respond(&mut s, &status, &headers, &reply);
                }
                continue;
            }
            if let Some((status, headers, reply)) = d.tasks_answer(&method, &path, &body) {
                // No status: the connection closes, nothing said.
                if !status.is_empty() {
                    respond(&mut s, &status, &headers, &reply);
                }
                continue;
            }
            match (method.as_str(), path.as_str()) {
                ("OPTIONS", _) => match d.options.clone() {
                    Some((status, headers)) => {
                        let headers: Vec<(&str, String)> = headers.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
                        respond(&mut s, &status, &headers, "");
                    }
                    None => {
                        let dav =
                            if d.schedules { "1, 2, access-control, calendar-access, calendar-auto-schedule" } else { "1, 2, 3, calendar-access" };
                        respond(&mut s, "200 OK", &[("DAV", dav.into())], "");
                    }
                },
                ("PROPFIND", "/.well-known/caldav" | "/.well-known/carddav") => {
                    let to = d.well_known.clone().unwrap_or_else(|| "/dav/".into());
                    respond(&mut s, "301 Moved", &[("Location", to)], "");
                }
                (m @ ("PROPFIND" | "REPORT"), p)
                    if d.broken
                        .as_ref()
                        .is_some_and(|(at, what, _)| at == p && *what == if m == "PROPFIND" { Broken::Listing } else { Broken::Reading }) =>
                {
                    let status = d.broken.as_ref().map_or("500", |(.., s)| *s);
                    respond(&mut s, status, &[], "");
                }
                // A tag it can't give fails the whole answer, the home's listing too.
                ("PROPFIND", p)
                    if (body.contains("getctag") || body.contains("sync-token")) && d.broken_tag.as_deref().is_some_and(|b| b.starts_with(p)) =>
                {
                    respond(&mut s, "500 Internal Server Error", &[], "");
                }
                ("PROPFIND", p) if p != "/dav/" && p.starts_with("/dav/") && body.contains("current-user-principal") => respond(
                    &mut s,
                    "207 Multi-Status",
                    &[],
                    &multistatus(&[response(
                        p,
                        &format!("<d:current-user-principal><d:href>{}/dav/principals/me/</d:href></d:current-user-principal>", d.principal_at),
                    )]),
                ),
                ("PROPFIND", "/dav/") => respond(
                    &mut s,
                    "207 Multi-Status",
                    &[],
                    &multistatus(&[response(
                        "/dav/",
                        &format!("<d:current-user-principal><d:href>{}/dav/principals/me/</d:href></d:current-user-principal>", d.principal_at),
                    )]),
                ),
                ("PROPFIND", "/dav/principals/me/") => {
                    let at = &d.homes_at;
                    let props = format!(
                        "<c:calendar-home-set><d:href>{at}/dav/cal/</d:href></c:calendar-home-set><card:addressbook-home-set><d:href>{at}/dav/card/</d:href></card:addressbook-home-set>\
                         <d:principal-collection-set><d:href>/dav/principals/</d:href><d:href>/dav/principals/rooms/</d:href></d:principal-collection-set>"
                    );
                    respond(&mut s, "207 Multi-Status", &[], &multistatus(&[response("/dav/principals/me/", &props)]));
                }
                ("REPORT", "/dav/principals/") if body.contains("principal-property-search") => {
                    if d.rooms_searchable {
                        let found: Vec<String> = PRINCIPALS
                            .iter()
                            .filter(|p| p.2 != "INDIVIDUAL")
                            .map(|(href, name, kind, email)| principal(href, name, kind, email))
                            .collect();
                        respond(&mut s, "207 Multi-Status", &[], &multistatus(&found));
                    } else {
                        respond(&mut s, "501 Not Implemented", &[], "");
                    }
                }
                ("PROPFIND", "/dav/principals/rooms/") => {
                    let mut rs = vec![response("/dav/principals/rooms/", "<d:resourcetype><d:collection/></d:resourcetype>")];
                    rs.extend(PRINCIPALS.iter().map(|(href, name, kind, email)| principal(href, name, kind, email)));
                    respond(&mut s, "207 Multi-Status", &[], &multistatus(&rs));
                }
                ("PROPFIND", "/dav/cal/" | "/dav/card/") => {
                    let (kind, child, name) = if path == "/dav/cal/" {
                        ("<c:calendar/>", CAL, "Work".to_string())
                    } else {
                        ("<card:addressbook/>", BOOK, d.book_name.clone().unwrap_or_else(|| "Studio".into()))
                    };
                    // The tags only when asked for.
                    let tag = if body.contains("getctag") { format!("<cs:getctag>{}</cs:getctag>", d.ctag) } else { String::new() };
                    let col = |name: &str| {
                        format!(
                            "<d:resourcetype><d:collection/>{kind}</d:resourcetype><d:displayname>{}</d:displayname>{tag}<d:current-user-privilege-set><d:privilege><d:write/></d:privilege></d:current-user-privilege-set>",
                            esc(name)
                        )
                    };
                    let mut rs = vec![
                        response(&path, "<d:resourcetype><d:collection/></d:resourcetype>"),
                        response(&format!("{}{child}", d.collections_at), &col(&name)),
                    ];
                    if path == "/dav/cal/" {
                        if !d.work_comps.is_empty() {
                            rs[1] = rs[1].replacen("<d:displayname>", &format!("{}<d:displayname>", Data::comps_of(&d.work_comps)), 1);
                        }
                        rs.extend(d.listed_tasks());
                    }
                    if path == "/dav/cal/" && d.home {
                        rs.push(response(&format!("{}{HOME}", d.collections_at), &col("Home")));
                    }
                    if path == "/dav/card/" {
                        rs.extend(d.books.iter().map(|(href, name)| response(&format!("{}{href}", d.collections_at), &col(name))));
                    }
                    respond(&mut s, "207 Multi-Status", &[], &multistatus(&rs));
                }
                ("MKCOL" | "PROPPATCH", _) | ("DELETE", _) if d.refuse_books.is_some() && (path.ends_with('/') || method != "DELETE") => {
                    let status = d.refuse_books.clone().unwrap_or_default();
                    respond(&mut s, &status, &[], "");
                }
                ("MKCOL", p) if p.starts_with("/dav/card/") && p.ends_with('/') => {
                    if p == BOOK || d.books.contains_key(p) {
                        respond(&mut s, "405 Method Not Allowed", &[], "");
                    } else {
                        let name = displayname(&body);
                        d.books.insert(p.to_string(), name);
                        d.ctag += 1;
                        respond(&mut s, "201 Created", &[], "");
                    }
                }
                ("PROPPATCH", p) if p == BOOK || d.books.contains_key(p) => {
                    let name = displayname(&body);
                    if p == BOOK {
                        d.book_name = Some(name);
                    } else {
                        d.books.insert(p.to_string(), name);
                    }
                    d.ctag += 1;
                    respond(&mut s, "207 Multi-Status", &[], &multistatus(&[response(p, "<d:displayname/>")]));
                }
                ("DELETE", p) if d.books.contains_key(p) => {
                    d.books.remove(p);
                    d.items.retain(|h, _| !h.starts_with(p));
                    d.ctag += 1;
                    respond(&mut s, "204 No Content", &[], "");
                }
                ("PROPFIND", p) if (p == BOOK || d.books.contains_key(p)) && body.contains("supported-address-data") => {
                    let each: String =
                        d.card_versions.iter().map(|v| format!("<card:address-data-type content-type=\"text/vcard\" version=\"{v}\"/>")).collect();
                    let said = format!("<card:supported-address-data>{each}</card:supported-address-data>");
                    respond(&mut s, "207 Multi-Status", &[], &multistatus(&[response(p, if each.is_empty() { "" } else { &said })]));
                }
                // A collection's tag, asked of it alone.
                ("PROPFIND", p) if (p == CAL || p == BOOK || (p == HOME && d.home) || d.books.contains_key(p)) && body.contains("getctag") => {
                    respond(&mut s, "207 Multi-Status", &[], &multistatus(&[response(p, &format!("<cs:getctag>{}</cs:getctag>", d.ctag))]));
                }
                ("PROPFIND", p) if p == CAL || p == BOOK || (p == HOME && d.home) || d.books.contains_key(p) => {
                    let kind = if p == CAL || p == HOME { "<c:calendar/>" } else { "<card:addressbook/>" };
                    let mut rs = vec![response(p, &format!("<d:resourcetype><d:collection/>{kind}</d:resourcetype>"))];
                    for (href, (etag, _)) in d.items.iter().filter(|(h, _)| h.starts_with(p)) {
                        rs.push(response(href, &format!("<d:getetag>{}</d:getetag><d:resourcetype/>", esc(etag))));
                    }
                    respond(&mut s, "207 Multi-Status", &[], &multistatus(&rs));
                }
                // A search by UID (RFC 4791 §7.8), as `calendar-query` with a `text-match` on it.
                ("REPORT", p) if p == CAL && body.contains("calendar-query") => {
                    let wanted =
                        body.split("text-match").nth(1).and_then(|x| x.split('>').nth(1)).and_then(|x| x.split('<').next()).unwrap_or_default();
                    let found: Vec<String> = d
                        .items
                        .iter()
                        .filter(|(h, (_, v))| h.starts_with(p) && uid_of(v).is_some_and(|u| !wanted.is_empty() && u.contains(wanted)))
                        .map(|(h, (etag, v))| {
                            response(h, &format!("<d:getetag>{}</d:getetag><c:calendar-data>{}</c:calendar-data>", esc(etag), esc(v)))
                        })
                        .collect();
                    respond(&mut s, "207 Multi-Status", &[], &multistatus(&found));
                }
                ("REPORT", p) if p == CAL || p == BOOK || (p == HOME && d.home) || d.books.contains_key(p) => {
                    let field = if p == CAL || p == HOME { "c:calendar-data" } else { "card:address-data" };
                    let mut rs = Vec::new();
                    for href in body.split("<d:href>").skip(1).filter_map(|x| x.split("</d:href>").next()) {
                        if let Some((etag, data)) = d.items.get(href) {
                            rs.push(response(href, &format!("<d:getetag>{}</d:getetag><{field}>{}</{field}>", esc(etag), esc(data))));
                        }
                    }
                    respond(&mut s, "207 Multi-Status", &[], &multistatus(&rs));
                }
                ("PUT", p) => {
                    let current = d.items.get(p).map(|(e, _)| e.clone());
                    let before = d.items.get(p).map(|(_, v)| v.clone());
                    let ok = match (&current, &if_match, if_none) {
                        (Some(_), _, true) => false,
                        (Some(c), Some(m), _) => c == m,
                        (None, Some(_), _) => false,
                        _ => true,
                    } && !d.refuse_puts;
                    // A UID another item of the calendar has: refused, as Nextcloud refuses it.
                    let uid = if p.starts_with("/dav/cal/") { uid_of(&body) } else { None };
                    let twice = uid
                        .is_some_and(|u| d.items.iter().any(|(h, (_, v))| h != p && h.starts_with(CAL) && uid_of(v).as_deref() == Some(u.as_str())));
                    if d.forbidden.iter().any(|f| f == p) {
                        let why = "<?xml version=\"1.0\"?><d:error xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\"><c:unique-scheduling-object-resource/></d:error>";
                        respond(&mut s, "403 Forbidden", &[], why);
                    } else if ok && twice {
                        respond(&mut s, "400 Bad Request", &[], "");
                    } else if ok {
                        let etag = d.put(p, &body);
                        if d.schedules {
                            let mail = scheduling::would_mail(before.as_deref(), &body, quiet);
                            d.would_mail.extend(mail);
                        }
                        if d.cut_after_put {
                            // Taken, never answered: the connection closes as it is dropped.
                            d.cut_after_put = false;
                            continue;
                        }
                        respond(&mut s, "201 Created", &[("ETag", etag)], "");
                    } else {
                        respond(&mut s, "412 Precondition Failed", &[], "");
                    }
                }
                ("DELETE", p) if d.forbidden.iter().any(|f| f == p) => respond(&mut s, "403 Forbidden", &[], ""),
                // Another version than the one named: changed since (RFC 9110 §13.1.1).
                ("DELETE", p) if if_match.is_some() && d.items.get(p).is_some_and(|(etag, _)| if_match.as_ref() != Some(etag)) => {
                    respond(&mut s, "412 Precondition Failed", &[], "");
                }
                ("DELETE", p) => {
                    if let Some((_, old)) = d.items.remove(p) {
                        if d.schedules {
                            let mail = scheduling::would_cancel(&old, quiet);
                            d.would_mail.extend(mail);
                        }
                        d.ctag += 1;
                        respond(&mut s, "204 No Content", &[], "");
                    } else {
                        respond(&mut s, "404 Not Found", &[], "");
                    }
                }
                _ => respond(&mut s, "404 Not Found", &[], ""),
            }
        }
    });
    Server { base, data, _stop: stop }
}

mod scheduling;

#[cfg(test)]
mod awkward;
#[cfg(test)]
mod groups;

#[cfg(test)]
mod tests;
