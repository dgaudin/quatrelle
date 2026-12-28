// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The appointments changed here, stored on the server one item at a time (an event with its
//! changed occurrences), and what each answer leaves: stored; merged with an answer crossing it
//! there; found there already (the answer to an earlier store lost); set aside, the server's copy
//! kept (changed there in a way that can't go with the change made here, or refused for that
//! item alone), as Outlook's Cached Exchange Mode keeps the server's; or tried again next time.
//! The contacts the same way (`cards`).

mod cards;

use quatrelle_model::ical::{self, CalEvent};
use quatrelle_model::pim::notices::warnings::Said;
use quatrelle_model::pim::{DavSync, LOCAL, Pim, RefusedChange, StoredEvent};
use quatrelle_model::zone::Zone;

use super::crossing::{self, Again, MOST_EVENTS};
use super::scheduling::{Me, Role, given_answer, kept_quiet, unanswered};
use super::syncing::{in_home, resource_name};
use super::{CALDAV, DAV, Dav, Stored, multistatus, xml_escape};
use crate::{NetError, Result};
pub(super) use cards::{Changed, changed_since, store_cards};

/// The most items of a search by UID looked at.
const FOUND_MAX: usize = 16;

impl Dav {
    /// The item holding the meeting `uid` in `calendar`, found by its UID (a `calendar-query`,
    /// RFC 4791 §7.8): its address, version and events. The answer is hostile: only an item in
    /// that calendar holding that meeting alone, with a version, is taken, among the first
    /// [`FOUND_MAX`].
    pub(super) fn find_uid(&self, calendar: &str, uid: &str, local: Zone) -> Result<Option<(String, String, Vec<CalEvent>)>> {
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><c:calendar-query xmlns:d=\"{DAV}\" xmlns:c=\"{CALDAV}\"><d:prop><d:getetag/><c:calendar-data/></d:prop><c:filter><c:comp-filter name=\"VCALENDAR\"><c:comp-filter name=\"VEVENT\"><c:prop-filter name=\"UID\"><c:text-match collation=\"i;octet\">{}</c:text-match></c:prop-filter></c:comp-filter></c:comp-filter></c:filter></c:calendar-query>",
            xml_escape(uid)
        );
        let (resp, at) = self.request("REPORT", calendar, Some("1"), &body, &[])?;
        if resp.status != 207 {
            return Err(NetError::No(format!("REPORT answered HTTP {}", resp.status)));
        }
        let wanted = ical::stored_uid(uid);
        for i in multistatus(&String::from_utf8_lossy(&resp.body)).into_iter().take(FOUND_MAX) {
            let (Some(data), Some(etag)) = (i.props.get("calendar-data"), i.props.get("getetag").filter(|t| !t.is_empty())) else { continue };
            let Ok(href) = self.absolute(&at, &i.href) else { continue };
            if !in_home(&href, calendar) {
                continue;
            }
            let events = ical::parse_in(data, local).events;
            if !events.is_empty() && events.len() <= MOST_EVENTS && events.iter().all(|e| ical::stored_uid(&e.uid) == wanted) {
                return Ok(Some((href, etag.clone(), events)));
            }
        }
        Ok(None)
    }
}

/// The appointments changed here stored, per item (a sync's second step), what became of them
/// in `out`. Returns the calendars whose item was set aside, to read again whatever their version
/// says: the server's copy comes back in its place.
pub(super) fn store_events(dav: &Dav, me: Me<'_>, pim: &Pim, schedules: bool, now: i64, local: Zone, out: &mut DavSync) -> Result<Vec<String>> {
    let mut reread: Vec<String> = Vec::new();
    let mut uids: Vec<&str> = pim.events.iter().filter(|e| e.dirty && e.calendar != LOCAL).map(|e| e.event.uid.as_str()).collect();
    uids.sort_unstable();
    uids.dedup();
    for uid in uids {
        let parts: Vec<&StoredEvent> = pim.events.iter().filter(|e| e.event.uid == uid).collect();
        let Some(master) = parts.iter().find(|e| e.event.recurrence_id.is_none()).or_else(|| parts.first()) else { continue };
        let mut url = if master.href.is_empty() {
            format!("{}/{}", master.calendar.trim_end_matches('/'), resource_name(uid, "ics"))
        } else {
            master.href.clone()
        };
        let mut etag = (!master.href.is_empty()).then(|| master.etag.clone());
        // Who sends this meeting's invitations or answers (see `scheduling`). A guest's own copy
        // not answered yet (an invitation from elsewhere, put in the calendar as it came) waits
        // here for the answer: a server that schedules may answer the organizer itself for any
        // answer changed in a copy it has, whatever `SCHEDULE-AGENT` says, though for none stored
        // new with it. Stored new with the answer, the copy needs no change for it.
        // One answered without telling its organizer stays the guest's own, the server's copy too.
        let quiet = kept_quiet(&parts);
        let mut role = Role::of(me, pim, &parts, schedules);
        let mut events: Vec<CalEvent> = parts.iter().map(|e| role.prepare(&e.event)).collect();
        if role == Role::GuestCopy && master.href.is_empty() {
            let Some(given) = given_answer(me, pim, &parts) else { continue };
            // The server put the meeting in the calendar meanwhile (a colleague's on it, its
            // invitation come before the sync that brings it): answered over that copy, as it is,
            // the server's to take to the organizer. A second item with its UID would be refused
            // (Nextcloud), or kept beside it.
            match dav.find_uid(&master.calendar, uid, local) {
                Ok(Some((href, tag, theirs))) => {
                    url = href;
                    etag = Some(tag);
                    events = answered_over(me, &parts, &theirs, &given);
                    if quiet {
                        events = events.iter().map(|e| role.prepare(e)).collect();
                    } else {
                        out.servers_copies.push(uid.to_string());
                        role = Role::AsItIs;
                    }
                }
                Ok(None) => {}
                Err(e @ (NetError::Auth(_) | NetError::Untrusted { .. })) => return Err(e),
                // Not found for want of a search: stored as new, as before (a server that has it
                // refuses the second, said).
                Err(e) => log::info!("calendar: a meeting couldn't be looked for by its UID ({e}); stored as new"),
            }
        }
        let data = ical::write_for_server(&events, now);
        let set_aside = |out: &mut DavSync, reread: &mut Vec<String>| {
            let these = parts.iter().map(|p| RefusedChange::of(p));
            out.refused_changes.extend(these.clone());
            out.set_aside.extend(these);
            if !reread.contains(&master.calendar) {
                reread.push(master.calendar.clone());
            }
        };
        // Stored as `tag`: each part as the engine keeps it (the copy it was made from, so a
        // change made meanwhile still goes), saying whether the copy there leaves its messages
        // to Quatrelle.
        let stored = |out: &mut DavSync, at: &str, tag: &str| {
            for (p, sent) in parts.iter().zip(&events) {
                let event = CalEvent { client_scheduled: sent.client_scheduled, ..p.event.clone() };
                out.pushed_events.push(StoredEvent { href: at.to_string(), etag: tag.to_string(), dirty: false, event, ..(*p).clone() });
            }
        };
        match dav.store_as(&url, "text/calendar; charset=utf-8", &data, etag.as_deref(), quiet) {
            Ok(Stored::Yes(new)) => stored(out, &url, &new),
            // Changed on the server since it was read (see `crossing`).
            Ok(Stored::Changed) => match crossing::store_again(dav, me, pim, &parts, &url, role, now, local) {
                // Stored with the answers of both: the server's copy, read again below, takes the
                // user's place. Its version stays the one the user's copy was made from: a change
                // made meanwhile, still to go, is refused once more and merged again, rather than
                // stored over the answers the server had.
                Ok(Again::Merged) => stored(out, &url, etag.as_deref().unwrap_or_default()),
                Ok(Again::There(tag)) => stored(out, &url, &tag),
                Ok(Again::Gone) => out.gone_events.push(master.href.clone()),
                Ok(Again::ServerWins) => set_aside(out, &mut reread),
                Ok(Again::Later(why)) => out.warn(Said::Failed, &master.event.summary, "", &why),
                Err(e @ (NetError::Auth(_) | NetError::Untrusted { .. })) => return Err(e),
                Err(e) => out.warn(Said::Failed, &master.event.summary, "", &e.to_string()),
            },
            // Refused for that item alone (a condition of the server's): the server's copy wins.
            Ok(Stored::Refused(why)) => {
                out.warn(Said::Refused, &master.event.summary, "", &why);
                set_aside(out, &mut reread);
            }
            Err(e @ (NetError::Auth(_) | NetError::Untrusted { .. })) => return Err(e),
            Err(e) => out.warn(Said::Failed, &master.event.summary, "", &e.to_string()),
        }
    }
    Ok(reread)
}

/// The server's copy of a meeting (`theirs`) with the user's answer `given` here (`parts`): on
/// the user's own addresses or, the invitation sent to another of theirs (another account's), on
/// the guest whose answer the copy here gives; the time shown as the copy here shows it.
fn answered_over(me: Me<'_>, parts: &[&StoredEvent], theirs: &[CalEvent], given: &str) -> Vec<CalEvent> {
    let master = parts.iter().find(|e| e.event.recurrence_id.is_none()).or_else(|| parts.first());
    theirs
        .iter()
        .map(|t| {
            let mut e = t.clone();
            let here = parts.iter().find(|p| p.event.recurrence_id == t.recurrence_id).or(master);
            let mine = e.attendees.iter().any(|a| me.is(&a.email));
            let answered_here: Vec<String> = here
                .map(|h| {
                    h.event
                        .attendees
                        .iter()
                        .filter(|a| !unanswered(&a.partstat) && a.partstat.trim().eq_ignore_ascii_case(given))
                        .map(|a| crossing::address(&a.email))
                        .collect()
                })
                .unwrap_or_default();
            let to_answer = |a: &ical::Attendee| {
                if mine { me.is(&a.email) } else { unanswered(&a.partstat) && answered_here.contains(&crossing::address(&a.email)) }
            };
            for a in e.attendees.iter_mut().filter(|a| to_answer(a)) {
                a.partstat = given.to_string();
                a.rsvp = false;
            }
            match here {
                Some(h) => e.show_as = h.event.show_as,
                None => ical::show_as_answered(&mut e, given),
            }
            e
        })
        .collect()
}
