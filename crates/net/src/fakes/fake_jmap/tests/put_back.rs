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
