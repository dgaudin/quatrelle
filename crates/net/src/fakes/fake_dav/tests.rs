// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The in-memory CalDAV / CardDAV server's own tests.

use quatrelle_model::ical::{self, CalEvent};
use quatrelle_model::pim::{LOCAL, Pim, StoredEvent};
use quatrelle_model::vcard::{self, Card, Typed};
use quatrelle_model::zone::Zone;

use super::*;
use crate::dav::{Dav, Kind, sync};

/// A session for the fake server's account, trusting the server.
pub(super) fn session(server: &Server, password: &str) -> Dav {
    let acc = quatrelle_model::AccountConfig { email: USER.into(), ..Default::default() };
    Dav::new(USER, password, quatrelle_model::addr::trust::Trust::of(&acc, &[&server.base]))
}

fn event(uid: &str, summary: &str, start: i64) -> CalEvent {
    CalEvent { uid: uid.into(), summary: summary.into(), start, end: start + 3600, ..Default::default() }
}

#[test]
fn finds_reads_writes_and_deletes() {
    let server = serve();
    let data = server.data.clone();
    {
        let mut d = data.lock().unwrap();
        d.put(&format!("{CAL}a.ics"), &ical::write(&[event("a", "Review", 1_800_000_000)], None, 0));
        d.put(
            &format!("{BOOK}z.vcf"),
            &vcard::write(&Card {
                uid: "z".into(),
                name: "Zoe Park".into(),
                emails: vec![Typed { value: "zoe@studio.example".into(), kind: String::new() }],
                ..Default::default()
            }),
        );
    }
    let dav = session(&server, PASSWORD);
    assert!(matches!(
        session(&server, "nope").home_from(Kind::Calendars, &format!("{}/.well-known/caldav", server.base)),
        Err(crate::NetError::Auth(_))
    ));
    // Discovery: the well-known address redirects to the principal, which names the homes.
    let home = dav.home_from(Kind::Calendars, &format!("{}/.well-known/caldav", server.base)).unwrap().unwrap();
    assert_eq!(home, format!("{}/dav/cal/", server.base));
    let book_home = dav.home_from(Kind::Contacts, &format!("{}/.well-known/carddav", server.base)).unwrap().unwrap();

    // A first sync reads everything.
    let mut pim = Pim { caldav_home: Some(home), carddav_home: Some(book_home), ..Default::default() };
    pim.ensure_defaults();
    let first = sync(&dav, USER, "imap.example", &pim, 100, Zone::UTC).unwrap();
    let cal_id = format!("{}{CAL}", server.base);
    assert_eq!(first.calendars.as_ref().map(|c| (c.len(), c[0].name.as_str(), c[0].id.as_str())), Some((1, "Work", cal_id.as_str())));
    assert_eq!(first.events.iter().map(|e| e.event.summary.as_str()).collect::<Vec<_>>(), ["Review"]);
    assert_eq!(first.cards.iter().map(|c| c.card.display()).collect::<Vec<_>>(), ["Zoe Park"]);

    // The engine would merge this; mirror it, then change things here.
    pim.calendars = first.calendars.clone().unwrap();
    pim.books = first.books.clone().unwrap();
    pim.events = first.events.clone();
    pim.cards = first.cards.clone();
    let review = pim.events[0].clone();
    pim.events[0].event.summary = "Review (moved)".into();
    pim.events[0].dirty = true;
    pim.events.push(StoredEvent { calendar: cal_id.clone(), event: event("b@x", "New / one", 1_800_100_000), dirty: true, ..Default::default() });
    pim.events.push(StoredEvent { calendar: LOCAL.into(), event: event("l", "Only here", 1_800_000_000), dirty: false, ..Default::default() });
    pim.deleted.push(quatrelle_model::pim::Tombstone { href: pim.cards[0].href.clone(), etag: pim.cards[0].etag.clone(), ..Default::default() });
    let second = sync(&dav, USER, "imap.example", &pim, 200, Zone::UTC).unwrap();
    assert!(second.errors.is_empty(), "{:?}", second.errors);
    assert_eq!(second.deleted.len(), 1);
    assert_eq!(second.pushed_events.len(), 2);
    let new = second.pushed_events.iter().find(|e| e.event.uid == "b@x").unwrap();
    let name = new.href.rsplit('/').next().unwrap_or_default().to_string();
    assert!(name == "b@x.ics" && !new.etag.is_empty(), "named for its uid: {new:?}");
    {
        let d = data.lock().unwrap();
        assert!(d.items.get(&format!("{CAL}a.ics")).is_some_and(|(_, ics)| ics.contains("Review (moved)")));
        assert!(d.items.contains_key(&format!("{CAL}{name}")));
        assert!(!d.items.keys().any(|k| k.starts_with(BOOK)), "the card was deleted");
        assert!(!d.items.values().any(|(_, v)| v.contains("Only here")), "a local event stays local");
    }
    assert!(second.events.iter().any(|e| e.event.summary == "Review (moved)"), "read back after the change");

    // A stale copy isn't written over a newer one: the server's wins, and the change is set
    // aside, never sent again.
    let mut stale = pim.clone();
    stale.deleted.clear();
    stale.events = vec![StoredEvent { event: CalEvent { summary: "Old edit".into(), ..review.event.clone() }, dirty: true, ..review }];
    let third = sync(&dav, USER, "imap.example", &stale, 300, Zone::UTC).unwrap();
    assert!(third.errors.is_empty(), "{:?}", third.errors);
    assert_eq!(third.set_aside, [quatrelle_model::pim::RefusedChange::of(&stale.events[0])]);
    assert!(!data.lock().unwrap().items.values().any(|(_, v)| v.contains("Old edit")));
    // Nothing changed since: the calendar isn't read again.
    let mut settled = pim.clone();
    settled.deleted.clear();
    settled.calendars = third.calendars.clone().unwrap();
    settled.tasks_read_as = quatrelle_model::pim::tasks::TASKS_READ_AS;
    settled.events.iter_mut().for_each(|e| e.dirty = false);
    settled.cards.clear();
    let fourth = sync(&dav, USER, "imap.example", &settled, 400, Zone::UTC).unwrap();
    assert_eq!(fourth.unchanged_calendars, vec![cal_id.clone()]);
    assert!(fourth.events.is_empty());

    // One occurrence of a series moved on its own (an instance with a RECURRENCE-ID, no
    // item of its own yet): written in the series' file with it, and read back as its own
    // event alongside the series.
    let mut series = settled.clone();
    series.calendars = fourth.calendars.clone().unwrap_or_else(|| third.calendars.clone().unwrap());
    let weekly = CalEvent { rrule: Some("FREQ=WEEKLY".into()), ..event("w", "Stand-up", 1_800_200_000) };
    let second_week = 1_800_200_000 + 7 * 86_400;
    let instance = CalEvent { recurrence_id: Some(second_week), rrule: None, start: second_week + 3600, end: second_week + 7200, ..weekly.clone() };
    series.events.push(StoredEvent { calendar: cal_id.clone(), event: weekly, dirty: true, ..Default::default() });
    series.events.push(StoredEvent { calendar: cal_id.clone(), event: instance, dirty: true, ..Default::default() });
    let fifth = sync(&dav, USER, "imap.example", &series, 500, Zone::UTC).unwrap();
    assert!(fifth.errors.is_empty(), "{:?}", fifth.errors);
    let pushed: Vec<&StoredEvent> = fifth.pushed_events.iter().filter(|e| e.event.uid == "w").collect();
    assert_eq!(pushed.len(), 2, "the series and its instance, together");
    assert!(pushed.iter().all(|e| e.href.ends_with("/w.ics")), "{pushed:?}");
    {
        let d = data.lock().unwrap();
        let ics = &d.items.get(&format!("{CAL}w.ics")).unwrap().1;
        assert!(ics.contains("RRULE:FREQ=WEEKLY") && ics.contains("RECURRENCE-ID:"), "{ics}");
    }
    let back: Vec<&StoredEvent> = fifth.events.iter().filter(|e| e.event.uid == "w").collect();
    assert_eq!(back.len(), 2, "{back:?}");
    assert!(back.iter().any(|e| e.event.recurrence_id == Some(second_week) && e.event.start == second_week + 3600));
    assert!(back.iter().any(|e| e.event.recurrence_id.is_none() && e.event.rrule.is_some()));
}

/// When the servers were last looked for, read from a damaged cache (far off either way), is a
/// time like any other: the sync goes ahead, nothing overflows.
#[test]
fn a_damaged_last_look_is_no_overflow() {
    let server = serve();
    let dav = session(&server, PASSWORD);
    let home = dav.home_from(Kind::Calendars, &format!("{}/.well-known/caldav", server.base)).unwrap().unwrap();
    let book_home = dav.home_from(Kind::Contacts, &format!("{}/.well-known/carddav", server.base)).unwrap().unwrap();
    for checked in [i64::MIN, i64::MAX, -1] {
        let pim = Pim { caldav_home: Some(home.clone()), carddav_home: Some(book_home.clone()), dav_checked: Some(checked), ..Default::default() };
        let out = sync(&dav, USER, "imap.example", &pim, 100, Zone::UTC).unwrap();
        assert!(out.errors.is_empty(), "{:?}", out.errors);
    }
}

/// A CONFERENCE the server holds is read; one changed here goes back with each of its two
/// lines once, the telephone one as it came.
#[test]
fn a_conference_goes_to_the_server_and_back() {
    let server = serve();
    let data = server.data.clone();
    let jitsi = "CONFERENCE;VALUE=URI;FEATURE=VIDEO;LABEL=Jitsi:https://jitsi.example.org/team";
    let phone = "CONFERENCE;VALUE=URI;FEATURE=PHONE:tel:+33-1-23-45-67-89";
    {
        let ics = ical::write(&[event("c", "Call", 1_800_000_000)], None, 0);
        let ics = ics.replacen("END:VEVENT", &format!("{jitsi}\r\n{phone}\r\nEND:VEVENT"), 1);
        data.lock().unwrap().put(&format!("{CAL}c.ics"), &ics);
    }
    let dav = session(&server, PASSWORD);
    let home = dav.home_from(Kind::Calendars, &format!("{}/.well-known/caldav", server.base)).unwrap().unwrap();
    let mut pim = Pim { caldav_home: Some(home), carddav_home: Some(String::new()), dav_checked: Some(100), ..Default::default() };
    pim.ensure_defaults();
    let first = sync(&dav, USER, "imap.example", &pim, 100, Zone::UTC).unwrap();
    let want =
        quatrelle_model::ical::Conference { url: "https://jitsi.example.org/team".into(), label: "Jitsi".into(), features: vec!["VIDEO".into()] };
    let read = &first.events.iter().find(|e| e.event.uid == "c").unwrap().event;
    assert_eq!(read.conference.as_ref(), Some(&want));
    assert!(format!("{:?}", read.extra).contains("tel:+33-1-23-45-67-89"), "{:?}", read.extra);

    pim.calendars = first.calendars.clone().unwrap();
    pim.events = first.events.clone();
    pim.events[0].event.summary = "Call (moved)".into();
    pim.events[0].dirty = true;
    let second = sync(&dav, USER, "imap.example", &pim, 200, Zone::UTC).unwrap();
    assert!(second.errors.is_empty(), "{:?}", second.errors);
    {
        let d = data.lock().unwrap();
        let ics = d.items.get(&format!("{CAL}c.ics")).unwrap().1.replace("\r\n ", "").replace("\n ", "");
        assert!(ics.contains("Call (moved)"), "{ics}");
        assert_eq!(ics.matches(jitsi).count(), 1, "{ics}");
        assert_eq!(ics.matches(phone).count(), 1, "{ics}");
        assert_eq!(ics.matches("CONFERENCE").count(), 2, "{ics}");
    }
    let after = pim.clone();
    let third = sync(&dav, USER, "imap.example", &Pim { events: vec![], ..after }, 300, Zone::UTC).unwrap();
    let back = third.events.iter().find(|e| e.event.uid == "c").map(|e| e.event.conference.clone());
    assert_eq!(back, Some(Some(want)), "{:?}", third.events);
}

/// Two new events whose long uids differ only after the part a file name keeps each get an
/// item of their own; an event already on the server keeps its address.
#[test]
fn long_uids_get_items_of_their_own() {
    let server = serve();
    let data = server.data.clone();
    let dav = session(&server, PASSWORD);
    let home = dav.home_from(Kind::Calendars, &format!("{}/.well-known/caldav", server.base)).unwrap().unwrap();
    let cal_id = format!("{}{CAL}", server.base);
    // The address books were looked for just now (none): not again.
    let mut pim = Pim { caldav_home: Some(home), carddav_home: Some(String::new()), dav_checked: Some(100), ..Default::default() };
    pim.ensure_defaults();
    let long = "x".repeat(125);
    let old_href = format!("{cal_id}{}.ics", "y".repeat(120));
    let etag = data
        .lock()
        .unwrap()
        .put(&format!("{CAL}{}.ics", "y".repeat(120)), &ical::write(&[event(&format!("{long}-old"), "Old", 1_800_000_000)], None, 0));
    let new = |uid: &str| StoredEvent { calendar: cal_id.clone(), event: event(uid, uid, 1_800_000_000), dirty: true, ..Default::default() };
    pim.events =
        vec![new(&format!("{long}-one")), new(&format!("{long}-two")), StoredEvent { href: old_href.clone(), etag, ..new(&format!("{long}-old")) }];
    let out = sync(&dav, USER, "imap.example", &pim, 100, Zone::UTC).unwrap();
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let hrefs: Vec<&str> = out.pushed_events.iter().map(|e| e.href.as_str()).collect();
    assert_eq!(hrefs.len(), 3);
    assert_ne!(hrefs[0], hrefs[1], "{hrefs:?}");
    assert!(hrefs.contains(&old_href.as_str()), "an item already stored keeps its address: {hrefs:?}");
    let d = data.lock().unwrap();
    for uid in ["one", "two"] {
        let on_server = d.items.values().any(|(_, v)| ical::parse(v, 0).events.iter().any(|e| e.uid == format!("{long}-{uid}")));
        assert!(on_server, "{uid} is on the server");
    }
}

/// An event whose uid holds characters a content line can't: the server's file has the uid a
/// line may hold (`ical::stored_uid`), with no control character in it, and the sync's result
/// names the uid kept here.
#[test]
fn an_odd_uid_is_stored_as_a_line_may_hold_it_but_pushed_under_its_own() {
    let server = serve();
    let data = server.data.clone();
    let dav = session(&server, PASSWORD);
    let home = dav.home_from(Kind::Calendars, &format!("{}/.well-known/caldav", server.base)).unwrap().unwrap();
    let mut pim = Pim { caldav_home: Some(home), ..Default::default() };
    pim.ensure_defaults();
    let first = sync(&dav, USER, "imap.example", &pim, 100, Zone::UTC).unwrap();
    let cal_id = format!("{}{CAL}", server.base);
    pim.calendars = first.calendars.clone().unwrap();
    let odd = "odd\u{1}uid\u{1b}-7@studio.example";
    pim.events.push(StoredEvent { calendar: cal_id, event: event(odd, "Odd", 1_800_000_000), dirty: true, ..Default::default() });
    let out = sync(&dav, USER, "imap.example", &pim, 200, Zone::UTC).unwrap();
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(out.pushed_events.len(), 1);
    assert_eq!(out.pushed_events[0].event.uid, odd, "the result names the uid kept here");
    let name = out.pushed_events[0].href.rsplit('/').next().unwrap_or_default().to_string();
    let d = data.lock().unwrap();
    let (_, file) =
        d.items.get(&format!("{CAL}{name}")).unwrap_or_else(|| panic!("{name} is on the server: {:?}", d.items.keys().collect::<Vec<_>>()));
    assert!(file.contains(&format!("UID:{}", ical::stored_uid(odd))), "{file}");
    assert!(!file.contains(odd), "no character a line can't hold is written: {file:?}");
    assert!(!file.chars().any(|c| c.is_ascii_control() && !matches!(c, '\t' | '\r' | '\n')), "{file:?}");
}

/// Address books made, renamed and deleted here go to the server first, then the books are
/// read as it has them; a contact made in a new one goes into it; one the server refuses is
/// given up, said so; one about another site's address, or a book shared with the user, is
/// never sent.
#[test]
fn address_books_are_made_renamed_and_deleted() {
    use quatrelle_model::pim::{BookChange, StoredCard};
    let server = serve();
    let data = server.data.clone();
    let dav = session(&server, PASSWORD);
    let book_home = format!("{}/dav/card/", server.base);
    let mut pim = Pim { carddav_home: Some(book_home.clone()), caldav_home: Some(String::new()), dav_checked: Some(100), ..Default::default() };
    pim.book_changes.push(BookChange::Create { name: "Clients & <friends>".into() });
    let first = sync(&dav, USER, "imap.example", &pim, 100, Zone::UTC).unwrap();
    assert!(first.errors.is_empty(), "{:?}", first.errors);
    assert_eq!(first.book_changes_done, pim.book_changes, "done, no longer waiting");
    let books = first.books.clone().unwrap();
    let made = books.iter().find(|b| b.name == "Clients & <friends>").expect("listed by the same sync").clone();
    assert!(made.id.starts_with(&book_home) && made.id.contains("/quatrelle-"), "{made:?}");
    // A contact made in it goes there.
    pim.books = books;
    pim.book_changes.clear();
    let card = Card { uid: "n1".into(), name: "Nina".into(), ..Default::default() };
    pim.cards.push(StoredCard { book: made.id.clone(), card, dirty: true, ..Default::default() });
    pim.book_changes.push(BookChange::Rename { book: made.id.clone(), name: "Clients".into() });
    let second = sync(&dav, USER, "imap.example", &pim, 200, Zone::UTC).unwrap();
    assert!(second.errors.is_empty(), "{:?}", second.errors);
    assert!(second.pushed_cards.iter().any(|c| c.href.starts_with(&made.id)), "{:?}", second.pushed_cards);
    assert!(second.books.as_ref().is_some_and(|b| b.iter().any(|b| b.id == made.id && b.name == "Clients")));
    // Deleted with its contacts: as the engine leaves it, no longer among the account's books.
    pim.book_changes = vec![BookChange::Delete { book: made.id.clone() }];
    pim.books.retain(|b| b.id != made.id);
    pim.cards.clear();
    let third = sync(&dav, USER, "imap.example", &pim, 300, Zone::UTC).unwrap();
    assert!(third.errors.is_empty(), "{:?}", third.errors);
    assert_eq!(third.book_changes_done, pim.book_changes);
    assert!(third.books.as_ref().is_some_and(|b| !b.iter().any(|b| b.id == made.id)));
    {
        let d = data.lock().unwrap();
        assert!(d.books.is_empty() && !d.items.keys().any(|k| k.starts_with(made.id.trim_start_matches(&server.base))));
    }
    // Refused for good: given up, said; another site's address and a shared book never asked.
    data.lock().unwrap().refuse_books = Some("403 Forbidden".into());
    pim.books.push(quatrelle_model::pim::BookInfo {
        id: "https://elsewhere.example/card/x/".into(),
        name: "X".into(),
        read_only: false,
        ctag: String::new(),
    });
    pim.book_changes = vec![
        BookChange::Create { name: "Golf".into() },
        BookChange::Delete { book: "https://elsewhere.example/card/x/".into() },
        BookChange::Rename { book: "ews:contacts".into(), name: "Y".into() },
    ];
    let before = data.lock().unwrap().log.len();
    let fourth = sync(&dav, USER, "imap.example", &pim, 400, Zone::UTC).unwrap();
    assert_eq!((fourth.book_changes_refused.clone(), fourth.book_changes_done.len()), (pim.book_changes.clone(), 0), "each given up");
    assert_eq!(fourth.errors.len(), 3, "{:?}", fourth.errors);
    let log = data.lock().unwrap().log[before..].to_vec();
    assert_eq!(log.iter().filter(|l| l.starts_with("MKCOL")).count(), 1, "{log:?}");
    assert!(!log.iter().any(|l| l.starts_with("DELETE") || l.starts_with("PROPPATCH")), "{log:?}");
    // Busy: kept for the next sync.
    data.lock().unwrap().refuse_books = Some("503 Busy".into());
    pim.book_changes = vec![BookChange::Create { name: "Golf".into() }];
    let fifth = sync(&dav, USER, "imap.example", &pim, 500, Zone::UTC).unwrap();
    assert!(fifth.book_changes_done.is_empty() && fifth.errors.len() == 1, "{:?}", fifth.errors);
}

/// The probe of a book deleted here: the engine takes it off the account's books at once, and
/// the sync still deletes it on the server (it was never asked: the change was given up as a
/// refusal). A refusal of the server's says so, and is told apart from what was done; a book
/// outside the account's home, or with a way up in its address, is never asked about.
#[test]
fn a_book_deleted_here_is_deleted_on_the_server() {
    use quatrelle_model::pim::{BookChange, StoredCard};
    let server = serve();
    let data = server.data.clone();
    let dav = session(&server, PASSWORD);
    let home = format!("{}/dav/card/", server.base);
    let mut pim = Pim { carddav_home: Some(home.clone()), caldav_home: Some(String::new()), dav_checked: Some(100), ..Default::default() };
    pim.book_changes.push(BookChange::Create { name: "Clients".into() });
    let first = sync(&dav, USER, "imap.example", &pim, 100, Zone::UTC).unwrap();
    let clients = first.books.clone().unwrap().into_iter().find(|b| b.name == "Clients").expect("made");
    pim.books = first.books.clone().unwrap();
    pim.book_changes.clear();
    let card = Card { uid: "c1".into(), name: "Chloé".into(), ..Default::default() };
    pim.cards.push(StoredCard { book: clients.id.clone(), card, dirty: true, ..Default::default() });
    let second = sync(&dav, USER, "imap.example", &pim, 200, Zone::UTC).unwrap();
    assert!(second.errors.is_empty() && second.pushed_cards.len() == 1, "{:?}", second.errors);
    // Deleted here: off the books and its contacts gone, as `Session::delete_book` leaves them.
    pim.books.retain(|b| b.id != clients.id);
    pim.cards.clear();
    pim.book_changes = vec![BookChange::Delete { book: clients.id.clone() }];
    let third = sync(&dav, USER, "imap.example", &pim, 300, Zone::UTC).unwrap();
    assert!(third.errors.is_empty(), "{:?}", third.errors);
    assert_eq!((third.book_changes_done.clone(), third.book_changes_refused.len()), (pim.book_changes.clone(), 0));
    assert!(data.lock().unwrap().books.is_empty(), "deleted on the server, with its card");
    assert!(third.books.unwrap().iter().all(|b| b.id != clients.id) && !third.cards.iter().any(|c| c.card.uid == "c1"));
    // Refused by the server: said, given up as refused.
    pim.book_changes = vec![BookChange::Create { name: "Golf".into() }];
    let fourth = sync(&dav, USER, "imap.example", &pim, 400, Zone::UTC).unwrap();
    let golf = fourth.books.unwrap().into_iter().find(|b| b.name == "Golf").expect("made");
    data.lock().unwrap().refuse_books = Some("403 Forbidden".into());
    pim.book_changes = vec![BookChange::Delete { book: golf.id.clone() }];
    let fifth = sync(&dav, USER, "imap.example", &pim, 500, Zone::UTC).unwrap();
    assert_eq!((fifth.book_changes_refused.clone(), fifth.book_changes_done.len()), (pim.book_changes.clone(), 0));
    assert!(fifth.errors.iter().any(|e| e.contains("403")), "{:?}", fifth.errors);
    // Outside the home, or a way up out of it: never asked.
    data.lock().unwrap().refuse_books = None;
    let before = data.lock().unwrap().log.len();
    pim.book_changes = vec![
        BookChange::Delete { book: format!("{}/dav/cal/", server.base) },
        BookChange::Delete { book: format!("{home}../cal/") },
        BookChange::Delete { book: home.clone() },
    ];
    let sixth = sync(&dav, USER, "imap.example", &pim, 600, Zone::UTC).unwrap();
    assert_eq!(sixth.book_changes_refused, pim.book_changes);
    assert!(!data.lock().unwrap().log[before..].iter().any(|l| l.starts_with("DELETE")));
}

/// A book made, the sync then failing before it could say so: asked again, it's the same
/// collection, there already — made once, not twice, and no refusal said.
#[test]
fn a_book_made_again_is_made_once() {
    use quatrelle_model::pim::BookChange;
    let server = serve();
    let data = server.data.clone();
    let dav = session(&server, PASSWORD);
    let home = format!("{}/dav/card/", server.base);
    let mut pim = Pim { carddav_home: Some(home), caldav_home: Some(String::new()), dav_checked: Some(100), ..Default::default() };
    pim.book_changes.push(BookChange::Create { name: "Clients".into() });
    let first = sync(&dav, USER, "imap.example", &pim, 100, Zone::UTC).unwrap();
    assert!(first.errors.is_empty(), "{:?}", first.errors);
    let again = sync(&dav, USER, "imap.example", &pim, 900, Zone::UTC).unwrap();
    assert!(again.errors.is_empty(), "{:?}", again.errors);
    assert_eq!((again.book_changes_done.clone(), again.book_changes_refused.len()), (pim.book_changes.clone(), 0));
    assert_eq!(data.lock().unwrap().books.len(), 1, "made once");
}

/// Review 1.8, Z3-3: a card whose picture is too big to keep here goes back to the server
/// with the server's picture, read again from its card: changed here, it doesn't lose it.
#[test]
fn a_picture_too_big_to_keep_stays_the_servers() {
    let server = serve();
    let data = server.data.clone();
    let photo = vcard::base64_encode(&vec![7u8; vcard::MAX_PHOTO + 1]);
    let card = format!("BEGIN:VCARD\r\nVERSION:3.0\r\nUID:z\r\nFN:Zoe Park\r\nPHOTO;ENCODING=b;TYPE=JPEG:{photo}\r\nEND:VCARD\r\n");
    data.lock().unwrap().put(&format!("{BOOK}z.vcf"), &card);
    let dav = session(&server, PASSWORD);
    let pim = Pim {
        carddav_home: Some(format!("{}/dav/card/", server.base)),
        caldav_home: Some(String::new()),
        dav_checked: Some(100),
        ..Default::default()
    };
    let first = sync(&dav, USER, "imap.example", &pim, 100, Zone::UTC).unwrap();
    let read = first.cards.iter().find(|c| c.card.uid == "z").unwrap().clone();
    assert!(read.card.photo.is_none() && read.card.photo_left_out && read.card.extra.is_empty(), "{:?}", read.card.extra.len());
    let mut changed = read.clone();
    changed.card.name = "Zoe Park-Lee".into();
    changed.dirty = true;
    let pim = Pim { cards: vec![changed], books: first.books.clone().unwrap(), ..pim };
    let second = sync(&dav, USER, "imap.example", &pim, 200, Zone::UTC).unwrap();
    assert!(second.errors.is_empty() && second.pushed_cards.len() == 1, "{:?}", second.errors);
    let d = data.lock().unwrap();
    let stored = &d.items.get(&format!("{BOOK}z.vcf")).unwrap().1;
    assert!(stored.contains("Zoe Park-Lee"), "{stored}");
    assert_eq!(vcard::photo_line(stored).as_deref(), Some(format!("PHOTO;ENCODING=b;TYPE=JPEG:{photo}").as_str()), "the server's picture kept");
}
