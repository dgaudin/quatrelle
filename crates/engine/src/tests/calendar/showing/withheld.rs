// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: what a colleague marked private in a calendar opened here. Exchange sends it
//! whole to anyone who may read the calendar; only its time is kept, in memory and on disk, unless
//! the server says this account sees the private items.

use quatrelle_model::pim::{PARKED_DOC, StoredCard, shared_book_id, shared_calendar_id};
use quatrelle_model::vcard::Card;

use super::*;

const ZOE: &str = "zoe@studio.example";
/// In every field a private appointment has words in.
const SECRET: &str = "Xylophone";

/// An appointment of an hour with words in every field, private or not.
fn appointment(uid: &str, private: bool) -> CalEvent {
    CalEvent {
        summary: format!("{SECRET} lesson"),
        location: format!("{SECRET} hall"),
        description: format!("Bring the {SECRET}"),
        categories: vec![format!("{SECRET} club")],
        attendees: vec![guest(&format!("{SECRET}@studio.example"), "ACCEPTED")],
        extra: vec![format!("X-ROOM:{SECRET}")],
        join_url: format!("https://meet.example/{SECRET}"),
        show_as: ShowAs::OutOfOffice,
        private,
        ..meeting(uid, Some(&format!("{SECRET}@elsewhere.example")), "", Vec::new())
    }
}

/// Zoe's calendar as a sync reads it, with `events` in it.
fn zoes(read_only: bool, sees_private: bool, events: Vec<CalEvent>) -> DavSync {
    let id = shared_calendar_id(ZOE);
    let stored = |event: CalEvent| StoredEvent { calendar: id.clone(), href: format!("AAMk-{}", event.uid), event, ..Default::default() };
    DavSync {
        calendars: Some(vec![CalendarInfo { id: id.clone(), name: "Zoe Park".into(), read_only, sees_private, ..Default::default() }]),
        events: events.into_iter().map(stored).collect(),
        synced_calendars: vec![id],
        checked: NOW,
        partial: true,
        ..Default::default()
    }
}

fn read(s: &mut Session, sync: DavSync) {
    s.apply(Event::DavSynced { account: "sample".into(), sync: Box::new(sync) });
}

/// Whether anything kept of the calendar and contacts, in memory or on disk, has the word.
fn kept_anywhere(s: &Session) -> bool {
    let store = s.store.as_ref().unwrap();
    let text = |v: serde_json::Value| v.to_string();
    let memory = serde_json::to_value(&s.pim["sample"]).unwrap();
    let disk = store.load_account_doc::<serde_json::Value>("sample", quatrelle_model::pim::PIM_DOC).unwrap_or_default();
    let aside = store.load_account_doc::<serde_json::Value>("sample", PARKED_DOC).unwrap_or_default();
    [text(memory), text(disk), text(aside)].iter().any(|t| t.contains(SECRET))
}

fn at(s: &Session, uid: &str) -> crate::AgendaItem {
    around(s).into_iter().find(|i| i.uid == uid).unwrap_or_else(|| panic!("`{uid}` is not in the agenda"))
}

/// Her private appointment shows when it is and how it takes her time, and nothing else: not in
/// the calendar, a search, an agent's answer, nor on disk. Those that aren't private are whole.
#[test]
fn a_colleagues_private_appointment_is_only_its_time() {
    let mut s = sample_session("withheld-shown");
    let daily = CalEvent { rrule: Some("FREQ=DAILY;COUNT=3".into()), ..appointment("series", true) };
    read(&mut s, zoes(true, false, vec![appointment("lesson", true), daily]));
    let item = at(&s, "lesson");
    assert_eq!((item.summary.as_str(), item.location.as_str(), item.category), ("", "", None), "{item:?}");
    assert_eq!((item.start, item.end, item.private, item.show_as, item.movable), (NOW + DAY, NOW + DAY + 3600, true, ShowAs::OutOfOffice, false));
    assert_eq!(around(&s).iter().filter(|i| i.uid == "series").count(), 3, "each day of the series");
    let said = s.run("calendar.events", &json!({"from": "2026-10-01", "to": "2026-12-01"})).unwrap().to_string();
    assert!(said.contains("lesson") && !said.contains(SECRET), "{said}");
    assert!(!s.run("calendar.search", &json!({"query": SECRET})).unwrap().to_string().contains(SECRET));
    assert!(!kept_anywhere(&s), "nothing of it is kept");
    read(&mut s, zoes(true, false, vec![appointment("open", false)]));
    assert_eq!(at(&s, "open").summary, format!("{SECRET} lesson"), "one that isn't private is whole");
    done(s);
}

/// The user's own private appointments are whole, and so are those of a colleague whose private
/// items the server says they see (a delegate let to). The right taken back, they're withheld.
#[test]
fn ones_own_and_those_one_may_see_are_whole() {
    let mut s = sample_session("withheld-allowed");
    put_event(&mut s, false, appointment("mine", true));
    assert_eq!(at(&s, "mine").summary, format!("{SECRET} lesson"));
    s.pim_mut("sample").events.retain(|e| e.event.uid != "mine");
    read(&mut s, zoes(true, true, vec![appointment("lesson", true)]));
    assert_eq!(at(&s, "lesson").location, format!("{SECRET} hall"));
    read(&mut s, zoes(true, false, vec![appointment("lesson", true)]));
    assert_eq!(at(&s, "lesson").summary, "");
    // Taken back as her calendar can't be read: what was kept of it goes all the same.
    read(&mut s, zoes(true, true, vec![appointment("lesson", true)]));
    assert!(kept_anywhere(&s));
    read(&mut s, DavSync { events: Vec::new(), synced_calendars: Vec::new(), ..zoes(true, false, Vec::new()) });
    assert_eq!(at(&s, "lesson").summary, "");
    assert!(!kept_anywhere(&s), "on disk too");
    done(s);
}

/// Kept whole by a version before this one, in the calendar's document and in the one of the
/// appointments set aside: gone from both as Quatrelle starts, and not only from the screen.
#[test]
fn what_an_older_version_kept_leaves_the_disk() {
    for set_aside in [false, true] {
        let mut s = sample_session(&format!("withheld-older-{set_aside}"));
        let id = shared_calendar_id(ZOE);
        let whole = StoredEvent { calendar: id.clone(), href: "AAMk-kept".into(), event: appointment("kept", true), ..Default::default() };
        let card = Card { uid: "c1".into(), name: format!("{SECRET} Doe"), private: true, ..Default::default() };
        let store = s.store.clone().unwrap();
        let p = s.pim_mut("sample");
        p.private_withheld = false;
        p.events.retain(|e| quatrelle_model::pim::kept_with_own(&e.calendar));
        if !p.calendars.iter().any(|c| c.id == id) {
            p.calendars.push(CalendarInfo { id: id.clone(), name: "Zoe Park".into(), read_only: true, ..Default::default() });
        }
        p.cards.push(StoredCard { book: shared_book_id(ZOE), href: "contact:c1".into(), card, ..Default::default() });
        let aside = if set_aside { vec![whole.clone()] } else { Vec::new() };
        if !set_aside {
            p.events.push(whole);
        }
        store.save_account_doc("sample", quatrelle_model::pim::PIM_DOC, &*p).unwrap();
        store.save_account_doc("sample", PARKED_DOC, &aside).unwrap();
        drop(s);
        let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
        assert!(!kept_anywhere(&s), "out of both documents ({set_aside})");
        s.run("calendar.events", &json!({"from": "2026-10-01", "to": "2026-12-01"})).unwrap();
        assert_eq!(at(&s, "kept").summary, "", "still there, as time taken ({set_aside})");
        done(s);
    }
}

/// In a calendar the user may change, a private appointment isn't changed nor deleted: written back,
/// it would lose its title. One the user makes there is theirs until the server has it.
#[test]
fn it_isnt_changed_from_here() {
    let mut s = sample_session("withheld-kept");
    let day = CalEvent { rrule: Some("FREQ=DAILY;COUNT=3".into()), ..appointment("series", true) };
    read(&mut s, zoes(false, false, vec![appointment("lesson", true), day]));
    let before = s.pim["sample"].events.clone();
    let start = at(&s, "series").start;
    for (cmd, params) in [
        ("event.update", json!({"uid": "lesson", "summary": "Mine"})),
        ("event.move", json!({"uid": "lesson", "start": NOW + 2 * DAY})),
        ("event.delete", json!({"uid": "lesson"})),
        ("event.move", json!({"uid": "series", "occurrence": start, "start": start + 3600})),
        ("event.delete", json!({"uid": "series", "occurrence": start})),
    ] {
        let r = s.run(cmd, &params);
        assert!(matches!(&r, Err(CmdError::Disabled(why)) if why.contains("private")), "{cmd}: {r:?}");
    }
    assert_eq!(s.pim["sample"].events, before);
    assert!(s.pim["sample"].deleted.is_empty());
    let made = s
        .run(
            "event.create",
            &json!({"account": "sample", "calendar": shared_calendar_id(ZOE), "summary": "Dentist", "start": "2026-10-20T10:00", "private": true}),
        )
        .unwrap();
    s.write_pim("sample");
    let uid = made["uid"].as_str().unwrap();
    let event = s.pim["sample"].events.iter().find(|e| e.event.uid == uid).unwrap();
    assert!(event.event.summary == "Dentist" && event.dirty, "{event:?}");
    done(s);
}
