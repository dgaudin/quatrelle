// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tasks on a CalDAV server (`VTODO` items): those changed here stored one at a time, then the
//! lists that hold tasks read with the calendars (`reading`), and the lists made, renamed or
//! deleted here (`lists`).
//!
//! A change goes into the server's item as it is now: read first, the fields changed here put in
//! their lines' place, every other line sent back as it came, on condition nothing changed since
//! (`If-Match`). A field changed there too since it was read here keeps the server's value, and
//! the version here is set aside; so is a change the server refuses. An answer lost makes nothing
//! twice: a new task is stored under its uid's name only where nothing is, and one found there
//! already is that task; a change already there isn't sent again.
//!
//! Tasks go to the server only from a list of the server's: those kept on this computer (the
//! account's own list, and the lists made here) are never sent, whatever they say.

mod lists;
mod reading;

use std::collections::HashSet;

use quatrelle_model::ical;
use quatrelle_model::pim::tasks::repeat::is_occurrence_uid;
use quatrelle_model::pim::tasks::{
    CH_ALL, CH_CATEGORIES, CH_DUE, CH_NOTES, CH_REMINDER, CH_REPEAT, CH_START, CH_STATUS, CH_SUBJECT, changed_fields, take_fields,
};
use quatrelle_model::pim::{DavSync, Pim, StoredTask, Task, Tombstone, is_dav_task_list};
use quatrelle_model::zone::Zone;

use super::syncing::resource_name;
use super::{Dav, Item, Kind, Stored};
use crate::{NetError, Result};
pub(super) use lists::list_changes;
pub(super) use reading::Lists;

/// How a task's item is stored.
const TODO_DATA: &str = "text/calendar; charset=utf-8; component=VTODO";

/// How many times a change crossing another's is put in the server's item again in one sync.
const TRIES: usize = 3;

/// Said of an address where something else is.
const TAKEN: &str = "the server has another item under its name";

/// Whether a collection takes a kind of item: one that doesn't say takes them all (RFC 4791
/// §5.2.3).
pub(super) fn takes(c: &Item, comp: &str) -> bool {
    c.comps.is_empty() || c.comps.iter().any(|k| k == comp)
}

/// What the changes sent leave to read again whatever its version says: the lists, and the items.
#[derive(Default)]
pub(super) struct Touched {
    pub lists: HashSet<String>,
    pub items: HashSet<String>,
}

/// What became of a task sent.
enum Done {
    /// On the server, at this address and version (none said: read again).
    There { href: String, etag: String },
    /// The same with some of the fields changed here, the server's kept for the others.
    Merged { href: String },
    /// Gone from the server meanwhile.
    Gone,
    /// Refused for that task alone: the server's copy stays, said why.
    Refused(String),
    /// Not settled this time: tried again next time.
    Later(String),
}

/// The list a task's item is in on the server: where it was before a move made here not there yet.
fn list_there<'a>(pim: &'a Pim, t: &'a StoredTask) -> &'a str {
    pim.task_moves.get(&t.href).map_or(t.list.as_str(), String::as_str)
}

/// Where a new item for `t` goes in `list`.
fn place_in(list: &str, t: &Task) -> String {
    format!("{}/{}", list.trim_end_matches('/'), resource_name(&t.uid, "ics"))
}

/// Whether the item `data` is this task: its uid, or its address when another of the account's
/// tasks has the uid (the task is then known by its address).
fn is_it(data: &str, t: &StoredTask) -> bool {
    ical::task_uid_in(data).is_some_and(|uid| uid == ical::stored_uid(&t.task.uid) || t.task.uid == t.href)
}

/// The tasks changed here or moved to another of the server's lists, stored one at a time, what
/// became of them in `out`.
pub(super) fn store_tasks(dav: &Dav, pim: &Pim, now: i64, local: Zone, out: &mut DavSync) -> Result<Touched> {
    let mut touched = Touched::default();
    if out.caldav_home.as_deref().is_none_or(str::is_empty) {
        return Ok(touched);
    }
    for t in pim.tasks.iter().filter(|t| is_dav_task_list(&t.list)) {
        let from = list_there(pim, t);
        if !t.dirty && (t.href.is_empty() || from == t.list) {
            continue;
        }
        let done = match store_one(dav, t, from, now, local) {
            Ok(done) => done,
            Err(e @ (NetError::Auth(_) | NetError::Untrusted { .. })) => return Err(e),
            Err(e) => Done::Later(e.to_string()),
        };
        let mut stored = |href: String, etag: String, touched: &mut Touched| {
            touched.items.insert(href.clone());
            out.pushed_tasks.push(StoredTask { href, etag, dirty: false, changed: 0, was: None, ..t.clone() });
        };
        touched.lists.extend([t.list.clone(), from.to_string()]);
        match done {
            Done::There { href, etag } => stored(href, etag, &mut touched),
            Done::Merged { href } => {
                stored(href, String::new(), &mut touched);
                out.tasks_set_aside.push(t.task.uid.clone());
            }
            Done::Gone => out.gone_tasks.push(t.href.clone()),
            Done::Refused(why) => {
                out.errors.push(format!("{}: the server refused the change ({why})", t.task.subject));
                touched.items.insert(t.href.clone());
                out.tasks_set_aside.push(t.task.uid.clone());
            }
            Done::Later(why) => out.errors.push(format!("{}: {why}", t.task.subject)),
        }
    }
    Ok(touched)
}

/// One task stored: made, changed, or moved from the list `from`.
fn store_one(dav: &Dav, t: &StoredTask, from: &str, now: i64, local: Zone) -> Result<Done> {
    if t.href.is_empty() {
        return create(dav, t, &ical::new_task(&t.task, now, local), now, local);
    }
    let moving = from != t.list;
    for _ in 0..TRIES {
        let Some((etag, data)) = dav.item(from, &t.href)? else {
            // Moved by an earlier sync whose answer was lost: it's where it was going.
            if moving
                && let Some((etag, data)) = dav.item(&t.list, &place_in(&t.list, &t.task))?
                && is_it(&data, t)
            {
                return Ok(Done::There { href: place_in(&t.list, &t.task), etag });
            }
            return Ok(Done::Gone);
        };
        let Some(theirs) = ical::read_task(&data, local).filter(|_| is_it(&data, t)) else {
            return Ok(Done::Later("its item on the server can't be read as that task".into()));
        };
        let (bits, conflict) = to_send(t, &theirs.task);
        let mut merged = theirs.task;
        take_fields(&mut merged, &t.task, bits);
        let sent = if bits == 0 { Some(data) } else { ical::patch_task(&data, &merged, bits, now, local) };
        let Some(sent) = sent else { return Ok(Done::Later("its item on the server is too long to change".into())) };
        let ended = |href: String, etag: String| if conflict { Done::Merged { href } } else { Done::There { href, etag } };
        if moving {
            let made = create(dav, t, &sent, now, local)?;
            let Done::There { href, etag: new } = made else { return Ok(made) };
            // Made there: the item where it was goes, unless it changed again meanwhile.
            return Ok(match dav.delete(&t.href, &etag) {
                Ok(()) => ended(href, new),
                Err(e @ (NetError::Auth(_) | NetError::Untrusted { .. })) => return Err(e),
                Err(e) => Done::Later(e.to_string()),
            });
        }
        if bits == 0 {
            return Ok(ended(t.href.clone(), etag));
        }
        match dav.store(&t.href, TODO_DATA, &sent, Some(&etag))? {
            Stored::Yes(new) => return Ok(ended(t.href.clone(), new)),
            // Changed between the two: read and put in again.
            Stored::Changed => {}
            Stored::Refused(why) => return Ok(Done::Refused(why)),
        }
    }
    Ok(Done::Later("it keeps changing on the server".into()))
}

/// The fields of `t` to put in the server's copy `theirs`, and whether another it changed was
/// changed there too, otherwise: that one stays the server's.
fn to_send(t: &StoredTask, theirs: &Task) -> (u32, bool) {
    // What the read here cut never goes back.
    let cut = [(t.cut.notes, CH_NOTES), (t.cut.categories, CH_CATEGORIES), (t.cut.unreadable, CH_SUBJECT)];
    let changed = cut.iter().filter(|(cut, _)| *cut).fold(t.changed, |c, (_, bit)| c & !bit) & changed_fields(&t.task, theirs);
    let mut crossed = t.was.as_deref().map_or(0, |was| changed & changed_fields(was, theirs));
    // A start after the day due, each changed on one side: the server's days stay.
    let mut both = theirs.clone();
    take_fields(&mut both, &t.task, changed & !crossed);
    if both.start.zip(both.due).is_some_and(|(s, d)| s > d) {
        crossed |= changed & (CH_START | CH_DUE);
    }
    // One occurrence done or moved on is one change: half of it would name a day never due.
    const OCCURRENCE: u32 = CH_START | CH_DUE | CH_STATUS | CH_REMINDER | CH_REPEAT;
    if crossed & OCCURRENCE != 0 && (theirs.repeats() || t.was.as_deref().is_some_and(Task::repeats)) {
        crossed |= changed & OCCURRENCE;
    }
    (changed & !crossed, crossed != 0)
}

/// A task made in its list on the server as `data`, under its uid's name, only where nothing is.
fn create(dav: &Dav, t: &StoredTask, data: &str, now: i64, local: Zone) -> Result<Done> {
    let url = place_in(&t.list, &t.task);
    match dav.store(&url, TODO_DATA, data, None)? {
        Stored::Yes(etag) => return Ok(Done::There { href: url, etag }),
        Stored::Refused(why) => return Ok(Done::Later(format!("not allowed ({why})"))),
        Stored::Changed => {}
    }
    // There already: made by an earlier sync whose answer was lost, or (an occurrence done) by
    // another device.
    let Some((etag, there)) = dav.item(&t.list, &url)? else { return Ok(Done::Later(TAKEN.into())) };
    let Some(theirs) = ical::read_task(&there, local).filter(|_| ical::task_uid_in(&there) == ical::task_uid_in(data)) else {
        return Ok(Done::Later(TAKEN.into()));
    };
    let mine = ical::read_task(data, local).map(|r| r.task).unwrap_or_default();
    let bits = changed_fields(&mine, &theirs.task) & CH_ALL;
    if bits == 0 || is_occurrence_uid(&t.task.uid) {
        return Ok(Done::There { href: url, etag });
    }
    let mut merged = theirs.task;
    take_fields(&mut merged, &mine, bits);
    let Some(sent) = ical::patch_task(&there, &merged, bits, now, local) else { return Ok(Done::Later(TAKEN.into())) };
    Ok(match dav.store(&url, TODO_DATA, &sent, Some(&etag))? {
        Stored::Yes(etag) => Done::There { href: url, etag },
        Stored::Changed => Done::Later("it keeps changing on the server".into()),
        Stored::Refused(why) => Done::Later(format!("not allowed ({why})")),
    })
}

/// Whether the task of a deletion the server didn't do (`why`) is still there and to be kept: it
/// changed there since it was read, or the server won't let it go.
pub(super) fn kept_there(dav: &Dav, t: &Tombstone, why: &str, local: Zone) -> Result<bool> {
    if !is_dav_task_list(&t.calendar) {
        return Ok(false);
    }
    match dav.item(&t.calendar, &t.href) {
        Ok(Some((etag, data))) => {
            let task = ical::read_task(&data, local).is_some() && ical::parse_in(&data, local).events.is_empty();
            Ok(task && (etag != t.etag || why.contains("HTTP 403")))
        }
        Err(e @ (NetError::Auth(_) | NetError::Untrusted { .. })) => Err(e),
        Ok(None) | Err(_) => Ok(false),
    }
}

impl Dav {
    /// An item as it is on the server now, its version and its text; `None`: it isn't there (404,
    /// 410), which the server says of it alone.
    fn item(&self, collection: &str, href: &str) -> Result<Option<(String, String)>> {
        match self.multiget(Kind::Calendars, collection, &[href.to_string()]) {
            Ok(got) => {
                if let Some((_, etag, data)) = got.into_iter().find(|(h, tag, _)| h == href && !tag.is_empty()) {
                    return Ok(Some((etag, data)));
                }
            }
            Err(NetError::No(_) | NetError::Protocol(_)) => {}
            Err(e) => return Err(e),
        }
        // A reading that leaves it out isn't one that says it's gone.
        let (resp, _) = self.answered("GET", href, None, "", &[])?;
        match resp.status {
            404 | 410 => Ok(None),
            200 => {
                // A version made weak on the way (an answer compressed): `If-Match` takes none (RFC
                // 9110 §13.1.1), and the strong one it was is checked by the server all the same.
                let etag = resp.header("ETag").unwrap_or_default().trim();
                let etag = etag.strip_prefix("W/").unwrap_or(etag).to_string();
                if etag.is_empty() {
                    return Err(NetError::No("the server gives its item no version".into()));
                }
                Ok(Some((etag, String::from_utf8_lossy(&resp.body).into_owned())))
            }
            s => Err(NetError::No(format!("the server didn't give its item (HTTP {s})"))),
        }
    }
}
