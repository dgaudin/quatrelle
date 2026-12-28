// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: what's dropped because the server no longer has it is kept, as Outlook keeps
//! it in Sync Issues › Conflicts (the owner's decision, 03/11): a mailbox on this computer,
//! made at the first one, with one message for each, the version that was here attached.

use quatrelle_model::ical::CalEvent;
use quatrelle_model::pim::{BookInfo, CalendarInfo, DavSync, StoredCard, StoredEvent, StoredTask, Task};
use quatrelle_model::vcard::{Card, Typed};

use super::*;
use crate::session::pim::{CONFLICTS, SYNC_ISSUES};

const MINE: &str = "ews:calendar";

fn exchange(name: &str) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s
        .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    (s, id)
}

/// The messages in Sync Issues › Conflicts, with their sources.
fn conflicts(s: &Session) -> Vec<(String, Vec<u8>)> {
    let store = s.store.as_ref().unwrap();
    let st = store.load_folder(SYNC_ISSUES, CONFLICTS).unwrap_or_default();
    st.messages.iter().map(|m| (m.subject.clone(), store.read_body(&m.key).unwrap_or_default())).collect()
}

/// The one attachment of a message: its name and its text.
fn attached(raw: &[u8]) -> (String, String) {
    let p = crate::mime::parse(raw).unwrap();
    assert_eq!(p.attachments.len(), 1, "{:?}", p.attachments);
    let a = &p.attachments[0];
    let data = crate::mime::attachment_data(raw, a.index).unwrap();
    (a.name.clone(), String::from_utf8(data).unwrap())
}

#[test]
fn an_appointment_dropped_is_kept_in_sync_issues_conflicts() {
    let (mut s, id) = exchange("conflicts-event");
    assert!(s.account(SYNC_ISSUES).is_none(), "nothing shown before the first");
    let start = 1_792_400_400;
    let test = StoredEvent {
        calendar: MINE.into(),
        href: "GONE1".into(),
        etag: "ck".into(),
        event: CalEvent { uid: "test-1".into(), summary: "test".into(), location: "Bureau".into(), start, end: start + 1800, ..Default::default() },
        dirty: true,
        ..Default::default()
    };
    {
        let p = s.pim_mut(&id);
        p.calendars = vec![CalendarInfo { id: MINE.into(), name: "Calendar".into(), ..Default::default() }];
        p.events = vec![test.clone()];
    }
    let server = |gone: &[&str]| DavSync {
        calendars: Some(vec![CalendarInfo { id: MINE.into(), name: "Calendar".into(), ..Default::default() }]),
        synced_calendars: vec![MINE.into()],
        gone_events: gone.iter().map(|g| (*g).to_string()).collect(),
        ..Default::default()
    };
    s.apply_dav(&id, &server(&["GONE1"]));
    assert!(s.pim[&id].events.is_empty());
    let a = s.account(SYNC_ISSUES).expect("made at the first");
    assert!(a.is_local() && a.folders.iter().any(|f| f.path == CONFLICTS));
    let kept = conflicts(&s);
    assert_eq!(kept.len(), 1);
    assert!(kept[0].0.starts_with("test — deleted on the server ("), "{}", kept[0].0);
    let (name, ics) = attached(&kept[0].1);
    assert!(name.ends_with(".ics"), "{name}");
    assert!(ics.contains("METHOD:PUBLISH"), "{ics}");
    let back = quatrelle_model::ical::parse(&ics, 0).events;
    assert_eq!(back.len(), 1);
    assert_eq!((back[0].uid.as_str(), back[0].summary.as_str(), back[0].location.as_str(), back[0].start), ("test-1", "test", "Bureau", start));
    assert!(s.notices.iter().any(|n| n.text.starts_with("test: ") && n.text.contains("Sync Issues › Conflicts")), "the banner says where");
    // The next sync adds nothing; the mailbox here is never synced.
    s.apply_dav(&id, &server(&[]));
    assert_eq!(conflicts(&s).len(), 1);
    assert!(!s.take_jobs().iter().any(|j| j.account() == SYNC_ISSUES));
    let store = s.store.clone().unwrap();
    let mut again = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    assert!(again.account(SYNC_ISSUES).is_some(), "kept");
    assert!(!again.take_jobs().iter().any(|j| j.account() == SYNC_ISSUES), "no worker for it");
    done(s);
}

#[test]
fn a_task_dropped_is_kept_in_sync_issues_conflicts() {
    let (mut s, id) = exchange("conflicts-task");
    let task = StoredTask {
        href: "task:T1".into(),
        task: Task { uid: "task:T1".into(), subject: "Devis Martin".into(), notes: "Relancer".into(), ..Default::default() },
        dirty: true,
        ..Default::default()
    };
    s.pim_mut(&id).tasks = vec![task];
    let read = |gone: &[&str]| DavSync { tasks: Some(Vec::new()), gone_tasks: gone.iter().map(|g| (*g).to_string()).collect(), ..Default::default() };
    s.apply_dav(&id, &read(&["task:T1"]));
    let kept = conflicts(&s);
    assert_eq!(kept.len(), 1);
    assert!(kept[0].0.starts_with("Devis Martin — deleted on the server ("), "{}", kept[0].0);
    let (name, ics) = attached(&kept[0].1);
    assert!(name.ends_with(".ics") && ics.contains("BEGIN:VTODO") && ics.contains("SUMMARY:Devis Martin"), "{name}: {ics}");
    s.apply_dav(&id, &read(&[]));
    assert_eq!(conflicts(&s).len(), 1, "nothing added");
    done(s);
}

/// A change the server's copy won over (changed there in a way that can't go with it, or
/// refused): the server's copy takes its place, as in Outlook's cached mode, and the version
/// that was here is kept in Sync Issues › Conflicts, said. The meeting message that waited for
/// that change isn't sent with the server's copy: it goes, said unsent; a cancellation waiting
/// for an item to be deleted waits on.
#[test]
fn a_change_the_server_kept_its_version_over_is_set_aside() {
    let (mut s, id) = exchange("conflicts-set-aside");
    let start = 1_792_400_400;
    let mine = CalEvent { uid: "m-1".into(), summary: "Planning".into(), location: "Room 2".into(), start, end: start + 1800, ..Default::default() };
    let theirs = CalEvent { location: "Room 4".into(), sequence: 1, start: start - 3600, end: start - 1800, ..mine.clone() };
    {
        let p = s.pim_mut(&id);
        p.calendars = vec![CalendarInfo { id: MINE.into(), name: "Calendar".into(), ..Default::default() }];
        p.events =
            vec![StoredEvent { calendar: MINE.into(), href: "M1".into(), etag: "a".into(), event: mine.clone(), dirty: true, ..Default::default() }];
        let waiting = |method: &str, href: &str| quatrelle_model::pim::Notice {
            uid: "m-1".into(),
            method: method.into(),
            event: mine.clone(),
            href: href.into(),
            ..Default::default()
        };
        p.notices = vec![waiting("UPDATE", ""), waiting("CANCEL", "OLD")];
    }
    let sync = DavSync {
        calendars: Some(vec![CalendarInfo { id: MINE.into(), name: "Calendar".into(), ..Default::default() }]),
        synced_calendars: vec![MINE.into()],
        events: vec![StoredEvent { calendar: MINE.into(), href: "M1".into(), etag: "b".into(), event: theirs.clone(), ..Default::default() }],
        refused_changes: vec![quatrelle_model::pim::RefusedChange { uid: "m-1".into(), recurrence_id: None, calendar: MINE.into() }],
        set_aside: vec![quatrelle_model::pim::RefusedChange { uid: "m-1".into(), recurrence_id: None, calendar: MINE.into() }],
        ..Default::default()
    };
    s.apply_dav(&id, &sync);
    let here: Vec<&StoredEvent> = s.pim[&id].events.iter().collect();
    assert!(here.len() == 1 && here[0].event == theirs && here[0].etag == "b" && !here[0].dirty, "{here:?}");
    let kept = conflicts(&s);
    assert_eq!(kept.len(), 1);
    assert!(kept[0].0.starts_with("Planning — the server kept its version ("), "{}", kept[0].0);
    let (_, ics) = attached(&kept[0].1);
    let back = quatrelle_model::ical::parse(&ics, 0).events;
    assert_eq!((back[0].location.as_str(), back[0].start), ("Room 2", start), "the version that was here");
    let said: Vec<&str> = s.notices.iter().map(|n| n.text.as_str()).collect();
    assert!(said.iter().any(|t| t.starts_with("Planning: the server kept its own version") && t.contains("Sync Issues › Conflicts")), "{said:?}");
    assert!(said.contains(&"Planning: the meeting message waiting for this change wasn't sent"), "{said:?}");
    let waiting: Vec<&str> = s.pim[&id].notices.iter().map(|n| n.method.as_str()).collect();
    assert_eq!(waiting, ["CANCEL"]);
    // The next sync, nothing more.
    s.apply_dav(&id, &DavSync { synced_calendars: vec![MINE.into()], events: sync.events.clone(), ..Default::default() });
    assert_eq!(conflicts(&s).len(), 1);
    done(s);
}

/// A contact changed here and on the server, or deleted there: the server wins as for an
/// appointment. Its copy, read in the same sync, takes the place of the one changed here, or the
/// contact goes; the version that was here is kept in Sync Issues › Conflicts as a contact file,
/// to open to put it back.
#[test]
fn a_contact_the_server_won_over_is_kept_in_sync_issues_conflicts() {
    let (mut s, id) = exchange("conflicts-card");
    let book = "https://dav.example.com/card/main/";
    let card = |uid: &str, name: &str, email: &str| Card {
        uid: uid.into(),
        name: name.into(),
        emails: vec![Typed { value: email.into(), kind: String::new() }],
        ..Default::default()
    };
    let stored = |card: Card, etag: &str, dirty: bool| StoredCard {
        book: book.into(),
        href: format!("{book}{}.vcf", card.uid),
        etag: etag.into(),
        card,
        dirty,
    };
    let books = vec![BookInfo { id: book.into(), name: "Clients".into(), ..Default::default() }];
    {
        let p = s.pim_mut(&id);
        p.books.clone_from(&books);
        p.cards = vec![stored(card("zoe", "Zoe P.", "zoe@here.example"), "a", true), stored(card("max", "Max R.", "max@here.example"), "a", true)];
    }
    let theirs = stored(card("zoe", "Zoe Park", "zoe@new.example"), "b", false);
    let sync = DavSync {
        books: Some(books.clone()),
        synced_books: vec![book.into()],
        cards: vec![theirs.clone()],
        cards_set_aside: vec![(book.into(), "zoe".into())],
        gone_cards: vec![format!("{book}max.vcf")],
        ..Default::default()
    };
    s.apply_dav(&id, &sync);
    assert_eq!(s.pim[&id].cards, std::slice::from_ref(&theirs), "the server's copy in place of the one changed here");
    let kept = conflicts(&s);
    assert_eq!(kept.len(), 2);
    let zoe = kept.iter().find(|k| k.0.starts_with("Zoe P. — the server kept its version (")).expect("Zoe's copy");
    let (name, vcf) = attached(&zoe.1);
    assert_eq!(name, "Zoe P.vcf");
    assert!(vcf.contains("BEGIN:VCARD") && vcf.contains("zoe@here.example"), "the version that was here: {vcf}");
    assert!(kept.iter().any(|k| k.0.starts_with("Max R. — deleted on the server (")), "{:?}", kept.iter().map(|k| &k.0).collect::<Vec<_>>());
    let said: Vec<&str> = s.notices.iter().map(|n| n.text.as_str()).collect();
    assert!(said.iter().any(|t| t.starts_with("Zoe P.: the server kept its own version")), "{said:?}");
    // The next sync, nothing more.
    s.apply_dav(&id, &DavSync { books: Some(books), synced_books: vec![book.into()], cards: vec![theirs], ..Default::default() });
    assert_eq!(conflicts(&s).len(), 2);
    done(s);
}
