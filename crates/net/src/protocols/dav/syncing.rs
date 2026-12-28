// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A sync of an account's calendars and address books: what changed here goes up, then what the
//! server has comes down.

use std::collections::{HashMap, HashSet};

use quatrelle_model::ical;
use quatrelle_model::pim::notices::warnings::Said;
use quatrelle_model::pim::{
    BookChange, BookInfo, CalendarInfo, DavSync, LOCAL, Pim, StoredCard, StoredEvent, is_local_book, is_local_task_list, is_web_calendar,
};
use quatrelle_model::vcard;

use super::answers::whole;
use super::discovery::starts;
use super::scheduling::Me;
use super::{BATCH, CALDAV, CARDDAV, DAV, Dav, Item, Kind, multistatus, path_of, readable, refused_sign_in, xml_escape};
use super::{storing, tasks};
use crate::http::{Request, Url};
use crate::{NetError, Result};

impl Dav {
    /// The collections in a home (calendars that hold events, or address books).
    pub fn collections(&self, kind: Kind, home: &str) -> Result<Vec<Item>> {
        let mut left_out = Vec::new();
        let mut found = self.collections_in(kind, home, &mut left_out);
        if let Ok(found) = &mut found {
            found.retain(|c| kind == Kind::Contacts || tasks::takes(c, "VEVENT"));
        }
        for why in left_out {
            log::warn!("calendars and contacts: a collection is left out: {why}");
        }
        found
    }

    /// [`Dav::collections`], and those of tasks, one the home names on a neighbour of the account's servers left out
    /// (nothing sent there), why said in `left_out`: the others sync all the same.
    fn collections_in(&self, kind: Kind, home: &str, left_out: &mut Vec<String>) -> Result<Vec<Item>> {
        let (items, at, tagged) = self.listed(home)?;
        let want = if kind == Kind::Calendars { "calendar" } else { "addressbook" };
        let mut out = Vec::new();
        for mut i in items.into_iter().filter(|i| i.kinds.iter().any(|k| k == want)) {
            if kind == Kind::Calendars && !tasks::takes(&i, "VEVENT") && !tasks::takes(&i, "VTODO") {
                continue;
            }
            i.href = match self.absolute(&at, &i.href) {
                Ok(href) => href,
                Err(NetError::Refused(why)) => {
                    if !left_out.contains(&why) {
                        left_out.push(why);
                    }
                    continue;
                }
                Err(e) => return Err(e),
            };
            if !tagged {
                self.tag(&mut i)?;
            }
            out.push(i);
        }
        Ok(out)
    }

    /// What's in a home, where it was found, and whether each came with its tag. A server may fail
    /// the whole listing (5xx) over the tag of one broken collection, as one did over a calendar
    /// subscribed to that was gone: every calendar of the account's was missing, and the sync
    /// stopped there, the contacts with it. Listed again without the tags, each is then asked
    /// for its own ([`Dav::tag`]).
    fn listed(&self, home: &str) -> Result<(Vec<Item>, String, bool)> {
        let props = |tags: &str| {
            format!("<d:resourcetype/><d:displayname/>{tags}<a:calendar-color/><c:supported-calendar-component-set/><d:current-user-privilege-set/>")
        };
        let status = match self.propfind_or(home, "1", &props(TAGS))? {
            Ok((items, at)) => return Ok((items, at, true)),
            Err(403) => return Err(refused_sign_in()),
            Err(status) => status,
        };
        if status >= 500
            && let Ok((items, at)) = self.propfind_or(home, "1", &props(""))?
        {
            return Ok((items, at, false));
        }
        Err(NetError::No(format!("PROPFIND answered HTTP {status}")))
    }

    /// The tag of a collection listed without: none when the server doesn't say it, and its items
    /// are then compared by their etags at every sync.
    fn tag(&self, collection: &mut Item) -> Result<()> {
        if let Ok((found, _)) = self.propfind_or(&collection.href, "0", TAGS)?
            && let Some(own) = found.into_iter().next()
        {
            collection.props.extend(own.props.into_iter().filter(|(k, _)| k == "getctag" || k == "sync-token"));
        }
        Ok(())
    }

    /// A PROPFIND of `props` ([`Dav::propfind`]): what it found and where, or the HTTP status the
    /// server answered instead (`Err` inside), said in the log with what was asked.
    pub(super) fn propfind_or(&self, url: &str, depth: &str, props: &str) -> Result<std::result::Result<(Vec<Item>, String), u16>> {
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><d:propfind xmlns:d=\"{DAV}\" xmlns:c=\"{CALDAV}\" xmlns:card=\"{CARDDAV}\" xmlns:cs=\"http://calendarserver.org/ns/\" xmlns:a=\"http://apple.com/ns/ical/\"><d:prop>{props}</d:prop></d:propfind>"
        );
        let (resp, at) = self.answered("PROPFIND", url, Some(depth), &body, &[])?;
        if resp.status != 207 {
            log::info!("calendars and contacts: PROPFIND {} (Depth: {depth}) answered HTTP {}", path_of(&at), resp.status);
            return Ok(Err(resp.status));
        }
        Ok(Ok((complete(&resp.body)?, at)))
    }

    /// The items in a collection and their etags, as the server lists them.
    pub(super) fn items(&self, collection: &str) -> Result<Listing> {
        let (items, at) = self
            .propfind_or(collection, "1", "<d:getetag/><d:resourcetype/>")?
            .map_err(|status| NetError::No(format!("PROPFIND answered HTTP {status}")))?;
        let mut out = Listing::default();
        for i in items {
            if i.kinds.iter().any(|k| k == "collection") {
                out.itself = true;
                continue;
            }
            let href = self.absolute(&at, &i.href)?;
            match i.props.get("getetag") {
                Some(etag) => out.tagged.push((href, etag.clone())),
                None => out.untagged.push(href),
            }
        }
        Ok(out)
    }

    /// The data of items (`calendar-data` or `address-data`), by absolute href.
    pub fn multiget(&self, kind: Kind, collection: &str, hrefs: &[String]) -> Result<Vec<(String, String, String)>> {
        let mut out = Vec::new();
        for chunk in hrefs.chunks(BATCH) {
            let refs: String = chunk.iter().map(|h| format!("<d:href>{}</d:href>", xml_escape(&path_of(h)))).collect();
            let body = match kind {
                Kind::Calendars => format!(
                    "<?xml version=\"1.0\" encoding=\"utf-8\"?><c:calendar-multiget xmlns:d=\"{DAV}\" xmlns:c=\"{CALDAV}\"><d:prop><d:getetag/><c:calendar-data/></d:prop>{refs}</c:calendar-multiget>"
                ),
                Kind::Contacts => format!(
                    "<?xml version=\"1.0\" encoding=\"utf-8\"?><card:addressbook-multiget xmlns:d=\"{DAV}\" xmlns:card=\"{CARDDAV}\"><d:prop><d:getetag/><card:address-data/></d:prop>{refs}</card:addressbook-multiget>"
                ),
            };
            let (resp, at) = self.answered("REPORT", collection, Some("1"), &body, &[])?;
            if resp.status != 207 {
                return Err(NetError::No(format!("REPORT answered HTTP {}", resp.status)));
            }
            let field = if kind == Kind::Calendars { "calendar-data" } else { "address-data" };
            for i in complete(&resp.body)? {
                if let Some(data) = i.props.get(field) {
                    out.push((self.absolute(&at, &i.href)?, i.props.get("getetag").cloned().unwrap_or_default(), data.clone()));
                }
            }
        }
        Ok(out)
    }

    /// What changed in a collection: its items' addresses that are as they're kept here (`have`,
    /// their versions by address), and the others read. `None`: the server answers for it with an
    /// error (gone, broken, no longer the account's to read), said in `errors` by its name; it's
    /// that collection's alone, and the others are read all the same. A refused sign-in, a site
    /// not trusted or the network failing is the account's.
    fn changed(&self, kind: Kind, (collection, name): (&str, &str), have: &HashMap<&str, &str>, errors: &mut Vec<String>) -> Result<Option<Changed>> {
        let read = || {
            let listing = self.items(collection)?;
            let (kept, fetch): (Vec<_>, Vec<_>) = listing.tagged.into_iter().partition(|(h, t)| have.get(h.as_str()) == Some(&t.as_str()));
            let hrefs = |v: Vec<(String, String)>| v.into_iter().map(|(h, _)| h).collect::<Vec<String>>();
            let asked = hrefs(fetch);
            let mut read = self.multiget(kind, collection, &asked)?;
            // An address may be written one way in the listing and another here (`%2e` for a dot):
            // the item is the one listed.
            let listed: HashSet<&str> = asked.iter().map(String::as_str).collect();
            if read.iter().any(|(h, ..)| !listed.contains(h.as_str())) {
                let plain: HashMap<Vec<u8>, &String> = asked.iter().map(|h| (quatrelle_model::mailto::percent_decode_bytes(h), h)).collect();
                for (h, ..) in read.iter_mut().filter(|(h, ..)| !listed.contains(h.as_str())) {
                    if let Some(same) = plain.get(&quatrelle_model::mailto::percent_decode_bytes(h)) {
                        h.clone_from(same);
                    }
                }
            }
            Ok(Changed { kept: hrefs(kept), read, asked, untagged: listing.untagged, itself: listing.itself })
        };
        match read() {
            Ok(r) => Ok(Some(r)),
            Err(e @ (NetError::No(_) | NetError::Refused(_) | NetError::Later(_) | NetError::Bad(_) | NetError::Protocol(_))) => {
                log::warn!("calendars and contacts: {} can't be read, what's kept of it stays: {e}", path_of(collection));
                errors.push(format!("{name}: {e}"));
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }
}

/// A collection's items as the server lists them: their addresses and etags, those named without
/// one, and whether it named the collection itself, as it does (RFC 4918 §9.1): an answer without
/// it isn't that collection's listing.
#[derive(Default)]
pub(super) struct Listing {
    tagged: Vec<(String, String)>,
    untagged: Vec<String>,
    itself: bool,
}

/// What [`Dav::changed`] found: the items as they're kept here, those asked for and those read,
/// and the listing's `untagged` and `itself` ([`Listing`]).
pub(super) struct Changed {
    pub kept: Vec<String>,
    pub asked: Vec<String>,
    pub read: Vec<(String, String, String)>,
    pub untagged: Vec<String>,
    pub itself: bool,
}

/// The answers of a multistatus that came whole: what one cut midway leaves out isn't gone.
fn complete(body: &[u8]) -> Result<Vec<Item>> {
    let xml = String::from_utf8_lossy(body);
    if whole(&xml) { Ok(multistatus(&xml)) } else { Err(NetError::Protocol("the server's answer was cut midway".into())) }
}

/// What changes when anything in a collection does: CalendarServer's tag, and WebDAV's own.
const TAGS: &str = "<cs:getctag/><d:sync-token/>";

/// Whether `book` is a collection in the account's home `home`: on the same site, under its path
/// (not the home itself), with no way up in it.
pub(super) fn in_home(book: &str, home: &str) -> bool {
    let (Ok(b), Ok(h)) = (Url::parse(book), Url::parse(home)) else { return false };
    let home_path = if h.path.ends_with('/') { h.path.clone() } else { format!("{}/", h.path) };
    let up = b.path.split('/').any(|seg| matches!(seg.to_ascii_lowercase().as_str(), "." | ".." | "%2e" | "%2e%2e" | ".%2e" | "%2e."));
    !b.host.is_empty()
        && b.host.eq_ignore_ascii_case(&h.host)
        && (b.port, b.https) == (h.port, h.https)
        && b.path.len() > home_path.len()
        && b.path.starts_with(&home_path)
        && !b.path.contains('?')
        && !up
}

/// The address books made, renamed or deleted here, done on the server (RFC 5689's extended
/// MKCOL, PROPPATCH of the name, DELETE). One the server refuses is given up, said in the
/// errors; one it couldn't be asked about (offline, busy) waits for the next sync. Only the
/// account's own books are changed: one not in this account's home is given up. A book deleted
/// here is no longer among the account's books (the engine takes it off at once): it's known by
/// its place in the home.
fn book_changes(dav: &Dav, home: &str, pim: &Pim, out: &mut DavSync) -> Result<()> {
    for change in &pim.book_changes {
        // One of the account's books read from its server (an address it can be asked at).
        let own = |book: &str| {
            pim.books.iter().any(|b| b.id == book && !b.read_only) && !is_local_book(book) && Url::parse(book).is_ok_and(|u| !u.host.is_empty())
        };
        let deletable = |book: &str| !is_local_book(book) && in_home(book, home) && !pim.books.iter().any(|b| b.id == book && b.read_only);
        let asked = match change {
            BookChange::Create { name } => {
                // Named after its name alone: a sync that made it and didn't get to say so asks
                // again for the same collection, then there already.
                let url = format!("{}/quatrelle-{:016x}/", home.trim_end_matches('/'), quatrelle_store::fnv64(&name.to_lowercase()));
                let body = format!(
                    "<?xml version=\"1.0\" encoding=\"utf-8\"?><d:mkcol xmlns:d=\"{DAV}\" xmlns:card=\"{CARDDAV}\"><d:set><d:prop><d:resourcetype><d:collection/><card:addressbook/></d:resourcetype><d:displayname>{}</d:displayname></d:prop></d:set></d:mkcol>",
                    xml_escape(name)
                );
                match dav.book_request("MKCOL", &url, &body) {
                    // Something there already (RFC 4918 §9.3.1): made, when it's that address book.
                    Ok(405) if dav.is_address_book(&url) => Ok(201),
                    r => r,
                }
            }
            BookChange::Rename { book, name } if own(book) => {
                let body = format!(
                    "<?xml version=\"1.0\" encoding=\"utf-8\"?><d:propertyupdate xmlns:d=\"{DAV}\"><d:set><d:prop><d:displayname>{}</d:displayname></d:prop></d:set></d:propertyupdate>",
                    xml_escape(name)
                );
                dav.book_request("PROPPATCH", book, &body)
            }
            BookChange::Delete { book } if deletable(book) => match dav.book_request("DELETE", book, "") {
                Ok(404 | 410) => Ok(204),
                r => r,
            },
            // Never asked: said as what it is, not as a refusal of the server's.
            BookChange::Rename { .. } | BookChange::Delete { .. } => {
                Err(NetError::No("only the account's own address books are changed from here".into()))
            }
        };
        match asked {
            Ok(200..=299) => out.book_changes_done.push(change.clone()),
            // The server's busy: asked again next time.
            Ok(s) if s >= 500 => out.errors.push(format!("address books: the server answered HTTP {s}; tried again next time")),
            Ok(s) => {
                out.errors.push(format!("address books: the server refused the change (HTTP {s})"));
                out.book_changes_refused.push(change.clone());
            }
            Err(e @ NetError::Auth(_)) => return Err(e),
            Err(e @ NetError::No(_)) => {
                out.errors.push(format!("address books: {e}"));
                out.book_changes_refused.push(change.clone());
            }
            // Somewhere the account doesn't trust (nothing went there): never to be sent.
            Err(NetError::Untrusted { site }) => {
                out.errors.push(format!("address books: {site} isn't one of the account's sites; the change isn't sent"));
                out.book_changes_refused.push(change.clone());
            }
            Err(e) => out.errors.push(format!("address books: {e}")),
        }
    }
    Ok(())
}

impl Dav {
    /// Whether there's an address book at `url` (asked of the server; none when it can't say).
    fn is_address_book(&self, url: &str) -> bool {
        self.propfind(url, "0", "<d:resourcetype/>").is_ok_and(|(items, _)| items.iter().any(|i| i.kinds.iter().any(|k| k == "addressbook")))
    }

    /// A change to a collection (`MKCOL`, `PROPPATCH`, `DELETE`), signed in as every request is:
    /// its status, the password refused (401) an `Auth` error, a refusal (403) the caller's.
    pub(super) fn book_request(&self, method: &str, url: &str, body: &str) -> Result<u16> {
        let here = Url::parse(url)?;
        self.sendable(&here)?;
        let mut req = Request { method: method.into(), url: url.into(), max: 1 << 20, ..Default::default() };
        if !body.is_empty() {
            req = req.header("Content-Type", "application/xml; charset=utf-8");
            req.body = body.as_bytes().to_vec().into();
        }
        let resp = self.send(req, &here)?;
        if resp.status == 401 {
            return Err(NetError::Auth("the calendar server refused the user name or password".into()));
        }
        Ok(resp.status)
    }
}

/// The longest uid used as a file name as it is.
const NAME_KEEP: usize = 100;

/// A file name for a new item (one already on the server keeps the address it has). A short
/// uid of plain characters is the name; any other keeps its readable start and adds `~` and a
/// hash of the whole uid, so two uids alike in what's kept still get names of their own (a plain
/// name never has a `~`). `@` is plain (an address's path may have it, RFC 3986): Quatrelle's own
/// uids have one, and Zimbra takes an item only by its uid's name (#401).
pub(super) fn resource_name(uid: &str, ext: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@');
    if !uid.is_empty() && uid.len() <= NAME_KEEP && uid.chars().all(plain) {
        return format!("{uid}.{ext}");
    }
    let safe: String = uid.chars().map(|c| if plain(c) { c } else { '-' }).take(NAME_KEEP).collect();
    format!("{safe}~{:016x}.{ext}", quatrelle_store::fnv64(uid))
}

/// Whether `e` is a refused sign-in of a server the user never asked for (upstream issue #485):
/// its home found by itself in this sync from the mail account's domain (`found`), and nothing
/// of that kind read from it before. A server that lets anyone look but isn't set up for the
/// account refuses the mail's password, and that was said at every sync for calendars or
/// contacts the user never had there. It's taken as none found: looked for again a day later,
/// and written in the log. A home kept from before, or calendars or contacts read from it (the
/// password changed since), and a refusal is said.
fn unasked(found: bool, pim: &Pim, kind: Kind, e: &NetError) -> bool {
    let read = match kind {
        Kind::Calendars => {
            pim.calendars.iter().any(|c| c.id != LOCAL && !is_web_calendar(&c.id)) || pim.task_lists.iter().any(|l| !is_local_task_list(&l.id))
        }
        Kind::Contacts => pim.books.iter().any(|b| !is_local_book(&b.id)),
    };
    let quiet = found && !read && matches!(e, NetError::Auth(_));
    if quiet {
        let what = if kind == Kind::Calendars { "calendars" } else { "contacts" };
        log::info!("{what}: the server found from the account's domain refused the password: taken as none found");
    }
    quiet
}

/// Sync an account's calendars and address books with its server. `pim` is what the engine
/// last saved; nothing is written here: the result is for the engine to merge.
pub fn sync(dav: &Dav, email: &str, imap_host: &str, pim: &Pim, now: i64, local: quatrelle_model::zone::Zone) -> Result<DavSync> {
    sync_as(dav, Me { email, username: "" }, imap_host, pim, now, local)
}

/// [`sync`] for an account whose user name may be an address of the user's too (`me`): their
/// meetings and their answers are known by either.
pub fn sync_as(dav: &Dav, me: Me<'_>, imap_host: &str, pim: &Pim, now: i64, local: quatrelle_model::zone::Zone) -> Result<DavSync> {
    sync_from(dav, &|kind| starts(kind, me.email, imap_host), me, pim, now, local)
}

/// [`sync_as`], a missing home looked for from `starts`' addresses.
pub(super) fn sync_from(
    dav: &Dav,
    starts: &dyn Fn(Kind) -> Vec<String>,
    me: Me<'_>,
    pim: &Pim,
    now: i64,
    local: quatrelle_model::zone::Zone,
) -> Result<DavSync> {
    let mut out = DavSync::default();
    // Where the collections live (looked up once; again a day after finding none, or at once
    // when the site the last look stopped at has been allowed since).
    let allowed = pim.dav_untrusted.as_deref().is_some_and(|s| dav.trust.allows(s));
    let retry = allowed || pim.dav_checked.is_none_or(|t| now.saturating_sub(t) > 86_400);
    // A look that stops at a site the account doesn't trust finds nothing, as one that finds no
    // server does, and is noted (to ask about); the other kind, and what has a home, sync all the
    // same.
    let find = |kind: Kind, out: &mut DavSync| -> Result<Option<String>> {
        out.looked = true;
        match dav.discover_from(kind, &starts(kind)) {
            Err(NetError::Untrusted { site }) => {
                out.untrusted.get_or_insert(site);
                Ok(None)
            }
            // Found only on a neighbour of the account's servers: nothing sent there, said, and
            // looked for again a day later.
            Err(NetError::Refused(why)) => {
                out.errors.push(why);
                Ok(None)
            }
            r => r,
        }
    };
    // A home saved on a neighbour of the account's servers (an earlier version took what a
    // server named there, GHSA-fqq8) has nothing sent to it: it is looked for again at once.
    let saved = |h: &Option<String>| h.clone().filter(|h| !h.is_empty());
    let from_before = |h: &str| {
        let neighbour = dav.on_a_neighbour(h);
        if neighbour {
            log::warn!("calendars and contacts: a home kept on a neighbour of the account's servers is looked for again");
        }
        neighbour
    };
    out.caldav_home = match saved(&pim.caldav_home) {
        Some(h) if !from_before(&h) => Some(h),
        Some(_) => find(Kind::Calendars, &mut out)?,
        None if retry => find(Kind::Calendars, &mut out)?,
        None => None,
    };
    out.carddav_home = match saved(&pim.carddav_home) {
        Some(h) if !from_before(&h) => Some(h),
        Some(_) => find(Kind::Contacts, &mut out)?,
        None if retry => find(Kind::Contacts, &mut out)?,
        None => None,
    };
    out.checked = now;
    out.homes_checked = true;
    // Found by itself in this sync, from the mail account's domain, not kept from a sync before.
    let found_calendars = out.caldav_home.is_some() && out.caldav_home != saved(&pim.caldav_home);
    let found_books = out.carddav_home.is_some() && out.carddav_home != saved(&pim.carddav_home);
    // 0. Address books made, renamed or deleted here (read again below, as the server has them).
    if let Some(home) = out.carddav_home.clone().filter(|h| !h.is_empty()) {
        book_changes(dav, &home, pim, &mut out)?;
    }
    if let Some(home) = out.caldav_home.clone().filter(|h| !h.is_empty()) {
        tasks::list_changes(dav, &home, pim, &mut out)?;
    }

    // 1. Deletions made here. The task lists, and the address books, to read again for one the
    // server kept.
    let mut kept_there: Vec<String> = Vec::new();
    let mut books_kept: Vec<String> = Vec::new();
    for t in &pim.deleted {
        // Saved with an address that can't be read safely: it can never be sent, and would
        // stay for good.
        if !readable(&t.href) {
            log::info!("calendars and contacts: a deletion whose address can't be read is dropped");
            out.deleted.push(t.href.clone());
            continue;
        }
        match dav.delete_as(&t.href, &t.etag, t.quiet) {
            Ok(()) => out.deleted.push(t.href.clone()),
            // On a neighbour of the account's servers (an earlier version took a calendar a
            // server named there): it can never be sent either.
            Err(NetError::Refused(why)) => {
                log::warn!("calendars and contacts: a deletion is dropped: {why}");
                out.deleted.push(t.href.clone());
            }
            Err(NetError::No(why)) if let Some(done) = storing::changed_since(dav, out.carddav_home.as_deref(), t, &why)? => {
                if let storing::Changed::Stays { name, book } = done {
                    log::info!("contacts: a deletion is given up, the contact changed on the server meanwhile: {why}");
                    out.warn(Said::KeptThere, &name, "", "");
                    books_kept.push(book);
                }
                out.deleted.push(t.href.clone());
            }
            Err(NetError::No(why)) if tasks::kept_there(dav, t, &why, local)? => {
                log::info!("tasks: a deletion is given up, the task changed on the server meanwhile: {why}");
                out.errors.push("a task deleted here was changed on the server meanwhile: it's kept there".into());
                out.deleted.push(t.href.clone());
                kept_there.push(t.calendar.clone());
            }
            // The account's own problems, not the item's: kept with the item's errors, they'd
            // come back at each sync (a tombstone would stay for good).
            Err(e @ (NetError::Auth(_) | NetError::Untrusted { .. })) => return Err(e),
            Err(e) => out.errors.push(e.to_string()),
        }
    }

    // Whether the calendar server sends meeting messages itself (asked at every sync: it's one
    // short request, and a server's settings change; after the deletions, so a sync that stops
    // there sends nothing more). Not known this time, what was known stays.
    if let Some(home) = out.caldav_home.as_deref().filter(|h| !h.is_empty()) {
        out.auto_schedule = match dav.schedules(home) {
            Ok(b) => Some(b),
            Err(e) if unasked(found_calendars, pim, Kind::Calendars, &e) => {
                out.caldav_home = None;
                None
            }
            Err(e @ NetError::Auth(_)) => return Err(e),
            Err(e) => {
                log::info!("calendars: whether the server sends meeting messages itself isn't known this time: {e}");
                None
            }
        };
    }
    let schedules = out.auto_schedule.unwrap_or(pim.auto_schedule);

    // 2. Changes made here, per item (an event with its changed instances).
    let reread = storing::store_events(dav, me, pim, schedules, now, local, &mut out)?;
    let reread_cards = storing::store_cards(dav, pim, &mut out)?;
    let mut touched = tasks::store_tasks(dav, pim, now, local, &mut out)?;
    touched.lists.extend(kept_there);

    // 3. What the server has.
    let listed = match out.caldav_home.clone() {
        Some(home) => match dav.collections_in(Kind::Calendars, &home, &mut out.errors) {
            Ok(listed) => Some(listed),
            Err(e) if unasked(found_calendars, pim, Kind::Calendars, &e) => {
                out.caldav_home = None;
                None
            }
            Err(e) => return Err(e),
        },
        None => None,
    };
    if let Some(listed) = listed {
        let mut calendars = Vec::new();
        let mut lists = tasks::Lists::new(dav, pim, &touched);
        for c in listed {
            let ctag = c.props.get("getctag").or_else(|| c.props.get("sync-token")).cloned().unwrap_or_default();
            // A list of tasks alone, or a calendar.
            let events_too = tasks::takes(&c, "VEVENT");
            let known = pim.calendars.iter().find(|k| k.id == c.href);
            let info = CalendarInfo {
                id: c.href.clone(),
                name: c.props.get("displayname").cloned().unwrap_or_else(|| if events_too { "Calendar" } else { "Tasks" }.into()),
                color: known.map_or(u8::try_from(calendars.len() % 8).unwrap_or(0), |k| k.color),
                read_only: c.writable == Some(false),
                ctag: ctag.clone(),
                group: String::new(),
                main: false,
                not_own: false,
                sees_private: false,
            };
            let pushed_here = out.pushed_events.iter().any(|e| e.calendar == c.href) || reread.contains(&c.href);
            let same_events = !events_too || (known.is_some_and(|k| k.ctag == ctag) && !pushed_here);
            if !ctag.is_empty() && same_events && lists.same(&c, &ctag) {
                lists.unchanged(&c, &info, &mut out);
                if events_too {
                    out.unchanged_calendars.push(c.href.clone());
                    calendars.push(info);
                }
                continue;
            }
            let mut have = lists.have(&c.href);
            if events_too {
                have.extend(pim.events.iter().filter(|e| e.calendar == c.href).map(|e| (e.href.as_str(), e.etag.as_str())));
            }
            let Some(changed) = dav.changed(Kind::Calendars, (&c.href, &info.name), &have, &mut out.errors)? else {
                // Its version isn't kept: it's asked again whatever it says next time.
                lists.unread(&c, &info, &mut out);
                if events_too {
                    out.unchanged_calendars.push(c.href.clone());
                    calendars.push(CalendarInfo { ctag: String::new(), ..info });
                }
                continue;
            };
            let whole = lists.read(&c, &info, &changed, local, &mut out);
            if !events_too {
                continue;
            }
            // Unchanged: the engine keeps what it has.
            out.kept.extend(changed.kept);
            for (href, etag, data) in changed.read {
                for event in ical::parse_in(&data, local).events {
                    out.events.push(StoredEvent { calendar: c.href.clone(), href: href.clone(), etag: etag.clone(), event, ..Default::default() });
                }
            }
            out.synced_calendars.push(c.href.clone());
            calendars.push(CalendarInfo { ctag: if whole { info.ctag } else { String::new() }, ..info });
        }
        lists.finish(&mut out)?;
        out.calendars = Some(calendars);
    }
    let listed = match out.carddav_home.clone() {
        Some(home) => match dav.collections_in(Kind::Contacts, &home, &mut out.errors) {
            Ok(listed) => Some(listed),
            Err(e) if unasked(found_books, pim, Kind::Contacts, &e) => {
                out.carddav_home = None;
                None
            }
            Err(e) => return Err(e),
        },
        None => None,
    };
    if let Some(listed) = listed {
        let mut books = Vec::new();
        for c in listed {
            let ctag = c.props.get("getctag").or_else(|| c.props.get("sync-token")).cloned().unwrap_or_default();
            let known = pim.books.iter().find(|k| k.id == c.href);
            let info = BookInfo {
                id: c.href.clone(),
                name: c.props.get("displayname").cloned().unwrap_or_else(|| "Contacts".into()),
                read_only: c.writable == Some(false),
                ctag: ctag.clone(),
            };
            // A card whose server's copy won over the change made here: read again whatever its
            // book's and its own versions say, to take the place of the version set aside.
            let pushed_here = out.pushed_cards.iter().any(|x| x.book == c.href)
                || reread_cards.iter().any(|(book, _)| *book == c.href)
                || books_kept.contains(&c.href);
            // Kept by a version that read less of them: listed again, what's missing here read.
            let read_less = pim.cards_read_as < quatrelle_model::pim::CARDS_READ_AS;
            if !ctag.is_empty() && known.is_some_and(|k| k.ctag == ctag) && !pushed_here && !read_less {
                out.unchanged_books.push(c.href.clone());
            } else {
                let have: HashMap<&str, &str> = pim
                    .cards
                    .iter()
                    .filter(|x| x.book == c.href && !reread_cards.iter().any(|(_, at)| *at == x.href))
                    .map(|x| (x.href.as_str(), x.etag.as_str()))
                    .collect();
                let Some(Changed { kept, read, .. }) = dav.changed(Kind::Contacts, (&c.href, &info.name), &have, &mut out.errors)? else {
                    out.unchanged_books.push(c.href.clone());
                    books.push(BookInfo { ctag: String::new(), ..info });
                    continue;
                };
                out.kept.extend(kept);
                for (href, etag, data) in read {
                    for card in vcard::parse(&data) {
                        out.cards.push(StoredCard { book: c.href.clone(), href: href.clone(), etag: etag.clone(), card, dirty: false });
                    }
                }
                out.synced_books.push(c.href.clone());
            }
            books.push(info);
        }
        out.books = Some(books);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Item names are one per uid, short, and safe in an address.
    #[test]
    fn item_names_dont_collide() {
        assert_eq!(resource_name("plain-uid_1.2", "ics"), "plain-uid_1.2.ics", "a plain uid is its own name");
        // Issue #401: Quatrelle's own uids (`…@quatrelle`) too, as Zimbra has it: it sends any
        // other name away (302, to the uid's own) and an item made here never reached it.
        let ours = "77b039e448c87230-1796389125001@quatrelle";
        assert_eq!(resource_name(ours, "ics"), format!("{ours}.ics"));
        let odd = resource_name("a/b c@x", "ics");
        assert!(odd.starts_with("a-b-c@x~") && odd.ends_with(".ics"), "{odd}");
        assert_ne!(resource_name("a/b", "ics"), resource_name("a b", "ics"), "changed characters don't collide");
        assert_ne!(resource_name("a-b", "ics"), resource_name("a b", "ics"));
        let long = "z".repeat(200);
        let (one, two) = (resource_name(&format!("{long}1"), "ics"), resource_name(&format!("{long}2"), "ics"));
        assert_ne!(one, two, "long uids alike at the start don't collide");
        assert_ne!(resource_name(&"y".repeat(101), "ics"), resource_name(&"y".repeat(102), "ics"));
        assert_eq!(one, resource_name(&format!("{long}1"), "ics"), "stable");
        for uid in ["", "é", "../..", "a\r\nb", &"€".repeat(500), &long] {
            let n = resource_name(uid, "vcf");
            assert!(n.len() <= NAME_KEEP + 21 && n.chars().all(|c| c.is_ascii_alphanumeric() || "-_.~@".contains(c)), "{uid:?}: {n}");
        }
    }
}
