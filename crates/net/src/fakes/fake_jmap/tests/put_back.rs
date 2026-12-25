// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Mail deleted for good from Deleted Items while the server couldn't be told, and put back in the
//! Inbox on another device in the meantime: a JMAP server keeps its id wherever it is, so deleting
//! by it would destroy what was put back.

use super::*;

#[test]
fn mail_put_back_from_deleted_items_outlives_a_delete_made_offline() {
    let mut d = Data::default();
    let inbox = d.mailbox("Inbox", None, Some("inbox"));
    let trash = d.mailbox("Trash", None, Some("trash"));
    let old = d.deliver(&trash, &mail("Old", "t1"), &["$seen"], "2024-05-06T09:00:00Z");
    let wanted = d.deliver(&trash, &mail("Wanted after all", "t2"), &["$seen"], "2024-05-07T09:00:00Z");
    let server = serve(d);
    let data = server.data.clone();
    let dir = std::env::temp_dir().join(format!("quatrelle-jmap-put-back-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let account = AccountConfig { id: "a1".into(), email: USER.into(), username: USER.into(), jmap: Some(server.base.clone()), ..Default::default() };
    let listed = |folder: &str| store.load_folder("a1", folder).map(|f| f.messages).unwrap_or_default();

    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    pool.submit(Job::Start { account: account.clone(), password: Some(Secret::from(PASSWORD)) });
    eventually("Trash listed", || listed("Trash").len() == 2);
    // The numbers it gave them are kept a moment after the list.
    pool.shutdown_and_wait();
    // Offline: both deleted for good here; the server learns of it later.
    let op = Op::Expunge { keys: listed("Trash").into_iter().map(|m| m.key).collect(), tidy: false };
    store.apply_op("a1", &op).unwrap();
    store.add_op("a1", op).unwrap();
    // Meanwhile, on the phone, one is put back.
    data.lock().unwrap().emails.iter_mut().filter(|e| e.id == wanted).for_each(|e| e.mailboxes = [inbox.clone()].into());

    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    eventually("the other deleted", || data.lock().unwrap().email(&old).is_none());
    eventually("the change done with", || store.load_ops("a1").is_ok_and(|ops| ops.is_empty()));
    assert!(data.lock().unwrap().email(&wanted).is_some(), "put back, it stays");
    eventually("back in the Inbox here", || listed("INBOX").iter().any(|m| m.subject == "Wanted after all") && listed("Trash").is_empty());
    pool.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

/// The server not saying where one of them is (its answer leaves it out): none goes, and the
/// deletion waits; it went without that one, which came back. Once it says, they go, but one moved
/// out of its folder meanwhile, whatever folder that was, and one already gone is passed over.
#[test]
fn a_delete_waits_while_the_server_doesnt_say_where_a_message_is() {
    let mut d = Data::default();
    d.mailbox("Inbox", None, Some("inbox"));
    let junk = d.mailbox("Junk", None, Some("junk"));
    let kept = d.mailbox("Kept", None, None);
    let ids: Vec<String> =
        (1..=4).map(|n| d.deliver(&junk, &mail(&format!("Old {n}"), &format!("t{n}")), &["$seen"], "2024-05-06T09:00:00Z")).collect();
    let server = serve(d);
    let data = server.data.clone();
    let dir = std::env::temp_dir().join(format!("quatrelle-jmap-untold-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let account = AccountConfig { id: "a1".into(), email: USER.into(), username: USER.into(), jmap: Some(server.base.clone()), ..Default::default() };
    let listed = || store.load_folder("a1", "Junk").map(|f| f.messages).unwrap_or_default();

    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    pool.submit(Job::Start { account: account.clone(), password: Some(Secret::from(PASSWORD)) });
    eventually("Junk listed", || listed().len() == 4);
    // The numbers it gave them are kept a moment after the list.
    pool.shutdown_and_wait();
    let op = Op::Expunge { keys: listed().into_iter().map(|m| m.key).collect(), tidy: false };
    store.apply_op("a1", &op).unwrap();
    store.add_op("a1", op).unwrap();
    data.lock().unwrap().unsaid.push(ids[1].clone());

    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "a whole sync", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    assert_eq!((data.lock().unwrap().emails.len(), store.load_ops("a1").unwrap().len()), (4, 1), "nothing deleted, and it waits");

    {
        let mut d = data.lock().unwrap();
        d.unsaid.clear();
        d.emails.retain(|e| e.id != ids[0]);
        d.emails.iter_mut().filter(|e| e.id == ids[3]).for_each(|e| e.mailboxes = [kept.clone()].into());
    }
    pool.submit(Job::SyncAll { account: "a1".into() });
    eventually("the change done with", || store.load_ops("a1").is_ok_and(|ops| ops.is_empty()));
    let left: Vec<String> = data.lock().unwrap().emails.iter().map(|e| e.id.clone()).collect();
    assert_eq!(left, [ids[3].clone()], "the one moved to another folder stays");
    pool.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

/// The numbers of messages just listed lost as Quatrelle closed, then changes made to them offline: with no id
/// to name them by, each went through empty and was off the queue, made here alone until the folder was read
/// again. They're found by their Message-ID; one that can't be (deleted here, nothing of it is left) comes back,
/// and that is said. The others of the same change are made.
#[test]
fn a_change_to_a_message_whose_number_was_lost_is_made_or_said() {
    let mut d = Data::default();
    let inbox = d.mailbox("Inbox", None, Some("inbox"));
    let trash = d.mailbox("Trash", None, Some("trash"));
    let at = "2024-05-06T09:00:00Z";
    let known: Vec<String> = ["Known 1", "Known 2"].iter().map(|n| d.deliver(&inbox, &mail(n, &n.replace(' ', "")), &["$seen"], at)).collect();
    let server = serve(d);
    let data = server.data.clone();
    let dir = std::env::temp_dir().join(format!("quatrelle-jmap-lost-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let account = AccountConfig { id: "a1".into(), email: USER.into(), username: USER.into(), jmap: Some(server.base.clone()), ..Default::default() };
    let listed = || store.load_folder("a1", "INBOX").map(|f| f.messages).unwrap_or_default();
    let run = |count: usize| {
        let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
        pool.submit(Job::Start { account: account.clone(), password: Some(Secret::from(PASSWORD)) });
        eventually("the Inbox listed", || listed().len() == count);
        pool.shutdown_and_wait();
    };
    run(2);
    let before: serde_json::Value = store.load_account_doc("a1", "jmap.json").unwrap();
    let new: Vec<String> = {
        let mut d = data.lock().unwrap();
        ["Flagged", "Moved", "Deleted", "Moved unread"].iter().map(|n| d.deliver(&inbox, &mail(n, &n.replace(' ', "")), &["$seen"], at)).collect()
    };
    run(6);
    store.save_account_doc("a1", "jmap.json", &before).unwrap();
    let key = |subject: &str| listed().into_iter().find(|m| m.subject == subject).unwrap().key;
    // Moved's source is here, as one read has it; the other's isn't.
    store.write_body(&key("Moved"), &mail("Moved", "Moved")).unwrap();
    store.remove_body(&key("Moved unread"));
    let gone = [key("Known 2"), key("Deleted")];
    for op in [
        Op::SetFlag { keys: vec![key("Known 1"), key("Flagged")], flag: quatrelle_model::Flag::Flagged, on: true, all: false },
        Op::Move { keys: vec![key("Moved"), key("Moved unread")], to: "Trash".into() },
        Op::Expunge { keys: gone.to_vec(), tidy: false },
    ] {
        store.apply_op("a1", &op).unwrap();
        store.add_op("a1", op).unwrap();
    }

    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    pool.submit(Job::Start { account: account.clone(), password: Some(Secret::from(PASSWORD)) });
    let seen = until(&pool, "a whole sync", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    assert!(store.load_ops("a1").unwrap().is_empty());
    let said: Vec<(usize, u32)> = seen
        .iter()
        .filter_map(|e| if let Event::OpFailed { op, error, .. } = e { Some((op.keys().len(), op.keys()[0].uid, error)) } else { None })
        .inspect(|(.., error)| assert!(error.contains("no longer had the message's id"), "{error}"))
        .map(|(n, uid, _)| (n, uid))
        .collect();
    assert_eq!(said.len(), 2, "the one moved and the one deleted that nothing is left of: {seen:?}");
    assert_eq!(said[1], (1, gone[1].uid));
    let d = data.lock().unwrap();
    for id in [&known[0], &new[0]] {
        assert!(d.email(id).unwrap().keywords.contains("$flagged"), "{id}");
    }
    assert_eq!(d.email(&new[1]).unwrap().mailboxes, [trash.clone()].into(), "found by its source");
    assert_eq!(d.email(&new[3]).unwrap().mailboxes, [inbox.clone()].into(), "not moved, and said");
    assert!(d.email(&known[1]).is_none() && d.email(&new[2]).is_some(), "deleted, but for the one not found");
    drop(d);
    let mut left: Vec<String> = listed().into_iter().map(|m| m.subject).collect();
    left.sort();
    assert_eq!(left, ["Deleted", "Flagged", "Known 1", "Moved unread"], "those not made are back here");
    pool.shutdown_and_wait();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Messages whose numbers were lost, moved out of the Inbox on another device meanwhile, where a mailing list sent
/// each back under its Message-ID: another message, by its size or by when it came. Nothing is done to it, and the
/// change is said. With the message still there beside the one sent back, it's the one changed.
#[test]
fn another_message_with_the_message_id_of_one_lost_is_left_alone() {
    let mut d = Data::default();
    let inbox = d.mailbox("Inbox", None, Some("inbox"));
    let trash = d.mailbox("Trash", None, Some("trash"));
    let (at, later) = ("2024-05-06T09:00:00Z", "2024-05-06T09:01:00Z");
    d.deliver(&inbox, &mail("Known", "k"), &[], at);
    let server = serve(d);
    let data = server.data.clone();
    let dir = std::env::temp_dir().join(format!("quatrelle-jmap-sent-back-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let account = AccountConfig { id: "a1".into(), email: USER.into(), username: USER.into(), jmap: Some(server.base.clone()), ..Default::default() };
    let listed = || store.load_folder("a1", "INBOX").map(|f| f.messages).unwrap_or_default();
    let run = |count: usize| {
        let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
        pool.submit(Job::Start { account: account.clone(), password: Some(Secret::from(PASSWORD)) });
        eventually("the Inbox listed", || listed().len() == count);
        pool.shutdown_and_wait();
    };
    run(1);
    let before: serde_json::Value = store.load_account_doc("a1", "jmap.json").unwrap();
    let subjects = ["By its size", "By when it came", "By its source", "Beside it"];
    let raw = |n: &str| [b"Date: Mon, 06 May 2024 08:59:00 +0000\r\n".to_vec(), mail(n, &n.replace(' ', ""))].concat();
    let own: Vec<String> = {
        let mut d = data.lock().unwrap();
        subjects.iter().map(|n| d.deliver(&inbox, &raw(n), &[], at)).collect()
    };
    run(5);
    store.save_account_doc("a1", "jmap.json", &before).unwrap();
    let key = |subject: &str| listed().into_iter().find(|m| m.subject == subject).unwrap().key;
    let sent_back: Vec<String> = {
        let mut d = data.lock().unwrap();
        d.emails.iter_mut().filter(|e| own[..3].contains(&e.id)).for_each(|e| e.mailboxes = [trash.clone()].into());
        let footer = |n: &str| [raw(n), b"-- \r\nThe list\r\n".to_vec()].concat();
        let n = subjects;
        [(footer(n[0]), at), (raw(n[1]), later), (footer(n[2]), later), (footer(n[3]), later)]
            .map(|(raw, at)| d.deliver(&inbox, &raw, &[], at))
            .to_vec()
    };
    store.write_body(&key(subjects[2]), &raw(subjects[2])).unwrap();
    let flag = |keys| Op::SetFlag { keys, flag: quatrelle_model::Flag::Flagged, on: true, all: false };
    for op in [flag(vec![key(subjects[0]), key(subjects[1]), key(subjects[3])]), Op::Move { keys: vec![key(subjects[2])], to: "Trash".into() }] {
        store.apply_op("a1", &op).unwrap();
        store.add_op("a1", op).unwrap();
    }

    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    pool.submit(Job::Start { account: account.clone(), password: Some(Secret::from(PASSWORD)) });
    let seen = until(&pool, "a whole sync", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    assert!(store.load_ops("a1").unwrap().is_empty());
    let said: Vec<usize> = seen.iter().filter_map(|e| if let Event::OpFailed { op, .. } = e { Some(op.keys().len()) } else { None }).collect();
    let d = data.lock().unwrap();
    for id in &sent_back {
        let e = d.email(id).unwrap();
        assert!(!e.keywords.contains("$flagged") && e.mailboxes.contains(&inbox), "sent back, it's another message: {e:?}");
    }
    assert!(d.email(&own[3]).unwrap().keywords.contains("$flagged"), "found beside the one sent back");
    assert_eq!(said, [2, 1], "{seen:?}");
    drop(d);
    pool.shutdown_and_wait();
    let _ = std::fs::remove_dir_all(&dir);
}
