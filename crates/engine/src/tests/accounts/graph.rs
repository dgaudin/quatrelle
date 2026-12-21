// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An organisation that turned sending over SMTP off (issue #403): Microsoft Graph is offered
//! once while Quatrelle runs, and the account moving to it takes its Outbox along, and what's
//! being written from it, each Outbox message handed over once, after a new start too.

use super::*;
use quatrelle_model::MICROSOFT_SMTP_CLOSED;
use quatrelle_store::OutboxItem;

fn turned_off() -> String {
    format!(
        "{MICROSOFT_SMTP_CLOSED}: permanent error (535): 5.7.139 Authentication unsuccessful, SmtpClientAuthentication is disabled for the Tenant."
    )
}

fn session(store: &Store) -> Session {
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    s.oauth_available = vec!["microsoft".into()];
    s
}

fn add(s: &mut Session, params: serde_json::Value) -> String {
    s.run("account.add", &params).unwrap()["account"].as_str().unwrap().to_string()
}

/// Queued or not sent for that reason, an account that can move to Graph is offered it once
/// while Quatrelle runs; none is asked for its password. Another refusal, an account that isn't
/// Microsoft's, or a copy without Microsoft's sign-in: not offered.
#[test]
fn sending_turned_off_offers_graph_once() {
    let store = temp("graph-offered");
    let mut s = session(&store);
    let zoe = add(&mut s, json!({"email": "zoe@hotmail.com", "oauth": "microsoft"}));
    let ann = add(&mut s, json!({"email": "ann@studio.example", "password": "pw"}));
    let bo = add(&mut s, json!({"email": "bo@outlook.com", "password": "pw"}));
    s.apply(Event::Queued { account: ann.clone(), id: 1, error: turned_off() });
    s.apply(Event::Queued { account: zoe.clone(), id: 2, error: "sign-in failed: 535 5.7.8 Username and Password not accepted".into() });
    assert!(s.ask_graph.is_empty(), "{:?}", s.ask_graph);
    s.apply(Event::Queued { account: zoe.clone(), id: 3, error: turned_off() });
    s.apply(Event::SendFailed { account: zoe.clone(), id: 4, error: turned_off(), unconfirmed: false });
    assert_eq!(s.ask_graph, [zoe.as_str()]);
    s.ask_graph.clear();
    s.apply(Event::Queued { account: zoe.clone(), id: 5, error: turned_off() });
    assert!(s.ask_graph.is_empty(), "asked again");
    assert!(s.ask_password.is_empty(), "{:?}", s.ask_password);
    // A Microsoft account with a password could move, in a copy that signs in with Microsoft.
    s.oauth_available.clear();
    s.apply(Event::Queued { account: bo.clone(), id: 6, error: turned_off() });
    assert!(s.ask_graph.is_empty(), "{:?}", s.ask_graph);
    s.oauth_available = vec!["microsoft".into()];
    s.apply(Event::Queued { account: bo.clone(), id: 7, error: turned_off() });
    assert_eq!(s.ask_graph, [bo]);
    let _ = std::fs::remove_dir_all(store.root());
}

/// The account alone (the id the new one would take is its own): moving to Graph keeps its
/// Outbox's files for the network side to hand over once its connections are over, ahead of the
/// new account's sign-in; the message being written stays open, the new account's. Closed before
/// the move ends, the next start hands it over again; once it's done, never again.
#[test]
fn moving_to_graph_takes_the_outbox_and_the_mail_being_written_along() {
    let store = temp("graph-outbox");
    let mut s = session(&store);
    let zoe = add(&mut s, json!({"email": "zoe@hotmail.com", "oauth": "microsoft", "name": "Zoe"}));
    let item = OutboxItem { id: 7, from: "zoe@hotmail.com".into(), recipients: vec!["ana@contoso.example".into()], ..Default::default() };
    store.outbox_add(&zoe, &item, b"Subject: Lunch\r\n\r\nAt one?\r\n").unwrap();
    s.apply(Event::Queued { account: zoe.clone(), id: 7, error: turned_off() });
    s.run("mail.new", &json!({})).unwrap();
    let writing = s.compose.as_ref().map(|c| (c.id, c.account.clone()));
    assert_eq!(writing.as_ref().map(|w| w.1.as_str()), Some(zoe.as_str()));
    s.run("account.rename", &json!({"account": zoe, "name": "Band"})).unwrap();
    s.take_jobs();
    let new = s.run("account.useGraph", &json!({"account": zoe})).unwrap()["account"].as_str().unwrap().to_string();
    assert_eq!(s.account(&new).unwrap().shown_name(), "Band", "still called what the user calls it");
    assert_ne!(new, zoe, "the new account took the old one's id: its files are the old one's");
    let jobs = s.take_jobs();
    let at = |f: &dyn Fn(&Job) -> bool| jobs.iter().position(f);
    let handed = at(&|j| matches!(j, Job::HandOverOutbox { from, to } if *from == zoe && *to == new));
    let signing = at(&|j| matches!(j, Job::SignIn { account } if account.id == new));
    assert!(handed.is_some() && handed < signing, "{jobs:?}");
    assert!(!jobs.iter().any(|j| matches!(j, Job::Remove { .. })), "{jobs:?}");
    assert!(!jobs.iter().any(|j| matches!(j, Job::RevokeSignIn { .. })), "the sign-in goes on with the account it became: {jobs:?}");
    assert_eq!(store.outbox(&zoe).len(), 1, "the old Outbox went before it was handed over");
    assert_eq!(s.compose.as_ref().map(|c| (c.id, c.account.clone())), writing.map(|(id, _)| (id, new.clone())), "the message being written");
    // An account added meanwhile takes neither id.
    let ann = add(&mut s, json!({"email": "ann@studio.example", "password": "pw"}));
    assert!(ann != zoe && ann != new, "{ann}");
    // Closed before the move: the next start hands it over again, before the new account starts.
    drop(s);
    let mut s = session(&store);
    let jobs = s.take_jobs();
    let handed = jobs.iter().position(|j| matches!(j, Job::HandOverOutbox { from, to } if *from == zoe && *to == new));
    let starting = jobs.iter().position(|j| j.account() == new && !matches!(j, Job::HandOverOutbox { .. }));
    assert!(handed.is_some() && (starting.is_none() || handed < starting), "{jobs:?}");
    // Not all of it moved: said, and tried again at the next start.
    s.apply(Event::OutboxHandedOver { account: new.clone(), from: zoe.clone(), moved: 0, error: Some("the disk is full".into()) });
    assert!(s.notices.last().is_some_and(|n| n.text.contains("the disk is full")), "{:?}", s.notices.last());
    drop(s);
    let mut s = session(&store);
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::HandOverOutbox { .. })), "not tried again");
    // Handed over: the new account sends it, and no start hands it over again.
    assert_eq!(store.outbox_hand_over(&zoe, &new).unwrap(), 1);
    s.apply(Event::OutboxHandedOver { account: new.clone(), from: zoe.clone(), moved: 1, error: None });
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::FlushOutbox { account } if *account == new)));
    assert_eq!(s.outbox.iter().filter(|(a, _)| *a == new).count(), 1, "{:?}", s.outbox);
    drop(s);
    let mut s = session(&store);
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::HandOverOutbox { .. })), "handed over again");
    let _ = std::fs::remove_dir_all(store.root());
}

/// Moved to Microsoft Graph, an account brings what's kept on this computer alone: its events,
/// contacts, tasks, notes and subscribed calendars were thrown away with the old account.
#[test]
fn moving_to_graph_keeps_whats_on_this_computer() {
    let store = temp("graph-keeps-pim");
    let mut s = session(&store);
    let zoe = add(&mut s, json!({"email": "zoe@example.com", "oauth": "microsoft"}));
    s.run("event.create", &json!({"account": zoe, "summary": "Dentist", "start": "2026-12-10T12:00", "end": "2026-12-10T13:00"})).unwrap();
    s.run("contact.create", &json!({"account": zoe, "name": "Ana"})).unwrap();
    s.run("task.create", &json!({"account": zoe, "subject": "Water the plants"})).unwrap();
    s.run("note.create", &json!({"account": zoe, "text": "Remember"})).unwrap();
    let r = s.run("calendar.subscribe", &json!({"account": zoe, "url": "https://holidays.example/de.ics"})).unwrap();
    let web = r["calendar"].as_str().unwrap().to_string();
    s.pim_mut(&zoe).events.push(quatrelle_model::pim::StoredEvent {
        calendar: web.clone(),
        event: quatrelle_model::ical::CalEvent { uid: "holiday".into(), start: NOW, end: NOW + 3600, ..Default::default() },
        ..Default::default()
    });
    let new = s.run("account.useGraph", &json!({"account": zoe})).unwrap()["account"].as_str().unwrap().to_string();
    // Kept in its file too, as the next start's account reads it.
    drop(s);
    let s = session(&store);
    let p = &s.pim[&new];
    assert!(
        p.events.iter().any(|e| e.event.summary == "Dentist" && e.calendar == quatrelle_model::pim::LOCAL),
        "{:?}",
        p.events.iter().map(|e| (&e.event.summary, &e.calendar)).collect::<Vec<_>>()
    );
    assert!(p.events.iter().any(|e| e.calendar == web), "web event: {:?}", p.events.iter().map(|e| &e.calendar).collect::<Vec<_>>());
    assert!(p.calendars.iter().any(|c| c.id == web), "web calendar: {:?}", p.calendars.iter().map(|c| &c.id).collect::<Vec<_>>());
    assert_eq!(p.subscribed.len(), 1, "subscribed: {:?}", p.subscribed);
    assert_eq!((p.cards.len(), p.tasks.len(), p.notes.len()), (1, 1, 1), "{:?}", (p.cards.len(), p.tasks.len(), p.notes.len()));
    let _ = std::fs::remove_dir_all(store.root());
}

/// The task lists and address books made on an account that keeps them on this computer (one
/// connected over IMAP) go with it to Microsoft Graph, with their tasks and contacts: this
/// computer had the only copy, and the old account's files go once the move is done.
#[test]
fn moving_to_graph_keeps_the_lists_and_books_made_here() {
    let store = temp("graph-keeps-lists");
    let mut s = session(&store);
    let zoe = add(&mut s, json!({"email": "zoe@example.com", "oauth": "microsoft"}));
    let list = s.run("taskList.create", &json!({"account": zoe, "name": "Garden"})).unwrap()["list"].as_str().unwrap().to_string();
    s.run("task.create", &json!({"list": list, "subject": "Prune the roses"})).unwrap();
    let book = s.run("book.create", &json!({"account": zoe, "name": "Family"})).unwrap()["book"].as_str().unwrap().to_string();
    let uid = s.run("contact.create", &json!({"account": zoe, "name": "Grandma"})).unwrap()["uid"].as_str().unwrap().to_string();
    s.run("contact.move", &json!({"uid": uid, "book": book})).unwrap();
    let own = s.pim[&zoe].task_lists.iter().find(|l| l.name == "Garden").map(|l| l.id.clone()).unwrap();
    assert!(quatrelle_model::pim::is_local_task_list(&own) && quatrelle_model::pim::is_local_book(&book), "{own} {book}");
    let new = s.run("account.useGraph", &json!({"account": zoe})).unwrap()["account"].as_str().unwrap().to_string();
    drop(s);
    let s = session(&store);
    let p = &s.pim[&new];
    let lists: Vec<(&str, &str)> = p.task_lists.iter().map(|l| (l.id.as_str(), l.name.as_str())).collect();
    assert_eq!(lists, [(own.as_str(), "Garden")], "the list made here");
    let tasks: Vec<(&str, &str)> = p.tasks.iter().map(|t| (t.task.subject.as_str(), t.list.as_str())).collect();
    assert_eq!(tasks, [("Prune the roses", own.as_str())], "its task");
    assert!(p.books.iter().any(|b| b.id == book && b.name == "Family"), "the book made here: {:?}", p.books);
    let cards: Vec<(&str, &str)> = p.cards.iter().map(|c| (c.card.name.as_str(), c.book.as_str())).collect();
    assert_eq!(cards, [("Grandma", book.as_str())], "its contact");
    let _ = std::fs::remove_dir_all(store.root());
}

/// A move to Microsoft Graph keeps the account's certificate, its own OpenPGP key and the
/// people's keys it learnt (upstream 2895c556f: only the public side went along, and the
/// keychain lost the secret parts, so it couldn't sign, seal a draft or open mail encrypted to
/// them): no secret part is asked to be forgotten, and the account it becomes has them, on disk
/// too.
#[test]
fn moving_to_graph_keeps_the_certificate_and_the_keys() {
    use quatrelle_model::job::{PgpChange, PgpWork};
    let store = temp("graph-keys");
    let mut s = session(&store);
    let zoe = add(&mut s, json!({"email": "zoe@hotmail.com", "oauth": "microsoft"}));
    let p12 = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../smime/testdata/riley-aes.p12")).unwrap();
    let chain = quatrelle_smime::read_p12(&p12, "secret").unwrap().chain;
    s.apply(Event::Identity { account: zoe.clone(), chain, older: Vec::new(), for_reading: false, error: None });
    let rng = &mut rand_core::UnwrapErr(getrandom::SysRng);
    let own = quatrelle_pgp::generate("Zoe", "zoe@hotmail.com", NOW, rng).unwrap();
    let changed = Some(PgpChange::Made { fingerprint: own.info.fingerprint.clone() });
    s.apply(Event::PgpKeys { account: zoe.clone(), keys: vec![own.public.clone()], changed, error: None });
    let bo = quatrelle_pgp::generate("Bo", "bo@studio.example", NOW, rng).unwrap();
    s.run("pgp.importPublic", &json!({"data": bo.public, "account": zoe})).unwrap();
    assert!(s.identity(&zoe).is_some() && s.pgp_active(&zoe));
    s.take_jobs();
    let new = s.run("account.useGraph", &json!({"account": zoe})).unwrap()["account"].as_str().unwrap().to_string();
    let jobs = s.take_jobs();
    assert!(!jobs.iter().any(|j| matches!(j, Job::Pgp { work: PgpWork::Forget { .. }, .. })), "a secret part asked to be forgotten: {jobs:?}");
    assert!(s.identity(&new).is_some(), "its certificate");
    assert!(s.pgp_active(&new), "its OpenPGP key");
    assert!(s.person_key(&new, "bo@studio.example").is_some(), "the people's keys");
    let again = session(&store);
    assert!(again.identity(&new).is_some() && again.pgp_active(&new), "on disk");
    assert!(again.person_key(&new, "bo@studio.example").is_some(), "on disk");
    let _ = std::fs::remove_dir_all(store.root());
}
