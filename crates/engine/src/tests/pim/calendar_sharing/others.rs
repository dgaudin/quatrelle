// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: someone else's Contacts and Tasks opened from an Exchange account by their
//! address — read-only, read with the next sync, their tasks kept apart where no task command
//! finds them — and closed; their calendar opened away from the calendar.

use quatrelle_model::ical::CalEvent;
use quatrelle_model::job::Job;
use quatrelle_model::pim::{CalendarInfo, DavSync, StoredCard, StoredEvent, StoredTask, Task, shared_book_id, shared_calendar_id, shared_tasks_id};
use quatrelle_model::vcard::Card;

use super::*;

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

#[test]
fn someone_elses_contacts_open_read_only_and_close() {
    let (mut s, id) = exchange("others-contacts");
    for bad in ["", "not an address", "zoe@contoso.example", "a@x.example, b@x.example"] {
        assert!(s.run("contacts.openShared", &json!({"email": bad})).is_err(), "{bad}");
    }
    s.run("contacts.openShared", &json!({"email": " Ana@Contoso.example "})).unwrap();
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::SyncDav { .. })), "read at the next sync, now");
    let book = shared_book_id("ana@contoso.example");
    let p = s.pim.get(&id).unwrap();
    assert_eq!(p.shared_books, ["ana@contoso.example"]);
    assert!(p.books.iter().any(|b| b.id == book && b.read_only), "listed at once, read-only");
    // The sync brings their contacts: none of them can be changed from here.
    let card = Card { uid: "AC1".into(), name: "Ana's client".into(), ..Default::default() };
    let mut sync = DavSync { checked: NOW, books: Some(p.books.clone()), synced_books: vec![book.clone()], ..Default::default() };
    sync.cards.push(StoredCard { book: book.clone(), href: "contact:AC1".into(), etag: "k".into(), card, dirty: false });
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(sync.clone()) });
    assert!(s.person_read_only("AC1"));
    assert!(s.run("contact.delete", &json!({"uid": "AC1"})).is_err());
    // Closed: gone, and a sync already on its way doesn't bring them back.
    s.run("contacts.closeShared", &json!({"email": "ana@contoso.example"})).unwrap();
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(sync) });
    let p = s.pim.get(&id).unwrap();
    assert!(p.shared_books.is_empty() && !p.books.iter().any(|b| b.id == book) && !p.cards.iter().any(|c| c.book == book));
    assert!(s.run("contacts.closeShared", &json!({"email": "ana@contoso.example"})).is_err());
    done(s);
}

#[test]
fn someone_elses_tasks_are_listed_apart_and_never_changed() {
    let (mut s, id) = exchange("others-tasks");
    s.run("tasks.openShared", &json!({"email": "ana@contoso.example"})).unwrap();
    let list = shared_tasks_id("ana@contoso.example");
    let theirs = StoredTask {
        href: "task:AT1".into(),
        list: list.clone(),
        task: Task { uid: "task:AT1".into(), subject: "Ana's errand".into(), ..Default::default() },
        ..Default::default()
    };
    let sync = DavSync { checked: NOW, others_tasks: Some(vec![theirs]), ..Default::default() };
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(sync.clone()) });
    // Listed under the account, read-only, with their task.
    let pane = format!("{id}|{list}");
    let l = s.task_list(&pane).expect("listed in My Tasks");
    assert!(l.read_only && l.colleague.as_deref() == Some("ana@contoso.example"));
    let shown = s.todo_for(&pane, "", false);
    assert_eq!(shown.len(), 1);
    // No task command finds it, the list can't be renamed, and it isn't in the To-Do List.
    assert!(s.run("task.complete", &json!({"uid": "task:AT1"})).is_err());
    assert!(s.run("task.delete", &json!({"uid": "task:AT1"})).is_err());
    assert!(s.run("task.update", &json!({"uid": "task:AT1", "subject": "Mine now"})).is_err());
    assert_eq!(s.task_list_change(&pane).err(), Some(crate::TaskListRefusal::Colleague));
    assert!(!s.todo_for("todo", "", true).iter().any(|t| t.uid() == "task:AT1"));
    assert!(s.pim.get(&id).unwrap().tasks.is_empty(), "never among the account's own");
    // Closed: gone.
    s.run("tasks.closeShared", &json!({"email": "ana@contoso.example"})).unwrap();
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(sync) });
    assert!(s.pim.get(&id).unwrap().others_tasks.is_empty());
    assert!(s.task_list(&pane).is_none());
    done(s);
}

#[test]
fn only_an_exchange_account_opens_someone_elses() {
    let mut s = sample_session("others-imap");
    assert!(matches!(s.run("contacts.openShared", &json!({"email": "ana@contoso.example"})), Err(CmdError::Disabled(_))));
    assert!(matches!(s.run("tasks.openShared", &json!({"email": "ana@contoso.example"})), Err(CmdError::Disabled(_))));
    done(s);
}

/// Someone's calendar opened away from the calendar (from the CLI, or by an assistant): read at
/// once, alone, as a sync of Exchange's there reads the account's own calendar only; kept from
/// one start to the next; and its appointments, set aside while the calendar isn't shown, still
/// answer `calendar.events`.
#[test]
fn someones_calendar_opened_away_from_the_calendar_is_read_at_once_and_listed() {
    let (mut s, id) = exchange("others-calendar");
    assert_ne!(s.module, crate::Module::Calendar);
    s.run("calendar.openShared", &json!({"email": "ana@contoso.example"})).unwrap();
    let cal = shared_calendar_id("ana@contoso.example");
    let jobs = s.take_jobs();
    assert!(jobs.iter().any(|j| matches!(j, Job::SyncCalendars { calendars, .. } if *calendars == [cal.clone()])), "{jobs:?}");
    let event = CalEvent { uid: "b1".into(), summary: "Budget review".into(), start: NOW + 3600, end: NOW + 7200, ..Default::default() };
    let sync = DavSync {
        checked: NOW,
        partial: true,
        calendars: Some(vec![CalendarInfo { id: cal.clone(), name: "ana@contoso.example".into(), read_only: true, ..Default::default() }]),
        synced_calendars: vec![cal.clone()],
        events: vec![StoredEvent { calendar: cal.clone(), href: "S1".into(), event, ..Default::default() }],
        ..Default::default()
    };
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(sync) });
    // Started again: kept, and its appointments set aside as the calendar isn't shown.
    let store = s.store.clone().unwrap();
    drop(s);
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW + 60, 0));
    s.take_jobs();
    let p = &s.pim[&id];
    assert_eq!(p.shared, ["ana@contoso.example"]);
    assert!(p.calendars.iter().any(|c| c.id == cal && c.read_only), "listed, read-only");
    assert!(p.events.iter().all(|e| e.calendar != cal), "set aside");
    let span = json!({"from": (NOW).to_string(), "to": (NOW + 86_400).to_string()});
    let events = s.run("calendar.events", &span).unwrap();
    let ours: Vec<&Value> = events.as_array().unwrap().iter().filter(|e| e["calendar"] == json!(cal)).collect();
    assert_eq!(ours.len(), 1, "{events}");
    assert_eq!(ours[0]["summary"], "Budget review");
    done(s);
}

/// Two organisations' accounts, and one of Microsoft 365's between them.
fn three_accounts(name: &str) -> (Session, [String; 3]) {
    let (mut s, first) = exchange(name);
    let mut add = |email: &str| {
        let p = json!({"email": email, "password": "pw", "ews": "https://mail.example.org/EWS/Exchange.asmx"});
        s.run("account.add", &p).unwrap()["account"].as_str().unwrap().to_string()
    };
    let (cloud, second) = (add("zoe@studio.example"), add("zoe@example.org"));
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == cloud) {
        a.config.graph = Some(quatrelle_model::GRAPH_URL.into());
        a.config.ews = None;
    }
    s.take_jobs();
    (s, [first, cloud, second])
}

/// A colleague of the second account's organisation: only its server is asked, and only that
/// account has their calendar, contacts and tasks. The same address open in two accounts: the one
/// closed is the one said, the first that has it otherwise.
#[test]
fn what_is_opened_with_an_account_is_asked_of_it_and_closed_in_it() {
    let (mut s, [first, cloud, second]) = three_accounts("others-second-account");
    let can = |s: &Session, folders: bool| s.sharing_accounts(folders).map(|a| a.config.id.clone()).collect::<Vec<_>>();
    assert_eq!(can(&s, false), [first.clone(), cloud.clone(), second.clone()]);
    assert_eq!(can(&s, true), [first.clone(), second.clone()], "Microsoft 365 gives no one else's contacts nor tasks");
    for (what, can) in [("calendar", true), ("contacts", false), ("tasks", false)] {
        let done = s.run(&format!("{what}.openShared"), &json!({"account": cloud, "email": "bo@studio.example"}));
        assert_eq!(done.is_ok(), can, "{what}: {done:?}");
    }
    let open = |s: &Session, what: &str, account: &str| {
        let p = s.pim.get(account).cloned().unwrap_or_default();
        !match what {
            "calendar" => p.shared,
            "contacts" => p.shared_books,
            _ => p.shared_tasks,
        }
        .is_empty()
    };
    for what in ["calendar", "contacts", "tasks"] {
        let (opened, closed) = (format!("{what}.openShared"), format!("{what}.closeShared"));
        s.take_jobs();
        s.run(&opened, &json!({"account": second, "email": "ana@example.org"})).unwrap();
        assert!(open(&s, what, &second) && !open(&s, what, &first), "{what}");
        let jobs = s.take_jobs();
        assert!(jobs.iter().any(|j| j.account() == second), "{what}: {jobs:?}");
        assert!(!jobs.iter().any(|j| j.account() == first), "{what}: the first isn't asked: {jobs:?}");
        s.run(&opened, &json!({"email": "ana@example.org"})).unwrap();
        assert!(open(&s, what, &first), "{what}: said without an account, the first's, as ever");
        s.run(&closed, &json!({"account": second, "email": "Ana@example.org"})).unwrap();
        assert!(!open(&s, what, &second) && open(&s, what, &first), "{what}: the other stays");
        assert!(s.run(&closed, &json!({"account": second, "email": "ana@example.org"})).is_err(), "{what}: not open there any more");
        s.run(&closed, &json!({"email": "ana@example.org"})).unwrap();
        assert!(!open(&s, what, &first), "{what}");
    }
    done(s);
}

/// A server that doesn't know them: what's said names the account asked. Words like it about
/// someone not opened there are said as any other error is.
#[test]
fn a_refusal_names_the_account_asked() {
    let (mut s, id) = exchange("others-refusal-said");
    for what in ["calendar", "contacts", "tasks"] {
        s.run(&format!("{what}.openShared"), &json!({"email": "ana@example.org"})).unwrap();
    }
    let why = "the server refused: The SMTP address has no mailbox associated with it.";
    let errors = ["ana@example.org's calendar", "ana@example.org's contacts", "ana@example.org's tasks", "bo@example.org's calendar"]
        .map(|x| format!("{x}: {why}"));
    // (Three are said at once.)
    for some in errors.chunks(2) {
        s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(DavSync { checked: NOW, errors: some.to_vec(), ..Default::default() }) });
    }
    let said: Vec<&str> = s.notices.iter().filter(|n| n.error).map(|n| n.text.as_str()).collect();
    let with = |what: &str| format!("ana@example.org's {what}, asked for with the account zoe@contoso.example: {why}");
    assert_eq!(said, [with("calendar"), with("contacts"), with("tasks"), format!("calendars, contacts and tasks: {}", errors[3])]);
    assert_eq!(s.notices.iter().filter(|n| n.error).count(), 4);
    done(s);
}

/// A name typed where the account is shown is looked up in that one's directory alone: a Microsoft
/// 365 account has none here, and the first Exchange one isn't asked in its place, as it is for a
/// message's.
#[test]
fn a_name_goes_to_the_directory_of_the_account_shown() {
    let (mut s, [first, cloud, second]) = three_accounts("others-directory");
    let asked = |s: &mut Session, name: &'static str, account: &str| {
        let field = crate::FieldId { window: 1 << 40, name };
        s.people_resolve(field, Some(account), field.accepts(), Some("Dupont")).unwrap();
        let of = s.take_jobs().into_iter().filter(|j| matches!(j, Job::SearchDirectory { .. })).map(|j| j.account().to_string()).collect::<Vec<_>>();
        s.forget_people_field(field);
        of
    };
    for name in ["calendar", "mailbox"] {
        assert!(asked(&mut s, name, &cloud).is_empty(), "{name}: asked of no one");
    }
    assert_eq!(asked(&mut s, "calendar", &second), [second]);
    assert_eq!(asked(&mut s, "required", &cloud), [first], "a meeting's guests: as before");
    done(s);
}
