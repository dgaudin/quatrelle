// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a meeting a colleague organizes is under one UID in the user's own calendar and
//! in the colleague's, opened here from an Exchange account. A command naming it by its UID acts
//! on the user's own copy, then on one of a calendar the user may change, never on a read-only
//! one while a copy the user may change is there; a command that finds only a read-only copy is
//! refused at once, nothing written here; a `calendar` named picks the copy.

use quatrelle_model::ical::{Attendee, CalEvent};
use quatrelle_model::pim::{CalendarInfo, DavSync, StoredEvent};

use super::*;

const THEIRS: &str = "shared:ana@contoso.example";
const UID: &str = "board-1";

/// A weekly board meeting Ana organizes, from tomorrow, the user her guest.
fn board(calendar: &str, href: &str) -> StoredEvent {
    let start = NOW - NOW.rem_euclid(3600) + 86_400;
    StoredEvent {
        calendar: calendar.into(),
        href: href.into(),
        etag: "ck".into(),
        event: CalEvent {
            uid: UID.into(),
            summary: "Board".into(),
            start,
            end: start + 3600,
            rrule: Some("FREQ=WEEKLY".into()),
            organizer: Some(Attendee { email: "ana@contoso.example".into(), name: "Ana".into(), ..Default::default() }),
            attendees: vec![Attendee { email: "zoe@contoso.example".into(), partstat: "NEEDS-ACTION".into(), ..Default::default() }],
            ..Default::default()
        },
        ..Default::default()
    }
}

/// The second occurrence's start.
fn second(e: &StoredEvent) -> i64 {
    e.event.start + 7 * 86_400
}

/// That occurrence, moved half an hour later in Ana's calendar (an item of its own there).
fn moved_by_ana(series: &StoredEvent) -> StoredEvent {
    let at = second(series);
    StoredEvent {
        href: "ana-occ".into(),
        event: CalEvent { recurrence_id: Some(at), rrule: None, start: at + 1800, end: at + 5400, ..series.event.clone() },
        ..series.clone()
    }
}

/// An Exchange account whose calendars are its own and Ana's (`read_only` or not), with `events`.
fn exchange(name: &str, read_only: bool, events: Vec<StoredEvent>) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s
        .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    let p = s.pim_mut(&id);
    // Ana's listed first, as a pane may order them.
    p.calendars = vec![
        CalendarInfo { id: THEIRS.into(), name: "Ana".into(), read_only, ..Default::default() },
        CalendarInfo { id: "ews:calendar".into(), name: "Calendar".into(), main: true, ..Default::default() },
    ];
    p.events = events;
    (s, id)
}

fn copy_in<'a>(s: &'a Session, id: &str, calendar: &str, at: Option<i64>) -> Option<&'a StoredEvent> {
    s.pim[id].events.iter().find(|e| e.calendar == calendar && e.event.uid == UID && e.event.recurrence_id == at)
}

/// One occurrence moved, then the whole series: the user's own copy changes, Ana's occurrence
/// (read-only here) stays as she has it. What the server then stores of the user's occurrence
/// goes to the user's copy alone: Ana's keeps its calendar and its item.
#[test]
fn a_meeting_changes_in_ones_own_calendar_not_in_a_colleagues() {
    let theirs = board(THEIRS, "ana-series");
    let at = second(&theirs);
    let ana_moved = moved_by_ana(&theirs);
    let (mut s, id) = exchange("shared-copies-move", true, vec![theirs.clone(), ana_moved.clone(), board("ews:calendar", "my-series")]);
    s.run("event.move", &json!({"uid": UID, "occurrence": at, "start": at + 3600})).expect("moved in the user's calendar");
    let mine = copy_in(&s, &id, "ews:calendar", Some(at)).cloned().expect("an occurrence of the user's own");
    assert_eq!((mine.event.start, mine.dirty), (at + 3600, true));
    assert_eq!(copy_in(&s, &id, THEIRS, Some(at)), Some(&ana_moved), "Ana's occurrence is hers");
    // The server stored the user's occurrence.
    let stored = StoredEvent { href: "my-occ".into(), etag: "ck2".into(), dirty: false, ..mine.clone() };
    s.apply_dav(&id, &DavSync { pushed_events: vec![stored], partial: true, ..Default::default() });
    assert_eq!(copy_in(&s, &id, "ews:calendar", Some(at)).map(|e| (e.href.as_str(), e.dirty)), Some(("my-occ", false)));
    assert_eq!(copy_in(&s, &id, THEIRS, Some(at)), Some(&ana_moved), "Ana's occurrence keeps its calendar and its item");
    // The whole series, a day later: its changed occurrences move with it, the user's alone.
    let start = theirs.event.start;
    s.run("event.move", &json!({"uid": UID, "start": start + 86_400})).expect("the series moved");
    assert_eq!(copy_in(&s, &id, "ews:calendar", None).map(|e| e.event.start), Some(start + 86_400));
    assert_eq!(copy_in(&s, &id, THEIRS, None), Some(&theirs), "Ana's series is hers");
    assert_eq!(copy_in(&s, &id, THEIRS, Some(at)), Some(&ana_moved), "and so is her occurrence");
    done(s);
}

/// A meeting found only in a calendar the user may only read: every command naming it is
/// refused, saying so, and nothing here changes (nothing to send, nothing stuck).
#[test]
fn a_meeting_only_in_a_read_only_calendar_is_refused_and_nothing_changes() {
    let theirs = board(THEIRS, "ana-series");
    let at = second(&theirs);
    let (mut s, id) = exchange("shared-copies-read-only", true, vec![theirs.clone(), moved_by_ana(&theirs)]);
    let before = (s.pim[&id].events.clone(), s.pim[&id].deleted.clone());
    for (cmd, params) in [
        ("event.move", json!({"uid": UID, "occurrence": at, "start": at + 3600})),
        ("event.move", json!({"uid": UID, "start": theirs.event.start + 3600})),
        ("event.update", json!({"uid": UID, "location": "Room 4"})),
        ("event.delete", json!({"uid": UID})),
        ("event.delete", json!({"uid": UID, "occurrence": at})),
        ("event.respond", json!({"uid": UID, "answer": "accepted"})),
    ] {
        let r = s.run(cmd, &params);
        let why = r.as_ref().err().map(ToString::to_string).unwrap_or_default();
        assert!(why.contains("read-only") && why.contains("Ana"), "{cmd} {params}: {r:?}");
        assert_eq!((s.pim[&id].events.clone(), s.pim[&id].deleted.clone()), before, "{cmd} {params}: nothing changed here");
    }
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::SyncDav { .. })), "nothing to send");
    done(s);
}

/// Ana lets the user change her calendar: by default the user's own copy is the one changed;
/// `calendar` (its id or its name) names hers, and Undo puts back the copy that moved. A calendar
/// without a copy finds nothing.
#[test]
fn the_calendar_named_is_the_copy_changed() {
    let (mut s, id) = exchange("shared-copies-named", false, vec![board(THEIRS, "ana-series"), board("ews:calendar", "my-series")]);
    s.run("event.update", &json!({"uid": UID, "location": "Room 4"})).unwrap();
    assert_eq!(copy_in(&s, &id, "ews:calendar", None).map(|e| e.event.location.as_str()), Some("Room 4"));
    assert_eq!(copy_in(&s, &id, THEIRS, None).map(|e| (e.event.location.as_str(), e.dirty)), Some(("", false)));
    s.run("event.update", &json!({"uid": UID, "calendar": THEIRS, "location": "Room 5"})).unwrap();
    s.run("event.update", &json!({"uid": UID, "calendar": "ana", "summary": "Board (Ana's)"})).unwrap();
    let hers = copy_in(&s, &id, THEIRS, None).cloned().unwrap();
    assert_eq!((hers.event.location.as_str(), hers.event.summary.as_str(), hers.dirty), ("Room 5", "Board (Ana's)", true));
    assert_eq!(copy_in(&s, &id, "ews:calendar", None).map(|e| e.event.location.as_str()), Some("Room 4"), "the user's copy as it was");
    assert!(s.run("event.update", &json!({"uid": UID, "calendar": "Holidays", "location": "Room 6"})).is_err(), "no copy there");
    // Moved in Ana's calendar, then undone: hers goes back, the user's never moved.
    let (start, mine) = (hers.event.start, copy_in(&s, &id, "ews:calendar", None).map(|e| e.event.start));
    s.run("event.move", &json!({"uid": UID, "calendar": THEIRS, "start": start + 3600})).unwrap();
    assert_eq!(copy_in(&s, &id, THEIRS, None).map(|e| e.event.start), Some(start + 3600));
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(copy_in(&s, &id, THEIRS, None).map(|e| e.event.start), Some(start), "hers back");
    assert_eq!(copy_in(&s, &id, "ews:calendar", None).map(|e| e.event.start), mine, "the user's never moved");
    done(s);
}

/// An answer to the invitation goes on the user's own copy alone: Ana's, read-only here, isn't
/// answered (it was, and its answer went to the server under Ana's item at every sync).
#[test]
fn an_answer_goes_on_ones_own_copy_alone() {
    let (mut s, id) = exchange("shared-copies-answer", true, vec![board(THEIRS, "ana-series"), board("ews:calendar", "my-series")]);
    s.run("event.respond", &json!({"uid": UID, "answer": "accepted"})).unwrap();
    assert_eq!(copy_in(&s, &id, "ews:calendar", None).and_then(|e| e.respond.as_deref()), Some("ACCEPTED"));
    let hers = copy_in(&s, &id, THEIRS, None).unwrap();
    assert_eq!((hers.respond.as_deref(), hers.dirty, hers.event.my_answer.as_str()), (None, false, ""), "Ana's copy isn't answered");
    done(s);
}

/// A colleague's calendar closed while its appointments are set aside (away from the calendar):
/// they leave their document too, which the worker reads with the calendar's. Left there, the
/// closed calendar's series stood beside the user's under the same UID, and a change to the
/// user's occurrence went on being asked of the colleague's.
#[test]
fn a_calendar_closed_takes_its_appointments_set_aside_with_it() {
    use quatrelle_model::pim::{PARKED_DOC, shared_calendar_id};
    let mut s = sample_session("shared-copies-closed");
    let account = sample::SAMPLE_ACCOUNT;
    let store = s.store.clone().unwrap();
    let zoe = shared_calendar_id("zoe@studio.example");
    let aside = |store: &Store| store.load_account_doc::<Vec<StoredEvent>>(account, PARKED_DOC).unwrap_or_default();
    assert!(aside(&store).iter().any(|e| e.calendar == zoe), "set aside at the start");
    s.run("calendar.closeShared", &json!({"email": "zoe@studio.example"})).unwrap();
    assert!(!aside(&store).iter().any(|e| e.calendar == zoe), "gone with the calendar");
    assert!(!aside(&store).is_empty(), "the other calendars' stay");
    done(s);
}

/// The session opened again on its cache, as each run of the CLI opens it: away from the
/// calendar, Ana's appointments are set aside at the first look (out of memory, in a document of
/// their own); the user's own stay.
fn reopened(mut s: Session, id: &str) -> Session {
    s.write_pim(id);
    let store = s.store.clone().unwrap();
    drop(s);
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    s.take_jobs();
    assert!(copy_in(&s, id, THEIRS, None).is_none(), "Ana's appointments set aside");
    s
}

fn refused_as_read_only(r: &Result<Value, CmdError>, what: &str) {
    let why = r.as_ref().err().map(ToString::to_string).unwrap_or_default();
    assert!(why.contains("read-only") && why.contains("Ana"), "{what}: {r:?}");
}

/// Away from the calendar (a run of the CLI, the app on its mail), Ana's appointments are set
/// aside: a command naming her meeting found no copy, and said "no event" of a meeting that's
/// there, in a calendar the user may only read. Brought back for the command, it's refused as
/// read-only, Ana's calendar named (the user's own copy there too) or the meeting only in hers,
/// and nothing changes; a UID found nowhere is still "no event".
#[test]
fn a_meeting_set_aside_in_a_read_only_calendar_is_refused_as_read_only() {
    let theirs = board(THEIRS, "ana-series");
    let at = second(&theirs);
    let (s, id) = exchange("shared-copies-aside-named", true, vec![theirs.clone(), board("ews:calendar", "my-series")]);
    let mut s = reopened(s, &id);
    for (cmd, params) in [
        ("event.move", json!({"uid": UID, "calendar": THEIRS, "occurrence": at, "start": at + 3600})),
        ("event.update", json!({"uid": UID, "calendar": THEIRS, "location": "Room 4"})),
        ("event.delete", json!({"uid": UID, "calendar": THEIRS})),
    ] {
        let r = s.run(cmd, &params);
        refused_as_read_only(&r, &format!("{cmd} {params}"));
    }
    let mine = copy_in(&s, &id, "ews:calendar", None).map(|e| (e.event.start, e.dirty));
    assert_eq!(mine, Some((theirs.event.start, false)), "the user's own copy as it was");
    done(s);
    let (s, id) = exchange("shared-copies-aside-only", true, vec![theirs.clone(), moved_by_ana(&theirs)]);
    let mut s = reopened(s, &id);
    for (cmd, params) in [
        ("event.move", json!({"uid": UID, "occurrence": at, "start": at + 3600})),
        ("event.update", json!({"uid": UID, "location": "Room 4"})),
        ("event.delete", json!({"uid": UID, "occurrence": at})),
        ("event.respond", json!({"uid": UID, "answer": "accepted"})),
        ("invite.forward", json!({"uid": UID, "to": "bob@contoso.example"})),
    ] {
        let r = s.run(cmd, &params);
        refused_as_read_only(&r, &format!("{cmd} {params}"));
    }
    assert!(s.pim[&id].events.iter().all(|e| e.calendar == THEIRS && !e.dirty), "nothing changed here");
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::SyncDav { .. } | Job::Send { .. })), "nothing to send");
    let r = s.run("event.move", &json!({"uid": "nowhere-1", "start": at}));
    assert!(r.as_ref().err().map(ToString::to_string).unwrap_or_default().contains("no event"), "{r:?}");
    done(s);
}

/// A meeting's own UID (its GOID), as other programs give it: an appointment read from Exchange
/// carries its start after it (`<GOID>#<start>`, as `calendar.events` names it).
const GOID: &str = "040000008200E00074C5B7101A82E00800000000A0FB60422C61DD01";

/// Ana's one-off meeting as read from Exchange into `calendar`, starting `start`, the user her
/// guest: named by its GOID and its start.
fn read_from_exchange(calendar: &str, href: &str, start: i64) -> StoredEvent {
    let mut e = board(calendar, href);
    e.event.uid = format!("{GOID}#{start}");
    e.event.start = start;
    e.event.end = start + 3600;
    e.event.rrule = None;
    e
}

fn by_name<'a>(s: &'a Session, id: &str, calendar: &str, name: &str) -> Option<&'a StoredEvent> {
    s.pim[id].events.iter().find(|e| e.calendar == calendar && e.event.uid == name)
}

/// Named by its GOID alone, without the start `calendar.events` puts after it, a meeting is
/// found all the same, answered, changed and moved: the user's own copy, Ana's untouched. It
/// said "no event `<GOID>`".
#[test]
fn a_meeting_named_by_its_goid_alone_is_found() {
    let start = NOW - NOW.rem_euclid(3600) + 86_400;
    let name = format!("{GOID}#{start}");
    let theirs = read_from_exchange(THEIRS, "ana-item", start);
    let (mut s, id) = exchange("goid-alone-found", true, vec![theirs.clone(), read_from_exchange("ews:calendar", "my-item", start)]);
    // Answered by its GOID: the user's own copy, by its full name (its answer looks for it so).
    s.run("event.respond", &json!({"uid": GOID, "answer": "accepted"})).expect("answered by its GOID");
    assert_eq!(by_name(&s, &id, "ews:calendar", &name).and_then(|e| e.respond.as_deref()), Some("ACCEPTED"));
    s.run("event.update", &json!({"uid": GOID, "location": "Room 4"})).expect("found by its GOID");
    s.run("event.move", &json!({"uid": GOID, "start": start + 3600})).expect("moved by its GOID");
    let mine = by_name(&s, &id, "ews:calendar", &name).map(|e| (e.event.location.as_str(), e.event.start, e.dirty));
    assert_eq!(mine, Some(("Room 4", start + 3600, true)), "the user's own copy");
    assert_eq!(by_name(&s, &id, THEIRS, &name), Some(&theirs), "Ana's is hers");
    done(s);
}

/// Named by its GOID alone, a meeting only in calendars the user may only read is refused as
/// read-only, as by its full name, and nothing changes: in memory, or set aside away from the
/// calendar (each run of the CLI), the same copy in two colleagues' calendars or one.
#[test]
fn a_meeting_named_by_its_goid_alone_only_in_read_only_calendars_is_refused_as_read_only() {
    let start = NOW - NOW.rem_euclid(3600) + 86_400;
    let bob = "shared:bob@contoso.example";
    for aside in [false, true] {
        let (mut s, id) = exchange(&format!("goid-alone-read-only-{aside}"), true, vec![read_from_exchange(THEIRS, "ana-item", start)]);
        let p = s.pim_mut(&id);
        p.calendars.push(CalendarInfo { id: bob.into(), name: "Bob".into(), read_only: true, ..Default::default() });
        p.events.push(read_from_exchange(bob, "bob-item", start));
        let mut s = if aside { reopened(s, &id) } else { s };
        for (cmd, params) in [
            ("event.move", json!({"uid": GOID, "start": start + 3600})),
            ("event.update", json!({"uid": GOID, "location": "Room 4"})),
            ("event.delete", json!({"uid": GOID})),
            ("event.respond", json!({"uid": GOID, "answer": "accepted"})),
            ("invite.forward", json!({"uid": GOID, "to": "carl@contoso.example"})),
        ] {
            let r = s.run(cmd, &params);
            let why = r.as_ref().err().map(ToString::to_string).unwrap_or_default();
            assert!(why.contains("read-only"), "{cmd} {params} (set aside: {aside}): {r:?}");
        }
        assert!(s.pim[&id].events.iter().all(|e| !e.dirty && e.event.start == start), "nothing changed here");
        assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::SyncDav { .. } | Job::Send { .. })), "nothing to send");
        done(s);
    }
}

/// A GOID two different appointments answer to (a series some servers hand Exchange as so many
/// one-off appointments, each under the series' UID) names neither: refused, saying to name the
/// one meant as `calendar.events` does, and nothing changes. Its full name finds it.
#[test]
fn a_goid_two_appointments_answer_to_names_neither() {
    let start = NOW - NOW.rem_euclid(3600) + 86_400;
    let (first, next) = (read_from_exchange("ews:calendar", "item-1", start), read_from_exchange("ews:calendar", "item-2", start + 7 * 86_400));
    let (mut s, id) = exchange("goid-alone-two", true, vec![first.clone(), next.clone()]);
    let r = s.run("event.move", &json!({"uid": GOID, "start": start + 3600}));
    let why = r.as_ref().err().map(ToString::to_string).unwrap_or_default();
    assert!(why.contains("several appointments") && why.contains("calendar.events") && !why.contains("no event"), "{r:?}");
    assert_eq!(s.pim[&id].events, vec![first.clone(), next], "nothing changed");
    s.run("event.move", &json!({"uid": first.event.uid, "start": start + 3600})).expect("its full name finds it");
    assert_eq!(by_name(&s, &id, "ews:calendar", &first.event.uid).map(|e| e.event.start), Some(start + 3600));
    let r = s.run("event.move", &json!({"uid": "nowhere-1", "start": start}));
    assert!(r.as_ref().err().map(ToString::to_string).unwrap_or_default().contains("no event"), "{r:?}");
    done(s);
}

/// A refusal kept by an older version (`[uid, occurrence]`, no calendar), or one made now.
fn refusing(id: &str, s: &mut Session, refusal: Value) {
    let mut sync = serde_json::to_value(DavSync { partial: true, ..Default::default() }).unwrap();
    sync["refused_changes"] = json!([refusal]);
    let sync: DavSync = serde_json::from_value(sync).expect("read as it was kept");
    s.apply_dav(id, &sync);
}

/// A change waiting in the user's own calendar and one in Ana's (a calendar the user may change
/// here), the same meeting: the server refuses Ana's. The user's own copy keeps its change, still
/// to go; Ana's alone is let go. A refusal kept by an older version, without its calendar, is
/// read all the same and still lets go of Ana's copy alone.
#[test]
fn a_change_refused_in_a_colleagues_calendar_leaves_ones_own_copy_waiting() {
    for kept_before in [false, true] {
        let name = format!("refused-in-theirs-{kept_before}");
        let (mut s, id) = exchange(&name, false, vec![board(THEIRS, "ana-series"), board("ews:calendar", "my-series")]);
        s.run("event.update", &json!({"uid": UID, "location": "Room 4"})).unwrap();
        s.run("event.update", &json!({"uid": UID, "calendar": THEIRS, "location": "Room 5"})).unwrap();
        let waiting = |s: &Session, calendar: &str| copy_in(s, &id, calendar, None).map(|e| (e.event.location.clone(), e.dirty));
        assert_eq!(waiting(&s, "ews:calendar"), Some(("Room 4".into(), true)));
        assert_eq!(waiting(&s, THEIRS), Some(("Room 5".into(), true)));
        let refusal = if kept_before { json!([UID, null]) } else { json!([UID, null, THEIRS]) };
        refusing(&id, &mut s, refusal);
        assert_eq!(waiting(&s, "ews:calendar"), Some(("Room 4".into(), true)), "{name}: the user's own change still to go");
        assert_eq!(waiting(&s, THEIRS).map(|(_, dirty)| dirty), Some(false), "{name}: Ana's let go");
        done(s);
    }
}

/// The calendar's search over the user's calendar and Ana's, both ticked, each with the board
/// meeting: listed once, the user's own copy; Ana's own appointments are found in hers. Ana's
/// copy alone (the user's deleted) is found in hers.
#[test]
fn a_search_lists_a_meeting_once_the_users_own_copy() {
    for read_only in [false, true] {
        let mut lone = board(THEIRS, "ana-lone");
        lone.event.uid = "ana-only-1".into();
        lone.event.summary = "Board prep".into();
        let (mut s, id) =
            exchange(&format!("search-copies-{read_only}"), read_only, vec![board(THEIRS, "ana-series"), board("ews:calendar", "my-series"), lone]);
        let found = s.run("calendar.search", &json!({"query": "board"})).unwrap();
        let hits: Vec<(&str, &str)> =
            found.as_array().unwrap().iter().map(|h| (h["uid"].as_str().unwrap(), h["calendar"].as_str().unwrap())).collect();
        assert_eq!(hits.iter().filter(|(uid, _)| *uid == UID).collect::<Vec<_>>(), [&(UID, "ews:calendar")], "once, the user's own: {hits:?}");
        assert!(hits.contains(&("ana-only-1", THEIRS)), "Ana's own appointment: {hits:?}");
        s.pim_mut(&id).events.retain(|e| e.calendar != "ews:calendar");
        let found = s.run("calendar.search", &json!({"query": "board"})).unwrap();
        assert!(found.as_array().unwrap().iter().any(|h| h["uid"] == UID && h["calendar"] == THEIRS), "{found}");
        done(s);
    }
}
