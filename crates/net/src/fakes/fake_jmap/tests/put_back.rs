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
    pool.shutdown();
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
