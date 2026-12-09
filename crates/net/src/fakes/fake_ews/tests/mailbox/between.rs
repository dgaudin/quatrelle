// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Gap 4: mail moved between the account's mailbox and another opened here, which grommunio
//! (and an Exchange server may) won't move itself: a checked copy, then the original removed.
//! Whatever step fails, one copy of the message at least stays on the server.

use super::*;

const SUPPORT: &str = "support@contoso.example";

/// A server with the account's Inbox and Deleted Items, and Support's Inbox and Deleted Items;
/// "Contract" (unread) in the account's Inbox, "Ticket" (read) in Support's. Each dialect's
/// server refuses moves between mailboxes: grommunio always, Exchange as `refused` says.
struct Boxes {
    data: Data,
    inbox: String,
    own_trash: String,
    support: String,
    support_trash: String,
    contract: String,
}

fn boxes(grommunio: &Grommunio, refused: bool) -> Boxes {
    let mut d = Data { grommunio: grommunio.clone(), ..Default::default() };
    d.between.refused = refused;
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let own_trash = d.folder("Deleted Items", None, Some("deleteditems"), "IPF.Note");
    let support = d.shared_mailbox(SharedBox { address: SUPPORT.into(), name: "Support".into(), automap: false, legacy: false, granted: true });
    let root = d.folders.iter().find(|f| f.owner == SUPPORT && f.known.as_deref() == Some("msgfolderroot")).map(|f| f.id.clone()).unwrap();
    let support_trash = d.shared_folder(SUPPORT, "Deleted Items", &root);
    if let Some(f) = d.folders.iter_mut().find(|f| f.id == support_trash) {
        f.known = Some("deleteditems".into());
    }
    let contract = d.deliver(&inbox, &mail("Contract", "c1"), false, "2026-10-19T09:00:00Z");
    d.deliver(&support, &mail("Ticket", "t1"), true, "2026-10-18T08:00:00Z");
    Boxes { data: d, inbox, own_trash, support, support_trash, contract }
}

/// The account, with Support opened, online.
fn online(server: &super::super::server::Server, name: &str) -> (Store, crate::worker::Pool) {
    let store = crate::fake::tests_store(name);
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        shared_mailboxes: vec![SUPPORT.into()],
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret(PASSWORD.into())) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    (store, pool)
}

/// Each message on the server with this Message-ID (`<id@x>`), outside Recoverable Items: its
/// folder, whether it's read, when it was received, whether it's a draft.
fn copies(data: &std::sync::Mutex<Data>, id: &str) -> Vec<(String, bool, String, bool)> {
    let d = data.lock().unwrap();
    let mid = format!("Message-ID: <{id}@x>");
    d.items
        .iter()
        .filter(|i| String::from_utf8_lossy(&i.raw).contains(&mid))
        .map(|i| (i.folder.clone(), i.read, i.received.clone(), i.draft))
        .collect()
}

/// The key of the message `subject` in `folder` as the cache has it, once it has it.
fn key_in(store: &Store, folder: &str, subject: &str) -> quatrelle_model::MessageKey {
    let mut key = None;
    eventually(&format!("{subject} in {folder}"), || {
        key = store.load_folder("a1", folder).ok().and_then(|f| f.messages.iter().find(|m| m.subject == subject).map(|m| m.key.clone()));
        key.is_some()
    });
    key.unwrap()
}

/// Both ways: from the account's Inbox into Support's, and back from Support's into the
/// account's. Each message lands once, read or not as it was, with its date of arrival, never a
/// draft; the original is in the Deleted Items of its own mailbox. An Exchange server that
/// moves it itself is let do it: no copy filed.
#[test]
fn a_move_between_mailboxes_the_server_refuses_is_a_checked_copy() {
    for (grommunio, refused) in [(Grommunio::all(), false), (Grommunio::default(), true), (Grommunio::default(), false)] {
        let copied = grommunio.refuses_moves_between_mailboxes || refused;
        let b = boxes(&grommunio, refused);
        let (support, inbox, own_trash, support_trash) = (b.support.clone(), b.inbox.clone(), b.own_trash.clone(), b.support_trash.clone());
        let server = serve(b.data);
        let data = server.data.clone();
        let (store, mut pool) = online(&server, &format!("ews-between-{copied}-{}", grommunio.error_prefix));
        let label = format!("{grommunio:?}, refused {refused}");

        let key = key_in(&store, "INBOX", "Contract");
        pool.submit(Job::Apply { account: "a1".into(), op: Op::Move { keys: vec![key], to: "Support/Inbox".into() } });
        eventually("the contract in Support's Inbox", || copies(&data, "c1").iter().any(|c| c.0 == support));
        eventually("the original gone", || !copies(&data, "c1").iter().any(|c| c.0 == inbox));
        let there = copies(&data, "c1");
        let landed: Vec<_> = there.iter().filter(|c| c.0 == support).collect();
        assert_eq!(landed.len(), 1, "{label}: {there:?}");
        assert_eq!(
            (landed[0].1, landed[0].2.as_str(), landed[0].3),
            (false, "2026-10-19T09:00:00Z", false),
            "{label}: unread, its date, not a draft"
        );
        if copied {
            assert!(there.iter().any(|c| c.0 == own_trash), "{label}: the original in the account's Deleted Items: {there:?}");
        }
        assert_eq!(data.lock().unwrap().calls.iter().any(|c| c == "CreateItem"), copied, "{label}: a copy filed only when the server won't move it");

        let key = key_in(&store, "Support/Inbox", "Ticket");
        pool.submit(Job::Apply { account: "a1".into(), op: Op::Move { keys: vec![key], to: "INBOX".into() } });
        eventually("the ticket in the account's Inbox", || copies(&data, "t1").iter().any(|c| c.0 == inbox));
        eventually("the original gone", || !copies(&data, "t1").iter().any(|c| c.0 == support));
        let there = copies(&data, "t1");
        let landed: Vec<_> = there.iter().filter(|c| c.0 == inbox).collect();
        assert_eq!(landed.len(), 1, "{label}: {there:?}");
        assert_eq!((landed[0].1, landed[0].2.as_str(), landed[0].3), (true, "2026-10-18T08:00:00Z", false), "{label}: read, its date, not a draft");
        if copied {
            assert!(there.iter().any(|c| c.0 == support_trash), "{label}: the original in Support's own Deleted Items: {there:?}");
        }
        eventually("in the account's Inbox here", || {
            store.load_folder("a1", "INBOX").is_ok_and(|f| f.messages.iter().any(|m| m.subject == "Ticket"))
        });
        drop(pool);
        let _ = std::fs::remove_dir_all(store.root());
    }
}

/// What the message keeps beside its source goes with its copy, as far as it's safe to: its
/// categories, its follow-up flag with its dates and title, its mark as replied to and its
/// icon. Not its reminder, which would ring for the other mailbox's owner.
#[test]
fn a_move_between_mailboxes_keeps_the_categories_and_the_flag() {
    for (grommunio, refused) in [(Grommunio::all(), false), (Grommunio::default(), true)] {
        let mut b = boxes(&grommunio, refused);
        let contract = b.contract.clone();
        if let Some(it) = b.data.items.iter_mut().find(|i| i.id == contract) {
            it.categories = vec!["Client".into(), "Red".into()];
            it.flagged = true;
            it.follow_up = FollowUp {
                start: Some("2026-10-20T00:00:00Z".into()),
                due: Some("2026-10-21T00:00:00Z".into()),
                common_start: Some("2026-10-19T22:00:00Z".into()),
                common_end: Some("2026-10-20T22:00:00Z".into()),
                reminder_set: true,
                reminder_time: Some("2026-10-21T07:00:00Z".into()),
                reminder_signal: Some("2026-10-21T07:00:00Z".into()),
                request: Some("Follow up".into()),
                title: Some("Contract".into()),
                icon: None,
            };
            it.verb = Verb { last: Some("102".into()), time: Some("2026-10-19T10:00:00Z".into()), icon: Some("261".into()) };
        }
        let support = b.support.clone();
        let server = serve(b.data);
        let data = server.data.clone();
        let (store, mut pool) = online(&server, &format!("ews-between-marks-{}", grommunio.error_prefix));
        let label = format!("{grommunio:?}");
        let key = key_in(&store, "INBOX", "Contract");
        pool.submit(Job::Apply { account: "a1".into(), op: Op::Move { keys: vec![key], to: "Support/Inbox".into() } });
        eventually("the original gone", || !data.lock().unwrap().items.iter().any(|i| i.id == contract));
        let d = data.lock().unwrap();
        let copy = d.items.iter().find(|i| i.folder == support && String::from_utf8_lossy(&i.raw).contains("<c1@x>")).unwrap();
        assert_eq!(copy.categories, ["Client", "Red"], "{label}");
        assert!(copy.flagged && !copy.complete, "{label}: flagged");
        let f = &copy.follow_up;
        assert_eq!(
            (f.start.as_deref(), f.due.as_deref(), f.common_start.as_deref(), f.common_end.as_deref()),
            (Some("2026-10-20T00:00:00Z"), Some("2026-10-21T00:00:00Z"), Some("2026-10-19T22:00:00Z"), Some("2026-10-20T22:00:00Z")),
            "{label}: its dates"
        );
        assert_eq!((f.request.as_deref(), f.title.as_deref()), (Some("Follow up"), Some("Contract")), "{label}");
        assert!(!f.reminder_set && f.reminder_time.is_none() && f.reminder_signal.is_none(), "{label}: no reminder: {f:?}");
        assert_eq!(
            (copy.verb.last.as_deref(), copy.verb.time.as_deref(), copy.verb.icon.as_deref()),
            (Some("102"), Some("2026-10-19T10:00:00Z"), Some("261")),
            "{label}: replied to"
        );
        assert!(!copy.draft, "{label}: not a draft");
        drop(d);
        drop(pool);
        let _ = std::fs::remove_dir_all(store.root());
    }
}

/// Each step of the copy failing: the original read refused, the copy refused, said filed but
/// not kept, kept with the wrong read state the server won't change. The change fails, the
/// message stays in the account's Inbox (and comes back here), and no copy is left in Support's.
#[test]
fn a_move_between_mailboxes_whose_copy_fails_leaves_the_message_where_it_was() {
    for (grommunio, refused) in [(Grommunio::all(), false), (Grommunio::default(), true)] {
        let b = boxes(&grommunio, refused);
        let (support, inbox, contract) = (b.support.clone(), b.inbox.clone(), b.contract.clone());
        let server = serve(b.data);
        let data = server.data.clone();
        let (store, mut pool) = online(&server, &format!("ews-between-fails-{}", grommunio.error_prefix));
        let steps: [(&str, fn(&mut Data, &str, &str)); 4] = [
            ("read refused", |d, original, _| d.unreadable = vec![original.to_string()]),
            ("copy refused", |d, _, dest| d.between.create_refused = vec![dest.to_string()]),
            ("copy not kept", |d, _, _| d.between.creates_dropped = true),
            ("wrong read state", |d, _, _| d.between.creates_wrong_read = true),
        ];
        for (step, set) in steps {
            let label = format!("{grommunio:?}, {step}");
            {
                let mut d = data.lock().unwrap();
                d.unreadable.clear();
                (d.between.create_refused, d.between.creates_dropped, d.between.creates_wrong_read) = (Vec::new(), false, false);
                set(&mut d, &contract, &support);
            }
            let key = key_in(&store, "INBOX", "Contract");
            pool.submit(Job::Apply { account: "a1".into(), op: Op::Move { keys: vec![key.clone()], to: "Support/Inbox".into() } });
            let seen = until(&pool, "refused", |e| matches!(e, Event::OpFailed { .. }));
            let Some(Event::OpFailed { error, .. }) = seen.last() else { panic!("a failure last: {:?}", seen.last()) };
            assert!(error.contains("stays where it was"), "{label}: {error}");
            let there = copies(&data, "c1");
            assert_eq!(there.iter().filter(|c| c.0 == inbox).count(), 1, "{label}: the original where it was: {there:?}");
            assert!(!there.iter().any(|c| c.0 == support), "{label}: no copy left in Support's Inbox: {there:?}");
            assert_eq!(there.len(), 1, "{label}: one copy on the server, no more, no less: {there:?}");
            assert_eq!(key_in(&store, "INBOX", "Contract"), key, "{label}: back here under its key");
        }
        drop(pool);
        let _ = std::fs::remove_dir_all(store.root());
    }
}

/// The copy checked, the original can't be removed: both stay (one too many, never none), and
/// the change fails saying so.
#[test]
fn a_move_between_mailboxes_whose_original_cant_be_removed_leaves_both() {
    for (grommunio, refused) in [(Grommunio::all(), false), (Grommunio::default(), true)] {
        let mut b = boxes(&grommunio, refused);
        b.data.undeletable = vec![b.contract.clone()];
        let (support, inbox) = (b.support.clone(), b.inbox.clone());
        let server = serve(b.data);
        let data = server.data.clone();
        let (store, mut pool) = online(&server, &format!("ews-between-both-{}", grommunio.error_prefix));
        let key = key_in(&store, "INBOX", "Contract");
        pool.submit(Job::Apply { account: "a1".into(), op: Op::Move { keys: vec![key], to: "Support/Inbox".into() } });
        let seen = until(&pool, "refused", |e| matches!(e, Event::OpFailed { .. }));
        let Some(Event::OpFailed { error, .. }) = seen.last() else { panic!("a failure last: {:?}", seen.last()) };
        assert!(error.contains("in both"), "{grommunio:?}: {error}");
        let there = copies(&data, "c1");
        assert!(there.iter().any(|c| c.0 == inbox) && there.iter().any(|c| c.0 == support), "{grommunio:?}: {there:?}");
        assert_eq!(there.len(), 2, "{grommunio:?}: {there:?}");
        drop(pool);
        let _ = std::fs::remove_dir_all(store.root());
    }
}

/// The network gone as the copy is to be filed (the connection made for it closed before
/// anything went out, and the next one too): nothing was filed, so the move isn't said refused.
/// It waits, and goes once the server answers again, the message filed once.
#[test]
fn a_move_between_mailboxes_cut_before_its_copy_waits_then_goes() {
    for (grommunio, refused) in [(Grommunio::all(), false), (Grommunio::default(), true)] {
        let b = boxes(&grommunio, refused);
        let (support, inbox) = (b.support.clone(), b.inbox.clone());
        let server = serve(b.data);
        let data = server.data.clone();
        let (store, mut pool) = online(&server, &format!("ews-between-cut-first-{}", grommunio.error_prefix));
        let label = format!("{grommunio:?}");
        eventually("the account at rest", || data.lock().unwrap().calls.iter().any(|c| c == "Subscribe"));
        let key = key_in(&store, "INBOX", "Contract");
        data.lock().unwrap().between.connections_closed = 2;
        pool.submit(Job::Apply { account: "a1".into(), op: Op::Move { keys: vec![key], to: "Support/Inbox".into() } });
        let end = Instant::now() + Duration::from_secs(30);
        let mut seen = Vec::new();
        while !copies(&data, "c1").iter().any(|c| c.0 == support) {
            assert!(Instant::now() < end, "{label}: the move never made: {seen:?}");
            assert!(!seen.iter().any(|e| matches!(e, Event::OpFailed { .. })), "{label}: the move said refused: {seen:?}");
            pool.submit(Job::SyncAll { account: "a1".into() });
            while let Some(e) = pool.wait(Duration::from_millis(200)) {
                seen.push(e);
            }
        }
        eventually("the original gone", || !copies(&data, "c1").iter().any(|c| c.0 == inbox));
        let there = copies(&data, "c1");
        assert_eq!(there.iter().filter(|c| c.0 == support).count(), 1, "{label}: filed once: {there:?}");
        assert_eq!(data.lock().unwrap().between.connections_closed, 0, "{label}: both connections closed first");
        drop(pool);
        let _ = std::fs::remove_dir_all(store.root());
    }
}

/// The copy filed, then the connection closed before the answer: it's found by its Message-ID
/// among the messages Support's Inbox had already (a copy filed there before), checked, and the
/// move ends as it should, one copy more there. A message without a Message-ID can't be told
/// apart so: it stays where it was, said so.
#[test]
fn a_move_between_mailboxes_whose_answer_is_lost_finds_its_copy() {
    for (grommunio, refused) in [(Grommunio::all(), false), (Grommunio::default(), true)] {
        let mut b = boxes(&grommunio, refused);
        let earlier = b.data.deliver(&b.support, &mail("Contract", "c1"), true, "2026-10-19T09:00:00Z");
        let bare = b.data.deliver(
            &b.inbox,
            b"From: Zoe Park <zoe@contoso.example>\r\nSubject: Draft notes\r\n\r\nNotes.\r\n",
            false,
            "2026-10-19T10:00:00Z",
        );
        b.data.between.creates_cut = 1;
        let (support, inbox) = (b.support.clone(), b.inbox.clone());
        let server = serve(b.data);
        let data = server.data.clone();
        let (store, mut pool) = online(&server, &format!("ews-between-lost-{}", grommunio.error_prefix));
        let label = format!("{grommunio:?}");

        let key = key_in(&store, "INBOX", "Contract");
        pool.submit(Job::Apply { account: "a1".into(), op: Op::Move { keys: vec![key], to: "Support/Inbox".into() } });
        eventually("the original gone", || !copies(&data, "c1").iter().any(|c| c.0 == inbox));
        let there = copies(&data, "c1");
        let landed: Vec<_> = there.iter().filter(|c| c.0 == support).collect();
        assert_eq!(landed.len(), 2, "{label}: the one there before, and one copy: {there:?}");
        assert!(landed.iter().any(|c| !c.1), "{label}: the copy unread as the original: {there:?}");
        assert!(data.lock().unwrap().items.iter().any(|i| i.id == earlier), "{label}: the one there before untouched");
        assert_eq!(data.lock().unwrap().calls.iter().filter(|c| *c == "CreateItem").count(), 1, "{label}: filed once, not again");

        data.lock().unwrap().between.creates_cut = 1;
        let key = key_in(&store, "INBOX", "Draft notes");
        pool.submit(Job::Apply { account: "a1".into(), op: Op::Move { keys: vec![key], to: "Support/Inbox".into() } });
        let seen = until(&pool, "refused", |e| matches!(e, Event::OpFailed { .. }));
        let Some(Event::OpFailed { error, .. }) = seen.last() else { panic!("a failure last: {:?}", seen.last()) };
        assert!(error.contains("stays where it was") && error.contains("may be there too"), "{label}: {error}");
        assert!(data.lock().unwrap().items.iter().any(|i| i.id == bare && i.folder == inbox), "{label}: the original where it was");
        let filed =
            data.lock().unwrap().items.iter().filter(|i| i.folder == support && String::from_utf8_lossy(&i.raw).contains("Draft notes")).count();
        assert!(filed <= 1, "{label}: filed once at most, never again: {filed}");
        drop(pool);
        let _ = std::fs::remove_dir_all(store.root());
    }
}
