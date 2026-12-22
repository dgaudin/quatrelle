// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a meeting its organizer called off stays in the user's calendar, as Outlook
//! keeps it, marked cancelled, out of their reminders and their free time, until they remove it
//! (`event.removeCancelled`): here and on the server, no one told. Exchange (EWS) and Microsoft
//! 365 (Graph) keep the attendee's copy so (`IsCancelled`, `isCancelled`); a calendar on a
//! CalDAV server read here the same.

use quatrelle_model::ical::CalEvent;
use quatrelle_model::pim::{CalendarInfo, DavSync, StoredEvent};

use super::super::deleting::{Server, asked, result, session};
use super::*;

const HOUR: i64 = 3600;
const ANA: &str = "ana@contoso.example";
const ZOE: &str = "zoe@contoso.example";

/// The account's main calendar, as its sync names it.
fn main_calendar(server: Server) -> &'static str {
    if server == Server::Graph { "AAMkMain=" } else { "ews:calendar" }
}

/// A meeting `organizer` invited Zoe to, an hour long, with a reminder; `status` `CANCELLED`
/// once called off.
fn invited(uid: &str, summary: &str, start: i64, organizer: &str, status: &str) -> CalEvent {
    CalEvent {
        uid: uid.into(),
        summary: summary.into(),
        start,
        end: start + HOUR,
        organizer: Some(guest(organizer, "ACCEPTED")),
        attendees: vec![guest(organizer, "ACCEPTED"), guest(ZOE, "NEEDS-ACTION")],
        status: status.into(),
        reminder: Some(15),
        ..Default::default()
    }
}

fn kept(server: Server, href: &str, event: CalEvent) -> StoredEvent {
    StoredEvent { calendar: main_calendar(server).into(), href: href.into(), etag: "ck-1".into(), event, ..Default::default() }
}

/// What the server's calendar holds: Ana's budget review, called off; her kick-off, still on;
/// Zoe's own workshop and a note with no organizer, both cancelled; Ana's daily stand-up, its
/// second day called off alone (an item of its own on the server).
fn read(server: Server) -> (Vec<StoredEvent>, i64) {
    let standup = CalEvent { rrule: Some("FREQ=DAILY;COUNT=3".into()), ..invited("standup-1", "Stand-up", NOW + DAY, ANA, "") };
    let second = NOW + 2 * DAY;
    let off_alone =
        CalEvent { recurrence_id: Some(second), start: second, end: second + HOUR, rrule: None, status: "CANCELLED".into(), ..standup.clone() };
    let events = vec![
        kept(server, "AAMkOff=", invited("off-1", "Budget review", NOW + 2 * HOUR, ANA, "CANCELLED")),
        kept(server, "AAMkOn=", invited("on-1", "Kick-off", NOW + 4 * HOUR, ANA, "")),
        kept(server, "AAMkMine=", invited("mine-1", "My workshop", NOW + 5 * HOUR, ZOE, "CANCELLED")),
        kept(
            server,
            "AAMkNote=",
            CalEvent { organizer: None, attendees: Vec::new(), ..invited("note-1", "Old note", NOW + 6 * HOUR, ANA, "CANCELLED") },
        ),
        kept(server, "AAMkStandup=", standup),
        kept(server, "AAMkOcc=", off_alone),
    ];
    (events, second)
}

/// The agenda over the next four days: (title, status) of each.
fn shown(s: &Session) -> Vec<(String, String)> {
    s.agenda(NOW, NOW + 4 * DAY).into_iter().map(|i| (i.summary, i.status)).collect()
}

fn stays_until_removed(server: Server, name: &str) {
    let (mut s, id) = session(name, server);
    let (events, second) = read(server);
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(result(server, "state-2", events, Vec::new(), Vec::new())) });
    s.take_jobs();
    let cancelled = |t: &str| (t.to_string(), "CANCELLED".to_string());
    let on = |t: &str| (t.to_string(), String::new());

    // In the calendar, said cancelled: Ana's meetings; Zoe's own and the note without an
    // organizer stay out, as before.
    let agenda = shown(&s);
    assert_eq!(agenda, [cancelled("Budget review"), on("Kick-off"), on("Stand-up"), cancelled("Stand-up"), on("Stand-up")], "{agenda:?}");
    let review = s.agenda(NOW, NOW + DAY).into_iter().find(|i| i.uid == "off-1").expect("the review is shown");
    assert!(review.cancelled() && !review.needs_reply && !review.movable, "{review:?}");
    let listed = s.run("calendar.events", &json!({"from": "2026-10-14", "to": "2026-10-17"})).unwrap();
    assert!(listed.as_array().unwrap().iter().any(|e| e["uid"] == "off-1" && e["status"] == "CANCELLED"), "{listed}");
    // Out of the reminders and of the user's time.
    let due: Vec<String> = s.due_reminders(NOW + 4 * HOUR).into_iter().map(|r| r.uid).collect();
    assert!(due.contains(&"on-1".to_string()) && !due.contains(&"off-1".to_string()), "{due:?}");
    assert!(!s.due_reminders(second).iter().any(|r| r.occurrence == second), "the stand-up called off has no reminder");
    assert_eq!(s.next_free_time(&id, &[], NOW + 2 * HOUR, HOUR, None), crate::NextFree::At(NOW + 2 * HOUR), "its time is free");

    // Removing is for a meeting called off alone, and says so.
    let refused = s.run("event.removeCancelled", &json!({"uid": "on-1"})).unwrap_err().to_string();
    assert!(refused.contains("cancelled"), "{refused}");
    let series = s.run("event.removeCancelled", &json!({"uid": "standup-1"})).unwrap_err().to_string();
    assert!(series.contains("cancelled"), "the series itself is still on: {series}");
    let unknown = s.run("event.removeCancelled", &json!({"uid": "nowhere-1"})).unwrap_err().to_string();
    assert!(unknown.contains("no event"), "{unknown}");
    assert!(s.pim[&id].deleted.is_empty(), "nothing went");

    // The stand-up's day called off goes alone, here and from the server.
    let out = s.run("event.removeCancelled", &json!({"uid": "standup-1", "occurrence": second})).unwrap();
    assert_eq!(out["occurrence"], json!(second), "{out}");
    // The review goes whole.
    s.run("event.removeCancelled", &json!({"uid": "off-1", "occurrence": NOW + 2 * HOUR})).unwrap();
    assert_eq!(shown(&s), [on("Kick-off"), on("Stand-up"), on("Stand-up")]);
    let p = &s.pim[&id];
    let gone: Vec<(&str, bool)> = p.deleted.iter().map(|t| (t.href.as_str(), t.notify)).collect();
    assert_eq!(gone, [("AAMkOcc=", false), ("AAMkOff=", false)], "deleted on the server, no one told");
    assert!(p.events.iter().any(|e| e.event.uid == "standup-1" && e.event.exdates.contains(&second)), "the series skips that day");
    let (syncs, mailed) = asked(&mut s, &id);
    assert!(syncs > 0, "the server hears of it");
    assert!(mailed.is_empty(), "nothing mailed: {mailed:?}");
    done(s);
}

#[test]
fn a_meeting_called_off_on_exchange_stays_until_removed_and_removing_tells_no_one() {
    stays_until_removed(Server::Ews, "cancelled-ews");
}

#[test]
fn a_meeting_called_off_on_microsoft_365_stays_until_removed_and_removing_tells_no_one() {
    stays_until_removed(Server::Graph, "cancelled-graph");
}

/// The user's free time, as read from the calendars kept here (an account whose server doesn't
/// say it): a meeting called off doesn't take it.
#[test]
fn a_meeting_called_off_leaves_the_users_time_free() {
    let mut s = sample_session("cancelled-free-busy");
    let cal = "https://dav.example.org/cal/work/".to_string();
    let at = NOW + DAY + 9 * HOUR;
    let off = CalEvent { end: at + 45 * 60, ..invited("off-2", "Late review", at, "ana@soundlab.example", "CANCELLED") };
    let on = CalEvent { end: at + 2 * HOUR + 45 * 60, ..invited("on-2", "Late mix", at + 2 * HOUR, "ana@soundlab.example", "") };
    let stored = |e: CalEvent| StoredEvent {
        calendar: cal.clone(),
        href: format!("{cal}{}.ics", e.uid),
        etag: "\"1\"".into(),
        event: e,
        ..Default::default()
    };
    let sync = DavSync {
        caldav_home: Some("https://dav.example.org/cal/".into()),
        calendars: Some(vec![CalendarInfo { id: cal.clone(), name: "Work".into(), color: 1, ctag: "a".into(), ..Default::default() }]),
        events: vec![stored(off), stored(on)],
        synced_calendars: vec![cal],
        checked: NOW,
        ..Default::default()
    };
    s.apply(Event::DavSynced { account: "sample".into(), sync: Box::new(sync) });
    assert!(around(&s).iter().any(|i| i.uid == "off-2" && i.cancelled()), "shown");
    let (from, to) = (NOW, NOW + 2 * DAY);
    let me = "riley@studio.example".to_string();
    s.request_availability("sample", std::slice::from_ref(&me), from, to, false).unwrap();
    let Some(crate::Fetched::Ready(a)) = s.availability_now("sample", &me, from, to) else { panic!("read from the calendars here") };
    assert!(a.slots.iter().any(|b| b.start == at + 2 * HOUR), "the mix takes its time: {:?}", a.slots);
    assert!(!a.slots.iter().any(|b| b.start < at + 45 * 60 && b.end > at), "the review called off doesn't: {:?}", a.slots);
}

/// On a calendar server that schedules (RFC 6638), taking someone else's meeting out of the
/// calendar has the server decline it to its organizer, unless it's asked not to
/// (`Schedule-Reply: F`). A meeting called off, removed; one deleted without telling anyone: asked
/// not to, for the item and, one occurrence alone removed, for the series written again without
/// it, which is the user's own to answer for from then on. A meeting deleted as ever is declined.
#[test]
fn removing_on_a_calendar_server_that_schedules_tells_the_organizer_nothing() {
    use super::super::deleting::DAV_CALENDAR;
    let (mut s, id) = session("cancelled-schedules", Server::CalDav);
    let at = |uid: &str| format!("{DAV_CALENDAR}{uid}.ics");
    let on_dav = |uid: &str, event: CalEvent| StoredEvent { calendar: DAV_CALENDAR.into(), ..kept(Server::CalDav, &at(uid), event) };
    let (events, second) = read(Server::CalDav);
    let of = |uid: &str| events.iter().filter(|e| e.event.uid == uid).map(|e| on_dav(uid, e.event.clone())).collect::<Vec<_>>();
    let p = s.pim_mut(&id);
    p.auto_schedule = true;
    p.events = [of("off-1"), of("on-1"), of("standup-1"), vec![on_dav("told-1", invited("told-1", "Told", NOW + HOUR, ANA, ""))]].concat();
    s.run("event.removeCancelled", &json!({"uid": "off-1"})).unwrap();
    s.run("event.delete", &json!({"uid": "on-1", "notify": false})).unwrap();
    s.run("event.delete", &json!({"uid": "told-1"})).unwrap();
    s.run("event.removeCancelled", &json!({"uid": "standup-1", "occurrence": second})).unwrap();
    let p = &s.pim[&id];
    let gone: Vec<(String, bool)> = p.deleted.iter().map(|t| (t.href.clone(), t.quiet)).collect();
    assert_eq!(gone, [(at("off-1"), true), (at("on-1"), true), (at("told-1"), false)]);
    let series = p.events.iter().find(|e| e.event.uid == "standup-1").expect("the series stays");
    assert!(series.dirty && series.event.exdates.contains(&second) && series.reply.quiet, "{series:?}");
    assert!(p.guest_copies.contains(&"standup-1".to_string()), "the user's own copy from then on");
    done(s);
}
