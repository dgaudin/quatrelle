// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A calendar server that schedules meetings itself (RFC 6638), and one that doesn't: Quatrelle
//! tells the first to leave the user's meetings to Quatrelle, and marks a guest's copy it puts
//! there, once answered.

use quatrelle_model::ical::{self, Attendee, CalEvent};
use quatrelle_model::pim::{DavSync, Notice, Pim, StoredEvent};
use quatrelle_model::zone::Zone;

use super::*;
use crate::NetError;
use crate::dav::{Dav, sync};

/// An item as a server that schedules reads it to know whom to mail, from its lines as written.
#[derive(Default)]
struct Raw {
    uid: Option<String>,
    /// The organizer's address, and whether it says Quatrelle sends the meeting's messages.
    organizer: Option<String>,
    organizer_client: bool,
    /// The guests (the user aside) the server would mail itself: those not said to be left to
    /// Quatrelle.
    guests_to_server: Vec<String>,
    /// The user's own answer, when they're a guest.
    my_answer: Option<String>,
}

fn raw(data: &str) -> Raw {
    let mut r = Raw::default();
    for line in data.replace("\r\n ", "").lines() {
        let Some((head, value)) = line.split_once(':') else { continue };
        let upper = head.to_ascii_uppercase();
        let client = upper.contains(";SCHEDULE-AGENT=CLIENT");
        let who = value.trim().trim_start_matches("mailto:").to_ascii_lowercase();
        match upper.split(';').next().unwrap_or("") {
            "UID" if r.uid.is_none() => r.uid = Some(value.trim().to_string()),
            "ORGANIZER" if r.organizer.is_none() => {
                r.organizer = Some(who);
                r.organizer_client = client;
            }
            "ATTENDEE" if who == USER => {
                r.my_answer = upper.split(';').find_map(|p| p.strip_prefix("PARTSTAT=")).map(str::to_string);
            }
            "ATTENDEE" if !client => r.guests_to_server.push(who),
            _ => {}
        }
    }
    r
}

/// What a server that schedules would mail itself as an item is stored over `before` (RFC 6638
/// §3.2): the user's meeting to each guest not left to Quatrelle (`SCHEDULE-AGENT=CLIENT`), and a
/// cancellation to each guest it mailed before that it no longer does (gone, or now left to
/// Quatrelle: SabreDAV calls the meeting off for them); the user's answer changed in a guest's
/// copy it had, unless the organizer is left to Quatrelle. For a guest's copy stored new it
/// answers nothing, nor when asked to tell nothing (`quiet`: `Schedule-Reply: F`).
pub(super) fn would_mail(before: Option<&str>, after: &str, quiet: bool) -> Vec<String> {
    let now = raw(after);
    let Some(uid) = now.uid.clone() else { return Vec::new() };
    match (now.organizer.as_deref(), before) {
        (Some(USER), before) => {
            let was = before.map(raw).filter(|b| b.organizer.as_deref() == Some(USER)).map(|b| b.guests_to_server).unwrap_or_default();
            let mut mail = Vec::new();
            if !now.guests_to_server.is_empty() {
                mail.push(format!("REQUEST {uid}"));
            }
            if was.iter().any(|g| !now.guests_to_server.contains(g)) {
                mail.push(format!("CANCEL {uid}"));
            }
            mail
        }
        (Some(_), Some(before)) if !quiet && !now.organizer_client && now.my_answer != raw(before).my_answer => vec![format!("REPLY {uid}")],
        _ => Vec::new(),
    }
}

/// What a server that schedules would mail itself as an item is deleted: the user's meeting
/// called off, to each guest not left to Quatrelle; a guest's copy it answers for, declined,
/// unless asked to tell nothing (`quiet`: `Schedule-Reply: F`).
pub(super) fn would_cancel(old: &str, quiet: bool) -> Vec<String> {
    let was = raw(old);
    match (was.uid, was.organizer.as_deref()) {
        (Some(uid), Some(USER)) if !was.guests_to_server.is_empty() => vec![format!("CANCEL {uid}")],
        (Some(uid), Some(o)) if o != USER && !quiet && !was.organizer_client && was.my_answer.is_some() => vec![format!("REPLY {uid}")],
        _ => Vec::new(),
    }
}

/// A session for the fake server's account, trusting the server.
fn session(server: &Server, password: &str) -> Dav {
    let acc = quatrelle_model::AccountConfig { email: USER.into(), ..Default::default() };
    Dav::new(USER, password, quatrelle_model::addr::trust::Trust::of(&acc, &[&server.base]))
}

fn person(email: &str, partstat: &str) -> Attendee {
    Attendee { email: email.into(), partstat: partstat.into(), ..Default::default() }
}

/// A meeting `organizer` holds with the user and a guest elsewhere.
fn meeting(uid: &str, organizer: &str, answer: &str) -> CalEvent {
    CalEvent {
        uid: uid.into(),
        summary: "Planning".into(),
        start: 1_800_000_000,
        end: 1_800_003_600,
        organizer: Some(person(organizer, "ACCEPTED")),
        attendees: vec![person(USER, answer), person("guest@elsewhere.example", "NEEDS-ACTION")],
        ..Default::default()
    }
}

/// What the engine keeps of an account on the fake server, and its calendar's id.
fn pim_at(server: &Server) -> (Pim, String) {
    let mut pim = Pim {
        caldav_home: Some(format!("{}/dav/cal/", server.base)),
        carddav_home: Some(format!("{}/dav/card/", server.base)),
        ..Default::default()
    };
    pim.ensure_defaults();
    (pim, format!("{}{CAL}", server.base))
}

/// The server's item with this uid: its href and data, unfolded.
fn stored(d: &Data, uid: &str) -> (String, String) {
    d.items.iter().find(|(_, (_, v))| v.contains(&format!("UID:{uid}\r\n"))).map(|(h, (_, v))| (h.clone(), v.replace("\r\n ", ""))).expect("stored")
}

/// A sync of the fake server's account.
fn sync_at(server: &Server, pim: &Pim) -> DavSync {
    sync(&session(server, PASSWORD), USER, "imap.example", pim, 100, Zone::UTC).unwrap()
}

/// The appointments set aside by a sync, by UID and occurrence (all in the one calendar here).
fn set_aside(out: &DavSync) -> Vec<(&str, Option<i64>)> {
    out.set_aside.iter().map(|r| (r.uid.as_str(), r.recurrence_id)).collect()
}

/// The `DAV` header of an `OPTIONS` answer says whether the server schedules (each header may
/// list several, comma-separated, any case); the word alone, not one like it, nor another header.
#[test]
fn whether_it_schedules_is_read_from_the_dav_header() {
    let h = |v: &str| vec![("Dav".to_string(), v.to_string())];
    assert!(crate::dav::schedules_in(&h("1, 2, access-control, calendar-access, calendar-schedule, calendar-auto-schedule, calendar-proxy")));
    assert!(crate::dav::schedules_in(&[("DAV".into(), "1, 2".into()), ("dav".into(), "Calendar-Auto-Schedule".into())]));
    assert!(!crate::dav::schedules_in(&h("1, 2, 3, calendar-access, addressbook, extended-mkcol")));
    assert!(!crate::dav::schedules_in(&h("calendar-auto-scheduled")));
    assert!(!crate::dav::schedules_in(&h("")));
    assert!(!crate::dav::schedules_in(&[("X-DAV".into(), "calendar-auto-schedule".into())]));
    assert!(!crate::dav::schedules_in(&[]));
    // A long header (a server's may list dozens): read to its end.
    let long = format!("{}calendar-auto-schedule", "1, ".repeat(20_000));
    assert!(crate::dav::schedules_in(&h(&long)));

    // Asked of the server at each sync.
    for schedules in [true, false] {
        let server = serve();
        server.data.lock().unwrap().schedules = schedules;
        let (pim, _) = pim_at(&server);
        let out = sync_at(&server, &pim);
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        assert_eq!(out.auto_schedule, Some(schedules));
        let d = server.data.lock().unwrap();
        assert!(d.log.iter().any(|l| l == "OPTIONS /dav/cal/"), "{:?}", d.log);
    }
}

/// An `OPTIONS` answer that says nothing leaves what was known: a redirect (never followed, to
/// the same site or another), a refusal, a server error, a head past the cap, a success without
/// a `DAV` header (not the calendar server's). A refused password stops the sync, as it does for
/// any request.
#[test]
fn an_odd_options_answer_leaves_what_was_known() {
    let server = serve();
    let elsewhere = format!("{}/elsewhere/", server.base.replace("127.0.0.1", "localhost"));
    let giant = format!("{}calendar-auto-schedule", "x, ".repeat(30_000));
    for (status, headers) in [
        ("301 Moved Permanently", vec![("Location".to_string(), format!("{}/elsewhere/", server.base))]),
        ("307 Temporary Redirect", vec![("Location".to_string(), elsewhere.clone())]),
        ("403 Forbidden", vec![("DAV".to_string(), "calendar-auto-schedule".to_string())]),
        ("500 Internal Server Error", vec![]),
        ("200 OK", vec![("DAV".to_string(), giant.clone())]),
        // A proxy in front of the server answering for it (a CORS rule): no `DAV` header at all.
        ("204 No Content", vec![("Access-Control-Allow-Methods".to_string(), "OPTIONS, PROPFIND, PUT".to_string())]),
    ] {
        {
            let mut d = server.data.lock().unwrap();
            d.schedules = true;
            d.options = Some((status.to_string(), headers));
            d.log.clear();
        }
        let (mut pim, cal) = pim_at(&server);
        pim.auto_schedule = true;
        pim.events.push(StoredEvent { calendar: cal, event: meeting(status, USER, "ACCEPTED"), dirty: true, ..Default::default() });
        let out = sync_at(&server, &pim);
        assert_eq!(out.auto_schedule, None, "{status}");
        assert!(out.errors.is_empty(), "{status}: {:?}", out.errors);
        let d = server.data.lock().unwrap();
        assert!(!d.log.iter().any(|l| l.contains("/elsewhere/")), "{status}: {:?}", d.log);
        // What was known holds: the user's meeting still says Quatrelle sends its messages.
        let (_, data) = stored(&d, status);
        assert_eq!(data.lines().filter(|l| l.contains("SCHEDULE-AGENT=CLIENT")).count(), 3, "{status}: {data}");
    }
    server.data.lock().unwrap().options = None;
    let (pim, _) = pim_at(&server);
    let refused = sync(&session(&server, "nope"), USER, "imap.example", &pim, 100, Zone::UTC);
    assert!(matches!(refused, Err(NetError::Auth(_))), "{refused:?}");
}

/// The user's own meeting goes to a server that schedules saying Quatrelle sends its invitations
/// (on the organizer and on every guest); on one that doesn't, nothing is said, though it was
/// read so. An event without guests says nothing either.
#[test]
fn the_users_meeting_tells_a_scheduling_server_to_leave_it() {
    for schedules in [true, false] {
        let server = serve();
        server.data.lock().unwrap().schedules = schedules;
        let (mut pim, cal) = pim_at(&server);
        let new = |e: CalEvent| StoredEvent { calendar: cal.clone(), event: e, dirty: true, ..Default::default() };
        let mut mine = meeting("mine", USER, "ACCEPTED");
        // Said already (read from a server that scheduled): not kept on one that doesn't.
        mine.client_scheduled = true;
        pim.events.push(new(mine));
        pim.events.push(new(CalEvent {
            uid: "dentist".into(),
            summary: "Dentist".into(),
            start: 1_800_000_000,
            end: 1_800_003_600,
            ..Default::default()
        }));
        let out = sync_at(&server, &pim);
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        assert_eq!(out.auto_schedule, Some(schedules));
        let d = server.data.lock().unwrap();
        let (_, data) = stored(&d, "mine");
        let said = data.lines().filter(|l| l.contains("SCHEDULE-AGENT=CLIENT")).count();
        assert_eq!(said, if schedules { 3 } else { 0 }, "{data}");
        assert!(!data.contains(ical::GUEST_COPY), "{data}");
        assert!(!stored(&d, "dentist").1.contains("SCHEDULE-AGENT"));
        // The server would mail the guests of a meeting that doesn't say so; it says so.
        assert!(d.would_mail.is_empty(), "{:?}", d.would_mail);
        // Read back, the event says who schedules it.
        let back = out.events.iter().find(|e| e.event.uid == "mine").expect("read back");
        assert_eq!(back.event.client_scheduled, schedules);
    }
}

/// An invitation from elsewhere put in the calendar here: the server never had the meeting, so
/// the copy is marked as the guest's own, and the server leaves its answers to Quatrelle. A
/// meeting the server put in the calendar itself (a colleague's, read from there) is answered
/// over its copy, as it is: the server takes the answer on.
#[test]
fn a_guests_copy_is_marked_unless_the_server_put_it_there() {
    let server = serve();
    let href = format!("{CAL}colleagues-name.ics");
    let etag = {
        let mut d = server.data.lock().unwrap();
        d.schedules = true;
        d.put(&href, &ical::write(&[meeting("theirs", "ann@studio.example", "NEEDS-ACTION")], None, 0))
    };
    let (mut pim, cal) = pim_at(&server);
    pim.events.push(StoredEvent {
        calendar: cal.clone(),
        event: meeting("from-mail", "zoe@elsewhere.example", "ACCEPTED"),
        dirty: true,
        ..Default::default()
    });
    pim.events.push(StoredEvent {
        calendar: cal.clone(),
        href: format!("{}{href}", server.base),
        etag,
        event: meeting("theirs", "ann@studio.example", "ACCEPTED"),
        dirty: true,
        ..Default::default()
    });
    let out = sync_at(&server, &pim);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let d = server.data.lock().unwrap();
    let (_, data) = stored(&d, "from-mail");
    assert!(data.contains(&format!("{}:TRUE", ical::GUEST_COPY)), "{data}");
    assert!(data.contains("ORGANIZER;PARTSTAT=ACCEPTED;SCHEDULE-AGENT=CLIENT:mailto:zoe@elsewhere.example"), "{data}");
    assert!(data.contains("ATTENDEE;PARTSTAT=ACCEPTED;SCHEDULE-AGENT=CLIENT:mailto:me@studio.example"), "{data}");
    let (at, data) = stored(&d, "theirs");
    assert_eq!(at, href, "over the server's copy");
    assert!(!data.contains("SCHEDULE-AGENT") && !data.contains(ical::GUEST_COPY), "{data}");
    assert!(data.contains("PARTSTAT=ACCEPTED:mailto:me@studio.example"), "{data}");
    // The server takes the colleague's meeting's answer on; it would send nothing for the copy.
    assert_eq!(d.would_mail, ["REPLY theirs"], "{:?}", d.would_mail);
    let back = out.events.iter().find(|e| e.event.uid == "from-mail").expect("read back");
    assert!(ical::is_guest_copy(&back.event) && back.event.client_scheduled);
}

/// A guest's own copy answered again is stored over, still saying Quatrelle answers (known from
/// the list as well as from the mark: an update from the organizer's mail replaces the copy).
/// One not answered yet waits for the answer: some servers answer for any answer changed in a
/// copy they have, whatever it says, and for none stored new with it.
#[test]
fn a_guests_copy_waits_for_the_answer_and_keeps_saying_so() {
    let server = serve();
    server.data.lock().unwrap().schedules = true;
    let (mut pim, cal) = pim_at(&server);
    for (uid, marked) in [("marked", true), ("listed", false)] {
        let mut e = meeting(uid, "zoe@elsewhere.example", "ACCEPTED");
        e.client_scheduled = true;
        ical::mark_guest_copy(&mut e);
        let href = format!("{CAL}{uid}.ics");
        let etag = server.data.lock().unwrap().put(&href, &ical::write_for_server(&[e.clone()], 0));
        let mut now = meeting(uid, "zoe@elsewhere.example", "DECLINED");
        if marked {
            ical::mark_guest_copy(&mut now);
        } else {
            pim.guest_copies.push(uid.into());
        }
        pim.events.push(StoredEvent {
            calendar: cal.clone(),
            href: format!("{}{href}", server.base),
            etag,
            event: now,
            dirty: true,
            ..Default::default()
        });
    }
    pim.events.push(StoredEvent {
        calendar: cal.clone(),
        event: meeting("unanswered", "zoe@elsewhere.example", "NEEDS-ACTION"),
        dirty: true,
        ..Default::default()
    });
    server.data.lock().unwrap().log.clear();
    let out = sync_at(&server, &pim);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let d = server.data.lock().unwrap();
    for uid in ["marked", "listed"] {
        let (_, data) = stored(&d, uid);
        assert!(data.contains("PARTSTAT=DECLINED;SCHEDULE-AGENT=CLIENT:mailto:me@studio.example") && data.contains(ical::GUEST_COPY), "{data}");
    }
    assert!(!d.log.iter().any(|l| l.starts_with("DELETE")), "{:?}", d.log);
    assert!(d.would_mail.is_empty(), "{:?}", d.would_mail);
    assert!(!d.items.values().any(|(_, v)| v.contains("UID:unanswered")), "not stored before it's answered");
    assert!(!out.pushed_events.iter().any(|e| e.event.uid == "unanswered"));
}

/// The answers read back in the event `uid` of a sync.
fn answers_of(out: &DavSync, uid: &str) -> Vec<(String, String)> {
    let back = out.events.iter().find(|e| e.event.uid == uid).expect("read back");
    back.event.attendees.iter().map(|a| (a.email.clone(), a.partstat.clone())).collect()
}

fn has(answers: &[(String, String)], email: &str, partstat: &str) -> bool {
    answers.iter().any(|(e, p)| e == email && p == partstat)
}

/// The organizer's Quatrelle takes a guest's answer in from the mail while the server wrote
/// another guest's in its copy (some servers write a colleague's): the same version, so the
/// server's copy is stored again with the answer taken in, rather than kept without it. Said
/// stored as the copy the engine gave, with the version it was made from: a change made here
/// meanwhile still goes (refused, and merged again). A change made here too that the server's
/// copy can't take in: the server's copy wins, and the change is set aside, never sent again.
#[test]
fn an_answer_taken_in_while_the_server_took_another_keeps_both() {
    let server = serve();
    let base = meeting("m", USER, "ACCEPTED");
    let href = format!("{CAL}m.ics");
    let etag = server.data.lock().unwrap().put(&href, &ical::write(std::slice::from_ref(&base), None, 0));
    let mut theirs = base.clone();
    theirs.attendees.push(person("colleague@studio.example", "ACCEPTED"));
    server.data.lock().unwrap().put(&href, &ical::write(std::slice::from_ref(&theirs), None, 0));
    let (mut pim, cal) = pim_at(&server);
    let mut mine = base.clone();
    mine.attendees.push(person("colleague@studio.example", "NEEDS-ACTION"));
    mine.attendees[1].partstat = "TENTATIVE".into();
    pim.events.push(StoredEvent {
        calendar: cal.clone(),
        href: format!("{}{href}", server.base),
        etag,
        event: mine,
        dirty: true,
        ..Default::default()
    });
    let out = sync_at(&server, &pim);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let answers = answers_of(&out, "m");
    assert!(has(&answers, "guest@elsewhere.example", "TENTATIVE") && has(&answers, "colleague@studio.example", "ACCEPTED"), "{answers:?}");
    // The change taken in, the engine reads the server's copy in place of the user's: the copy
    // it gave, at the version it was made from.
    assert!(out.refused_changes.is_empty() && out.set_aside.is_empty());
    let given = &out.pushed_events;
    assert!(given.len() == 1 && given[0].etag == pim.events[0].etag && given[0].event == pim.events[0].event, "{given:?}");

    // Changed here too (its title, the same version): the server's kept, and that said.
    let mut renamed = pim.clone();
    let current = server.data.lock().unwrap().items[&href].0.clone();
    server.data.lock().unwrap().put(&href, &ical::write(std::slice::from_ref(&theirs), None, 0));
    renamed.events[0].etag = current;
    renamed.events[0].event.summary = "Planning (renamed)".into();
    server.data.lock().unwrap().log.clear();
    let out = sync_at(&server, &renamed);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(out.set_aside, [quatrelle_model::pim::RefusedChange::of(&renamed.events[0])]);
    assert_eq!((out.set_aside[0].uid.as_str(), out.set_aside[0].recurrence_id), ("m", None));
    assert_eq!(out.refused_changes, out.set_aside);
    let d = server.data.lock().unwrap();
    assert!(!d.items[&href].1.contains("renamed"));
    // Sent once, read again, never stored over.
    assert_eq!(d.log.iter().filter(|l| l.starts_with("PUT")).count(), 1, "{:?}", d.log);
}

/// A server that changes its copy again and again (or refuses each version): the copy merged
/// is stored once, refused, and the server's copy wins; nothing more is tried, then or later.
#[test]
fn a_crossing_is_tried_again_once() {
    let server = serve();
    let base = meeting("m", USER, "ACCEPTED");
    let href = format!("{CAL}m.ics");
    let etag = server.data.lock().unwrap().put(&href, &ical::write(std::slice::from_ref(&base), None, 0));
    let mut theirs = base.clone();
    theirs.attendees.push(person("colleague@studio.example", "ACCEPTED"));
    server.data.lock().unwrap().put(&href, &ical::write(std::slice::from_ref(&theirs), None, 0));
    let (mut pim, cal) = pim_at(&server);
    let mut mine = base.clone();
    mine.attendees[1].partstat = "TENTATIVE".into();
    pim.events.push(StoredEvent {
        calendar: cal.clone(),
        href: format!("{}{href}", server.base),
        etag,
        event: mine,
        dirty: true,
        ..Default::default()
    });
    server.data.lock().unwrap().refuse_puts = true;
    let out = sync_at(&server, &pim);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(set_aside(&out), [("m", None)]);
    let d = server.data.lock().unwrap();
    // The change, then the copy merged: no more.
    assert_eq!(d.log.iter().filter(|l| l.starts_with("PUT")).count(), 2, "{:?}", d.log);
}

/// The same crossing, with an answer the organizer's Quatrelle had read before, changed on the
/// server since (the colleague declined there): the newer answer stays, and the one taken in
/// here is added. Storing the user's copy's answers over the server's would put the colleague
/// back to "accepted", in the organizer's calendar and, through the server, in their own.
#[test]
fn an_answer_changed_on_the_server_isnt_put_back() {
    let server = serve();
    let mut base = meeting("m", USER, "ACCEPTED");
    base.attendees.push(person("colleague@studio.example", "ACCEPTED"));
    let href = format!("{CAL}m.ics");
    let etag = server.data.lock().unwrap().put(&href, &ical::write(std::slice::from_ref(&base), None, 0));
    let mut theirs = base.clone();
    theirs.attendees[2].partstat = "DECLINED".into();
    server.data.lock().unwrap().put(&href, &ical::write(std::slice::from_ref(&theirs), None, 0));
    let (mut pim, cal) = pim_at(&server);
    let mut mine = base.clone();
    mine.attendees[1].partstat = "TENTATIVE".into();
    pim.events.push(StoredEvent {
        calendar: cal.clone(),
        href: format!("{}{href}", server.base),
        etag,
        event: mine,
        dirty: true,
        ..Default::default()
    });
    let out = sync_at(&server, &pim);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let answers = answers_of(&out, "m");
    assert!(has(&answers, "guest@elsewhere.example", "TENTATIVE") && has(&answers, "colleague@studio.example", "DECLINED"), "{answers:?}");
}

/// A guest's answer given here to a meeting the server put in the calendar, while the server
/// wrote another guest's answer in the user's copy (the same version): stored over the server's
/// copy, with both, and the server takes it to the organizer. Kept as the server's, it was lost,
/// and the server, left to take it to the organizer, never had it. An answer only kept from
/// before (the server asking again) leaves the server's copy alone.
#[test]
fn a_guests_answer_crossing_another_guests_is_stored() {
    let server = serve();
    server.data.lock().unwrap().schedules = true;
    let href = format!("{CAL}theirs.ics");
    let base = meeting("theirs", "ann@studio.example", "ACCEPTED");
    let etag = server.data.lock().unwrap().put(&href, &ical::write(std::slice::from_ref(&base), None, 0));
    let mut moved_on = base.clone();
    moved_on.attendees[1].partstat = "TENTATIVE".into();
    server.data.lock().unwrap().put(&href, &ical::write(std::slice::from_ref(&moved_on), None, 0));
    let (mut pim, cal) = pim_at(&server);
    // Shown as tentative before (an earlier answer), which the server's copy dropped.
    let mut mine = base.clone();
    ical::show_as_answered(&mut mine, "TENTATIVE");
    mine.attendees[0].partstat = "DECLINED".into();
    ical::show_as_answered(&mut mine, "DECLINED");
    pim.events.push(StoredEvent {
        calendar: cal.clone(),
        href: format!("{}{href}", server.base),
        etag,
        event: mine.clone(),
        dirty: true,
        ..Default::default()
    });
    pim.notices.push(Notice { uid: "theirs".into(), method: "REPLY".into(), answer: "DECLINED".into(), event: mine, ..Default::default() });
    // Without the answer given here (only one kept from before), the server's copy stays.
    let mut unasked = pim.clone();
    unasked.notices.clear();
    let out = sync_at(&server, &unasked);
    assert_eq!(set_aside(&out), [("theirs", None)], "{:?}", out.errors);
    assert!(stored(&server.data.lock().unwrap(), "theirs").1.contains("PARTSTAT=ACCEPTED:mailto:me@studio.example"));

    let out = sync_at(&server, &pim);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let d = server.data.lock().unwrap();
    let (_, data) = stored(&d, "theirs");
    assert!(data.contains("PARTSTAT=DECLINED:mailto:me@studio.example"), "{data}");
    assert!(data.contains("PARTSTAT=TENTATIVE:mailto:guest@elsewhere.example"), "{data}");
    assert!(!data.contains("SCHEDULE-AGENT") && !data.contains(ical::GUEST_COPY), "{data}");
    // The server takes the answer to the organizer.
    assert_eq!(d.would_mail, ["REPLY theirs"], "{:?}", d.would_mail);
    let back = out.events.iter().find(|e| e.event.uid == "theirs").expect("read back");
    assert_eq!(back.event.show_as, quatrelle_model::ical::ShowAs::Tentative);
}

/// The server's copy read again is hostile: another meeting in its place, or another version,
/// is no crossing; the server's copy wins and nothing is stored over it.
#[test]
fn a_crossing_merges_the_same_meeting_only() {
    for (what, change) in [("another uid", 0), ("a newer version", 1)] {
        let server = serve();
        let base = meeting("m", USER, "ACCEPTED");
        let href = format!("{CAL}m.ics");
        let etag = server.data.lock().unwrap().put(&href, &ical::write(std::slice::from_ref(&base), None, 0));
        let mut theirs = base.clone();
        theirs.attendees.push(person("colleague@studio.example", "ACCEPTED"));
        if change == 0 {
            theirs.uid = "planted".into();
        } else {
            theirs.sequence = 1;
        }
        server.data.lock().unwrap().put(&href, &ical::write(std::slice::from_ref(&theirs), None, 0));
        let (mut pim, cal) = pim_at(&server);
        let mut mine = base.clone();
        mine.attendees[1].partstat = "TENTATIVE".into();
        pim.events.push(StoredEvent {
            calendar: cal.clone(),
            href: format!("{}{href}", server.base),
            etag,
            event: mine,
            dirty: true,
            ..Default::default()
        });
        let out = sync_at(&server, &pim);
        assert_eq!(set_aside(&out), [("m", None)], "{what}: {:?}", out.errors);
        assert!(!server.data.lock().unwrap().items[&href].1.contains("TENTATIVE"), "{what}");
    }
}

mod storing;
