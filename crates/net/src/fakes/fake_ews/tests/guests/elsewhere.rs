// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A meeting changed here and on the server meanwhile: only what was changed here is written, so
//! the place changed there stays when the guests alone changed here. The last guest taken off here
//! is taken off there. And with the server's copy unreadable as the change goes (a guest Exchange
//! names its own way is known from it alone), the guests are left as they are, the rest goes,
//! that's said, and the guests go at the next sync.

use super::listed::{BOB, listed, with_guests};
use super::*;

/// The meeting E1 as read here, then changed here by `change`, its guests to be told if `notify`.
fn changed_here(c: &crate::ews::Client, notify: bool, change: impl FnOnce(&mut CalEvent)) -> StoredEvent {
    let read = crate::ews_pim::sync(c, &Pim::default(), 1_793_000_000).unwrap();
    let mut e = read.events.iter().find(|e| e.href == "E1").cloned().expect("read");
    let mut event = e.event.clone();
    change(&mut event);
    e.change_to(event, true);
    e.notify = notify;
    e
}

fn sync_of(c: &crate::ews::Client, e: StoredEvent) -> quatrelle_model::pim::DavSync {
    crate::ews_pim::sync(c, &Pim { events: vec![e], ..Default::default() }, 1_793_000_100).unwrap()
}

/// A field of E1 as the server has it, set there or read.
fn set_there(server: &super::super::server::Server, xml: &str) {
    let new = parse(xml).kids.remove(0);
    let mut data = server.data.lock().unwrap();
    if let Some((_, _, el)) = data.pim.iter_mut().find(|(i, _, _)| i == "E1") {
        el.kids.retain(|k| k.name != new.name);
        el.kids.push(new);
    }
}

fn there(server: &super::super::server::Server, field: &str) -> String {
    let data = server.data.lock().unwrap();
    data.pim.iter().find(|(i, _, _)| i == "E1").and_then(|(_, _, el)| el.text_of(field)).unwrap_or_default().to_string()
}

fn guests(emails: &[&str]) -> Vec<Attendee> {
    emails.iter().map(|e| person(e, "NEEDS-ACTION")).collect()
}

const ANA: (&str, &str, &str) = ("Ana", "ana@example.com", "SMTP");
const DAN: (&str, &str, &str) = ("Dan", "dan@example.com", "SMTP");
const BOB_THERE: (&str, &str, &str) = ("Bob", BOB, "EX");

/// The place changed on the server while a guest was put in here: the guest goes, the place stays.
/// The title changed here goes, over the one put there.
#[test]
fn only_what_was_changed_here_is_written() {
    let (server, c, _) = calendar();
    with_guests(&server, &[ANA]);
    let e = changed_here(&c, false, |e| {
        e.attendees = guests(&["ana@example.com", "carl@example.com"]);
        e.summary = "Named here".into();
    });
    set_there(&server, "<t:Location>Room 9</t:Location>");
    set_there(&server, "<t:Subject>Named there</t:Subject>");
    let sync = sync_of(&c, e);
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    assert_eq!(server.data.lock().unwrap().appointment_changes, [["item:Subject", "calendar:RequiredAttendees"]]);
    assert_eq!((there(&server, "Location").as_str(), there(&server, "Subject").as_str()), ("Room 9", "Named here"));
    assert_eq!(listed(&server), ["ana@example.com", "carl@example.com"]);
}

/// Moved here, moved elsewhere there: its times go together, never the start of one with the end
/// of the other. The guests are told of a change that leaves nothing to write, and what was
/// changed there still stays.
#[test]
fn times_go_together_and_an_update_leaves_whats_theirs() {
    let (server, c, _) = calendar();
    with_guests(&server, &[ANA]);
    let e = changed_here(&c, false, |e| e.end += 1800);
    set_there(&server, "<t:Start>2026-11-03T11:00:00Z</t:Start>");
    set_there(&server, "<t:End>2026-11-03T12:00:00Z</t:End>");
    sync_of(&c, e);
    assert_eq!((there(&server, "Start").as_str(), there(&server, "End").as_str()), ("2026-11-03T09:00:00Z", "2026-11-03T10:30:00Z"));

    let e = changed_here(&c, true, |e| e.summary = "Same on both".into());
    set_there(&server, "<t:Subject>Same on both</t:Subject>");
    set_there(&server, "<t:Location>Room 9</t:Location>");
    let sync = sync_of(&c, e);
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    assert_eq!(server.data.lock().unwrap().meeting_sends.last().map(String::as_str), Some("SendToAllAndSaveCopy"));
    assert_eq!(there(&server, "Location"), "Room 9");
}

/// The last guest taken off here: off the meeting there too. Bob, whom the server names its own
/// way, stays; and one who may have been put in there since the copy was read, too.
#[test]
fn the_last_guest_taken_off_goes_there_too() {
    let (server, c, _) = calendar();
    with_guests(&server, &[ANA]);
    let e = changed_here(&c, false, |e| e.attendees.clear());
    let sync = sync_of(&c, e);
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    assert!(listed(&server).is_empty(), "{:?}", listed(&server));

    let (server, c, _) = calendar();
    with_guests(&server, &[ANA, BOB_THERE]);
    let e = changed_here(&c, false, |e| e.attendees.clear());
    sync_of(&c, e);
    assert_eq!(listed(&server), [BOB], "Bob stays");

    let (server, c, _) = calendar();
    with_guests(&server, &[ANA]);
    let mut e = changed_here(&c, false, |e| e.attendees.clear());
    e.etag = "ck-before".into();
    let sync = sync_of(&c, e);
    assert_eq!(listed(&server), ["ana@example.com"], "the copy changed since");
    assert!(sync.errors.iter().any(|x| x.contains("changed on the server meanwhile")), "{:?}", sync.errors);

    // A guest put in there since is no reason to take them off, whatever the change key says.
    let (server, c, _) = calendar();
    with_guests(&server, &[ANA]);
    let e = changed_here(&c, false, |e| e.attendees = guests(&["carl@example.com"]));
    if let Some((_, _, el)) = server.data.lock().unwrap().pim.iter_mut().find(|(i, _, _)| i == "E1") {
        el.kids.retain(|k| !matches!(k.name.as_str(), "RequiredAttendees" | "Organizer"));
    }
    with_guests(&server, &[ANA, DAN]);
    let sync = sync_of(&c, e);
    let now = listed(&server);
    assert!(now.contains(&"dan@example.com".to_string()) && !now.contains(&"ana@example.com".to_string()), "{now:?}");
    assert!(sync.errors.is_empty(), "nothing taken off here stayed: {:?}", sync.errors);
}

/// The guests of a meeting whose last one was taken off are told, where the server will: refused
/// for want of anyone to send to, it's saved all the same, and said.
#[test]
fn the_last_guest_taken_off_is_told_where_the_server_will() {
    let (server, c, _) = calendar();
    with_guests(&server, &[ANA]);
    let e = changed_here(&c, true, |e| e.attendees.clear());
    let sync = sync_of(&c, e);
    assert!(listed(&server).is_empty());
    assert_eq!(server.data.lock().unwrap().meeting_sends, ["SendToAllAndSaveCopy", "SendToNone"]);
    assert!(sync.errors.len() == 1 && sync.errors[0].contains("ana@example.com"), "{:?}", sync.errors);
}

/// The server's copy unreadable as the change goes: no list of guests is written (Bob would be
/// lost), the title goes, no one is told yet, and it's said. The next sync writes the guests and
/// has the server tell them.
#[test]
fn guests_wait_for_the_servers_copy_to_be_read() {
    let (server, c, _) = calendar();
    with_guests(&server, &[ANA, BOB_THERE]);
    let e = changed_here(&c, true, |e| {
        e.attendees = guests(&["carl@example.com"]);
        e.summary = "Named here".into();
    });
    server.data.lock().unwrap().unread_copies = vec!["E1".into()];
    let sync = sync_of(&c, e.clone());
    assert_eq!(listed(&server), ["ana@example.com", BOB], "the guests as they were");
    assert_eq!(there(&server, "Subject"), "Named here");
    assert_eq!(server.data.lock().unwrap().meeting_sends, ["SendToNone"]);
    assert!(sync.errors.len() == 1 && sync.errors[0].contains("guests weren't changed"), "{:?}", sync.errors);
    assert_eq!(sync.guests_waiting, ["E1"]);
    let [stored] = &sync.pushed_events[..] else { panic!("the rest went: {:?}", sync.pushed_events) };
    let was = stored.was.as_deref().expect("what the server has now");
    assert_eq!((was.summary.as_str(), was.attendees.len(), was.attendees[0].email.as_str()), ("Named here", 1, "ana@example.com"));

    // As the engine keeps it.
    let next = StoredEvent { etag: stored.etag.clone(), was: stored.was.clone(), ..e };
    // The fake's copy always reads under the key it was first given.
    let next = StoredEvent { etag: "ck".into(), ..next };
    let sync = sync_of(&c, next);
    assert!(sync.errors.is_empty() && sync.guests_waiting.is_empty(), "{:?}", sync.errors);
    let now = listed(&server);
    assert!(now.contains(&BOB.to_string()) && now.contains(&"carl@example.com".to_string()) && now.len() == 2, "{now:?}");
    assert_eq!(server.data.lock().unwrap().meeting_sends, ["SendToNone", "SendToAllAndSaveCopy"]);
}

/// The engine's keeping of a meeting stored without its guests, until the next sync.
fn waiting(e: &StoredEvent, sync: &quatrelle_model::pim::DavSync) -> StoredEvent {
    let [stored] = &sync.pushed_events[..] else { panic!("stored: {:?}", sync.pushed_events) };
    assert_eq!(sync.guests_waiting, ["E1"]);
    // The fake's copy always reads under the key it was first given.
    StoredEvent { etag: "ck".into(), was: stored.was.clone(), guests_wait: stored.guests_wait, ..e.clone() }
}

/// A copy that's never readable: the time stored at the first sync is announced to the guests the
/// server has at the third, once; the user is told at the first and at the third, not at each
/// one. The list goes, its guests told, were it read at last.
#[test]
fn a_time_stored_is_announced_though_the_copy_stays_unreadable() {
    for refused in [false, true] {
        let (server, c, _) = calendar();
        with_guests(&server, &[ANA, BOB_THERE]);
        let mut e = changed_here(&c, true, |e| {
            e.attendees = guests(&["carl@example.com"]);
            e.start += 3600;
            e.end += 3600;
        });
        let mut said = Vec::new();
        for pass in 1..=6 {
            let mut d = server.data.lock().unwrap();
            d.unread_copies = vec!["E1".into()];
            d.refused_guests = refused.then(|| "ana@example.com".to_string()).into_iter().collect();
            drop(d);
            let sync = sync_of(&c, e.clone());
            said.extend(sync.errors.iter().map(|x| (pass, x.split("; ").nth(1).unwrap_or_default().to_string())));
            e = waiting(&e, &sync);
            assert_eq!(listed(&server), ["ana@example.com", BOB], "the guests as they were");
        }
        let sends = server.data.lock().unwrap().meeting_sends.clone();
        let third = if refused {
            "it's changed on the server, and its guests couldn't be told: tell them yourself"
        } else {
            assert_eq!(sends, ["SendToNone", "SendToAllAndSaveCopy"]);
            "its guests were told of the change, but those added or taken off here aren't on the server"
        };
        assert_eq!(said, [(1, "tried again at the next sync".to_string()), (3, third.to_string())]);
        if refused {
            continue;
        }
        // Only its times, which the server has already.
        let last = server.data.lock().unwrap().appointment_changes.last().cloned().unwrap();
        assert!(!last.is_empty() && last.iter().all(|f| f.starts_with("calendar:") && !f.contains("Attendees")), "{last:?}");
        // Read at last.
        let sync = sync_of(&c, e);
        assert!(sync.errors.is_empty() && sync.guests_waiting.is_empty(), "{:?}", sync.errors);
        assert!(listed(&server).contains(&"carl@example.com".to_string()));
        assert_eq!(server.data.lock().unwrap().meeting_sends.last().map(String::as_str), Some("SendToAllAndSaveCopy"));
    }
}

/// Unreadable, but the guests as they were: nothing waits, nothing is said. Of a change kept by a
/// version that didn't keep the server's copy, the guests may have changed: they wait.
#[test]
fn guests_not_changed_here_dont_wait() {
    let (server, c, _) = calendar();
    with_guests(&server, &[ANA, BOB_THERE]);
    let e = changed_here(&c, false, |e| e.summary = "Named here".into());
    server.data.lock().unwrap().unread_copies = vec!["E1".into()];
    let sync = sync_of(&c, e.clone());
    assert!(sync.errors.is_empty() && sync.guests_waiting.is_empty(), "{:?}", sync.errors);
    assert_eq!(server.data.lock().unwrap().appointment_changes, [["item:Subject"]]);

    server.data.lock().unwrap().unread_copies = vec!["E1".into()];
    let sync = sync_of(&c, StoredEvent { was: None, ..e });
    assert_eq!((sync.guests_waiting.len(), listed(&server).len()), (1, 2));
    assert!(sync.pushed_events[0].was.is_none(), "what the server has isn't known");
    assert_eq!(sync.pushed_events[0].etag, "ck", "nor whether it changed since it was read");
}

/// One occurrence of a series, changed here for the first time: what the series says of it is what
/// the server had, so the place changed there on the whole series stays.
#[test]
fn an_occurrence_writes_what_differs_from_its_series() {
    let (server, c, cal) = calendar();
    let series = parse(
        "<t:CalendarItem><t:Subject>Weekly</t:Subject><t:UID>w-1</t:UID><t:Location>Room 1</t:Location>\
         <t:Start>2026-11-02T09:00:00Z</t:Start><t:End>2026-11-02T09:30:00Z</t:End><t:IsAllDayEvent>false</t:IsAllDayEvent>\
         <t:CalendarItemType>RecurringMaster</t:CalendarItemType>\
         <t:Recurrence><t:WeeklyRecurrence><t:Interval>1</t:Interval><t:DaysOfWeek>Monday</t:DaysOfWeek></t:WeeklyRecurrence>\
         <t:NoEndRecurrence><t:StartDate>2026-11-02Z</t:StartDate></t:NoEndRecurrence></t:Recurrence></t:CalendarItem>",
    );
    server.data.lock().unwrap().pim.push(("S1".into(), cal, series.kids[0].clone()));
    let read = crate::ews_pim::sync(&c, &Pim::default(), 1_793_000_000).unwrap();
    let master = read.events.iter().find(|e| e.href == "S1").cloned().expect("the series");
    let at = master.event.start + 7 * 86_400;
    let occurrence =
        CalEvent { recurrence_id: Some(at), rrule: None, start: at, end: at + 1800, summary: "Weekly, with cake".into(), ..master.event.clone() };
    if let Some((_, _, el)) = server.data.lock().unwrap().pim.iter_mut().find(|(i, _, _)| i == "S1") {
        el.kids.iter_mut().filter(|k| k.name == "Location").for_each(|k| k.text = "Room 9".into());
    }
    let one = StoredEvent { calendar: master.calendar.clone(), event: occurrence, dirty: true, ..Default::default() };
    let sync = crate::ews_pim::sync(&c, &Pim { events: vec![master, one], ..Default::default() }, 1_793_000_100).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    assert_eq!(server.data.lock().unwrap().appointment_changes, [["item:Subject"]]);
}

/// Deleted on the server while its guests alone changed here: its copy can't be read for good, and
/// nothing waits for it; it's gone, as with any other change.
#[test]
fn guests_dont_wait_for_a_meeting_deleted_there() {
    let (server, c, _) = calendar();
    with_guests(&server, &[ANA]);
    let e = changed_here(&c, false, |e| e.attendees = guests(&["carl@example.com"]));
    server.data.lock().unwrap().pim.retain(|(i, _, _)| i != "E1");
    let sync = sync_of(&c, e);
    assert_eq!((sync.gone_events, sync.guests_waiting.len()), (vec!["E1".to_string()], 0), "{:?}", sync.errors);
}

/// Every category taken off here: taken off there too, and only then (an appointment without one
/// whose title changed says nothing of them).
#[test]
fn the_last_category_taken_off_goes_there_too() {
    let (server, c, _) = calendar();
    set_there(&server, "<t:Categories><t:String>Work</t:String></t:Categories>");
    let e = changed_here(&c, false, |e| {
        assert_eq!(e.categories, ["Work"]);
        e.categories.clear();
    });
    let sync = sync_of(&c, e);
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    assert_eq!(server.data.lock().unwrap().appointment_changes, [["item:Categories"]]);
    assert_eq!(there(&server, "Categories"), "", "none left there");
    // Kept by a version that didn't keep how the server had it: as the server's copy says.
    set_there(&server, "<t:Categories><t:String>Work</t:String></t:Categories>");
    let mut e = changed_here(&c, false, |e| e.categories.clear());
    e.was = None;
    sync_of(&c, e);
    assert!(server.data.lock().unwrap().appointment_changes.last().is_some_and(|f| f.iter().any(|n| n == "item:Categories")));
    let e = changed_here(&c, false, |e| e.summary = "Named here".into());
    sync_of(&c, e);
    assert_eq!(server.data.lock().unwrap().appointment_changes.last().map(Vec::as_slice), Some(&["item:Subject".to_string()][..]));
}
