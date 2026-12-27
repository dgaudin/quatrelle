// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a message asks of its sending, on Exchange and Microsoft 365: its sensitivity, its expiry,
//! a delivery receipt, and where its copy goes. It goes once whatever becomes of its copy, and a
//! copy that isn't where the user wants it is said.

use super::*;
use quatrelle_model::job::{COPY_IN_SENT, COPY_STAYED};

const EXPIRES: i64 = 1_800_000_000;

/// Message `id` as written with a sensitivity and an expiry.
fn marked(acc: &AccountConfig, id: u64) -> Vec<u8> {
    let mut raw = b"Sensitivity: Company-Confidential\r\nExpires: Fri, 15 Jan 2027 08:00:00 +0000\r\n".to_vec();
    raw.extend(message(acc, id));
    raw
}

fn asks(receipt: bool, copy: SentCopy) -> SendOptions {
    SendOptions { delivery_receipt: receipt, copy }
}

/// The rig with a folder "Projects" beside its own.
fn rig(what: &str, script: impl FnOnce(&mut fake_graph::Data)) -> Rig {
    if what == "ews" {
        return Rig::ews(|d| {
            d.folder("Projects", None, None, "IPF.Note");
        });
    }
    Rig::graph(|d| {
        d.folder("Projects", None, None);
        script(d);
    })
}

/// The messages in the server's folder of this name.
fn named(rig: &Rig, name: &str) -> usize {
    match &rig.fake {
        Fake::Ews(s) => {
            let d = s.data.lock().unwrap();
            let f = d.folders.iter().find(|f| f.name == name).map(|f| f.id.clone()).unwrap();
            d.items.iter().filter(|i| i.folder == f).count()
        }
        Fake::Graph(s) => {
            let d = s.data.lock().unwrap();
            let f = d.folders.iter().find(|f| f.name == name).map(|f| f.id.clone()).unwrap();
            d.messages.iter().filter(|m| m.folder == f).count()
        }
    }
}

fn notices(events: &[Event]) -> Vec<String> {
    events.iter().filter_map(|e| if let Event::Notice { message, .. } = e { Some(message.clone()) } else { None }).collect()
}

/// Message 7 sent from its window with `options`: what was said.
fn sent_with(rig: &Rig, raw: &[u8], options: SendOptions) -> Vec<Event> {
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let mut w = connected(rig, &store, &pool);
    w.send(7, raw, &rig.acc.email.clone(), &["zoe@studio.example".to_string()], None, options);
    w.flush_outbox();
    said(&pool)
}

/// Exchange takes them as its own fields; Graph, whose `sendMail` has none beside the source, by a
/// draft given them, then sent.
#[test]
fn what_a_message_asks_for_reaches_the_server_in_its_own_fields() {
    let ews = rig("ews", |_| {});
    sent_with(&ews, &marked(&ews.acc, 7), asks(true, SentCopy::Usual));
    let Fake::Ews(s) = &ews.fake else { panic!() };
    let asked = s.data.lock().unwrap().asked.clone();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].receipt);
    assert_eq!((asked[0].sensitivity.as_str(), asked[0].expires.as_str()), ("Confidential", utc(EXPIRES).as_str()));
    assert_eq!((ews.sent(), ews.in_folder("sentitems").len()), (1, 1));

    let graph = rig("graph", |_| {});
    sent_with(&graph, &marked(&graph.acc, 7), asks(true, SentCopy::Usual));
    let Fake::Graph(s) = &graph.fake else { panic!() };
    let d = s.data.lock().unwrap();
    assert_eq!(d.options.receipts.len(), 1);
    let given: Vec<(&str, &str)> = d.options.given.iter().map(|(_, tag, v)| (tag.as_str(), v.as_str())).collect();
    assert_eq!(given, [("integer 0x0036", "3"), ("systemtime 0x0015", utc(EXPIRES).as_str())]);
    drop(d);
    assert_eq!((graph.sent(), graph.in_folder("sentitems").len(), graph.in_folder("drafts").len()), (1, 1, 0));
}

/// A message that asks for nothing goes as before: nothing of it is said.
#[test]
fn a_plain_message_says_nothing_of_them() {
    let ews = rig("ews", |_| {});
    sent_with(&ews, &message(&ews.acc, 7), SendOptions::default());
    let Fake::Ews(s) = &ews.fake else { panic!() };
    let asked = s.data.lock().unwrap().asked.clone();
    assert_eq!((asked[0].receipt, asked[0].sensitivity.as_str(), asked[0].expires.as_str()), (false, "", ""));
    let graph = rig("graph", |_| {});
    sent_with(&graph, &message(&graph.acc, 7), SendOptions::default());
    let Fake::Graph(s) = &graph.fake else { panic!() };
    let d = s.data.lock().unwrap();
    assert!(d.options.receipts.is_empty() && d.options.given.is_empty() && d.sent.len() == 1);
}

/// A message in the server's Inbox.
fn received(rig: &Rig, raw: &[u8]) {
    const AT: &str = "2026-12-17T08:00:00Z";
    match &rig.fake {
        Fake::Ews(s) => {
            let mut d = s.data.lock().unwrap();
            let inbox = d.folders.iter().find(|f| f.known.as_deref() == Some("inbox")).map(|f| f.id.clone()).unwrap();
            d.deliver(&inbox, raw, false, AT);
        }
        Fake::Graph(s) => {
            let mut d = s.data.lock().unwrap();
            let inbox = d.folders.iter().find(|f| f.known.as_deref() == Some("inbox")).map(|f| f.id.clone()).unwrap();
            d.deliver(&inbox, raw, false, AT);
        }
    }
}

/// The Inbox read: its path here.
fn read_inbox(w: &mut Worker, store: &Store) -> String {
    let inbox = store.load_folders("a1").unwrap().into_iter().find(|f| f.role == FolderRole::Inbox).unwrap().path;
    w.sync_one(&inbox);
    inbox
}

/// Read back with the folder: the list knows the sensitivity and the expiry before the message is
/// opened.
#[test]
fn a_folder_read_says_what_its_messages_ask() {
    for what in ["ews", "graph"] {
        let rig = rig(what, |_| {});
        received(&rig, &marked(&rig.acc, 7));
        let store = Store::failing();
        let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
        let mut w = connected(&rig, &store, &pool);
        let inbox = read_inbox(&mut w, &store);
        let m = store.load_folder("a1", &inbox).unwrap().messages.remove(0);
        assert_eq!((m.sensitivity, m.expires), (quatrelle_model::Sensitivity::Confidential, EXPIRES), "{what}");
    }
}

/// None is kept: gone from Sent Items too, and nowhere else (Deleted Items, Drafts).
#[test]
fn no_copy_is_kept_when_none_is_wanted() {
    for what in ["ews", "graph"] {
        let rig = rig(what, |_| {});
        let events = sent_with(&rig, &message(&rig.acc, 7), asks(false, SentCopy::None));
        assert_eq!(rig.sent(), 1, "{what}");
        for known in ["sentitems", "drafts", "deleteditems", "outbox"] {
            assert!(rig.in_folder(known).is_empty(), "{what}: kept in {known}");
        }
        assert_eq!(notices(&events), Vec::<String>::new(), "{what}");
        assert!(events.iter().any(|e| matches!(e, Event::Sent { id: 7, .. })), "{what}: {events:?}");
    }
}

#[test]
fn the_copy_goes_in_the_folder_chosen() {
    for what in ["ews", "graph"] {
        let rig = rig(what, |_| {});
        let events = sent_with(&rig, &message(&rig.acc, 7), asks(false, SentCopy::Folder("Projects".into())));
        assert_eq!((rig.sent(), named(&rig, "Projects"), rig.in_folder("sentitems").len()), (1, 1, 0), "{what}");
        assert_eq!(notices(&events), Vec::<String>::new(), "{what}");
    }
}

/// Sent as a window sends it, over the account's second connection, which keeps no numbering on
/// Exchange (and Microsoft 365's was read as it started): the copy still goes in the folder chosen,
/// one made since the account started too, and nothing is said of it.
#[test]
fn the_second_connection_knows_the_folder_chosen() {
    for what in ["ews", "graph"] {
        let rig = rig(what, |_| {});
        let store = Store::failing();
        let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
        received(&rig, &message(&rig.acc, 1));
        let mut quick = quick(&rig, &store, &pool);
        let mut main = connected(&rig, &store, &pool);
        read_inbox(&mut main, &store);
        let (to_main, handed) = mpsc::channel();
        quick.main = Some(to_main);
        quick.send_quick(sent_to(&rig, 7, "Projects"));
        assert_eq!((rig.sent(), named(&rig, "Projects"), rig.in_folder("sentitems").len()), (1, 1, 0), "{what}");
        assert_eq!(notices(&said(&pool)), Vec::<String>::new(), "{what}");
        assert!(!handed.try_iter().any(|j| matches!(j, Job::Send { .. })), "{what}: sent there, not handed on");
        // Gone meanwhile, or not known of yet: the main connection, which knows the folders, has
        // the message on Exchange, and it goes once.
        if what == "ews" {
            quick.send_quick(sent_to(&rig, 8, "Elsewhere"));
            assert_eq!(rig.sent(), 1, "left to the main connection");
            handed.try_iter().filter(|j| matches!(j, Job::Send { .. })).for_each(|j| main.handle(j));
            assert_eq!((rig.sent(), rig.in_folder("sentitems").len()), (2, 1));
            assert_eq!(notices(&said(&pool)), [COPY_IN_SENT]);
        }
    }
}

/// The account's second connection, as [`Pool`] starts it: before the main one has listed anything.
fn quick(rig: &Rig, store: &Store, pool: &Pool) -> Worker {
    let auth = Auth::held(rig.secret, None);
    Worker::with_numbering(rig.acc.clone(), auth, store.clone(), pool.sink.clone(), SyncOptions::default(), rig.acc.ews.is_none())
}

fn sent_to(rig: &Rig, id: u64, folder: &str) -> Job {
    Job::Send {
        account: "a1".into(),
        id,
        raw: message(&rig.acc, id),
        from: rig.acc.email.clone(),
        recipients: vec!["zoe@studio.example".into()],
        sent_folder: None,
        options: asks(false, SentCopy::Folder(folder.into())),
    }
}

/// The folder chosen isn't there any more: the message goes once, its copy is in Sent Items, and
/// that's said.
#[test]
fn a_folder_that_is_gone_gives_way_to_sent_items() {
    for (what, says) in [("ews", COPY_IN_SENT), ("graph", COPY_STAYED)] {
        let rig = rig(what, |_| {});
        let events = sent_with(&rig, &message(&rig.acc, 7), asks(true, SentCopy::Folder("Elsewhere".into())));
        assert_eq!((rig.sent(), rig.in_folder("sentitems").len()), (1, 1), "{what}");
        assert_eq!(notices(&events), [says], "{what}");
        assert!(events.iter().any(|e| matches!(e, Event::Sent { id: 7, .. })), "{what}");
    }
    // Known here and deleted on the server meanwhile: seen before the message goes, which Exchange
    // is asked for once only.
    let ews = rig("ews", |_| {});
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let mut w = connected(&ews, &store, &pool);
    let Fake::Ews(s) = &ews.fake else { panic!() };
    s.data.lock().unwrap().folders.retain(|f| f.name != "Projects");
    w.send(
        7,
        &message(&ews.acc, 7),
        &ews.acc.email.clone(),
        &["zoe@studio.example".to_string()],
        None,
        asks(true, SentCopy::Folder("Projects".into())),
    );
    assert_eq!((ews.sent(), ews.in_folder("sentitems").len()), (1, 1));
    assert_eq!(notices(&said(&pool)), [COPY_IN_SENT]);
    let Fake::Ews(s) = &ews.fake else { panic!() };
    assert_eq!(s.data.lock().unwrap().calls.iter().filter(|c| *c == "CreateItem").count(), 1, "asked once");
}

/// Microsoft 365 files the copy when it likes, and may not let go of it: the message has gone all
/// the same, isn't sent again, and the copy left there is said.
#[test]
fn a_copy_that_stays_is_said_and_the_message_isnt_sent_again() {
    type Script = fn(&mut fake_graph::Data);
    let scripts: [(&str, Script); 2] = [("filed late", |d| d.file_late = true), ("kept", |d| d.options.sent_kept = true)];
    for (what, script) in scripts {
        for copy in [SentCopy::None, SentCopy::Folder("Projects".into())] {
            let rig = rig("graph", script);
            let events = sent_with(&rig, &message(&rig.acc, 7), asks(false, copy));
            assert_eq!(rig.sent(), 1, "{what}");
            assert_eq!(notices(&events), [COPY_STAYED], "{what}");
            assert!(events.iter().any(|e| matches!(e, Event::Sent { id: 7, .. })), "{what}: {events:?}");
            assert!(!events.iter().any(|e| matches!(e, Event::SendFailed { .. } | Event::Queued { .. })), "{what}: {events:?}");
        }
    }
}

/// A server that doesn't take the receipt isn't asked to send: nothing went, and no draft is left.
#[test]
fn a_receipt_the_server_leaves_out_stops_the_message() {
    let rig = rig("graph", |d| d.options.receipt_ignored = true);
    let events = sent_with(&rig, &message(&rig.acc, 7), asks(true, SentCopy::Usual));
    assert_eq!((rig.sent(), rig.in_folder("drafts").len(), rig.in_folder("sentitems").len()), (0, 0, 0));
    assert!(events.iter().any(|e| matches!(e, Event::SendFailed { id: 7, unconfirmed: false, .. })), "{events:?}");
}

/// The answer to a message sent with a receipt is lost: it may have gone, so it isn't sent again
/// and its copy isn't looked for.
#[test]
fn a_lost_answer_never_sends_it_twice() {
    for (what, copy) in [("ews", SentCopy::None), ("graph", SentCopy::None), ("ews", SentCopy::Folder("Projects".into())), ("graph", SentCopy::Usual)]
    {
        let rig = rig(what, |d| d.sends_cut = 1);
        if let Fake::Ews(s) = &rig.fake {
            s.data.lock().unwrap().sends_cut = 1;
        }
        let events = sent_with(&rig, &message(&rig.acc, 7), asks(true, copy));
        assert_eq!(rig.sent(), 1, "{what}");
        assert!(events.iter().any(|e| matches!(e, Event::SendFailed { id: 7, unconfirmed: true, .. })), "{what}: {events:?}");
        assert!(!events.iter().any(|e| matches!(e, Event::Sent { .. })), "{what}: said to have gone");
    }
}

/// Sent for later: its receipt goes to the server with its time. One whose copy goes elsewhere
/// isn't handed over: the server, sending it by itself, would only know of Sent Items. It waits
/// here, a new start of Quatrelle included, and goes as asked when its time comes.
#[test]
fn sent_for_later_it_keeps_what_it_asks() {
    let graph = rig("graph", |_| {});
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let mut w = connected(&graph, &store, &pool);
    queue(&store, &graph.acc, 7, now() + HOUR);
    let mut item = store.outbox("a1").remove(0);
    item.options = asks(true, SentCopy::Usual);
    store.outbox_update("a1", &item).unwrap();
    w.flush_outbox();
    assert_eq!((graph.held().len(), store.outbox("a1").len()), (1, 0));
    let Fake::Graph(s) = &graph.fake else { panic!() };
    assert_eq!(s.data.lock().unwrap().options.receipts.len(), 1);

    for what in ["ews", "graph"] {
        let rig = rig(what, |_| {});
        let store = Store::failing();
        let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
        queue(&store, &rig.acc, 7, now() + HOUR);
        let mut item = store.outbox("a1").remove(0);
        item.options = asks(true, SentCopy::Folder("Projects".into()));
        store.outbox_update("a1", &item).unwrap();
        connected(&rig, &store, &pool).flush_outbox();
        assert!(rig.held().is_empty() && rig.sent() == 0, "{what}: handed over");
        assert_eq!(store.outbox("a1")[0].options, item.options, "{what}: forgotten");
        time_passes(&store, 7);
        let mut again = connected(&rig, &store, &pool);
        again.flush_outbox();
        again.flush_outbox();
        assert_eq!((rig.sent(), named(&rig, "Projects"), rig.in_folder("sentitems").len()), (1, 1, 0), "{what}");
        assert!(store.outbox("a1").is_empty(), "{what}");
    }
}
