// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A message's subject changed on Microsoft 365 (issue #392): in place, as Outlook changes it and
//! as on Exchange, the message keeping its key; 255 characters at most. Microsoft asks, from
//! 31 December 2026, for a permission an administrator grants before a program changes a
//! received message's subject: refused without it, the change is said and put back, never left
//! half made.

use super::*;

/// A worker signed in to the fake holding `d`: (the server, the store, the worker).
fn started(name: &str, d: Data) -> (Server, Store, crate::worker::Pool) {
    let server = serve(d);
    let store = crate::fake::tests_store(name);
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig { id: "a1".into(), email: "me@contoso.example".into(), graph: Some(server.base.clone()), ..Default::default() };
    pool.submit(Job::Start { account, password: Some(Secret(TOKEN.into())) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    (server, store, pool)
}

#[test]
fn a_subject_changes_in_place() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    let id = d.deliver(&inbox, &mail("Invoice", "m1"), true, "2026-11-18T09:00:00Z");
    let (server, store, mut pool) = started("graph-subject", d);
    let data = server.data.clone();
    eventually("listed", || store.load_folder("a1", "INBOX").is_ok_and(|st| !st.messages.is_empty()));
    let key = store.load_folder("a1", "INBOX").unwrap().messages[0].key.clone();
    let on_server = || quatrelle_mime::parse(&data.lock().unwrap().message(&id).unwrap().raw).unwrap().subject;
    let subject = "[Paid] Invoice & <receipt>";
    pool.submit(Job::Apply { account: "a1".into(), op: Op::SetSubject { key: key.clone(), subject: subject.into(), was: "Invoice".into() } });
    eventually("changed on the server", || on_server() == subject);
    eventually("every change sent", || store.first_op("a1").is_ok_and(|o| o.is_none()));
    assert_eq!(store.load_folder("a1", "INBOX").unwrap().find(key.uid).map(|m| m.subject.clone()).as_deref(), Some(subject), "the same key");
    // Its source kept here says it too (opened, replied to, it's read here).
    let here = || store.read_body(&key).and_then(|raw| quatrelle_mime::parse(&raw)).map(|p| p.subject);
    eventually("its source here says it", || here().is_none_or(|s| s == subject));
    // Longer than Exchange keeps: cut there.
    let long = "y".repeat(300);
    pool.submit(Job::Apply { account: "a1".into(), op: Op::SetSubject { key: key.clone(), subject: long.clone(), was: subject.into() } });
    eventually("cut at 255", || on_server() == long[..255]);
    let mut replaced = false;
    while let Some(e) = pool.wait(std::time::Duration::from_millis(200)) {
        replaced |= matches!(e, Event::Replaced { .. });
    }
    assert!(!replaced, "changed in place: no new key");
    assert_eq!(data.lock().unwrap().messages.len(), 1, "one message");
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// Without the permission Microsoft asks for (403), or refused as Microsoft's reference has it
/// (400): said in Quatrelle's own words, and nothing changed.
#[test]
fn a_subject_refused_says_why() {
    refused_with(403, "graph-subject-refused", "needs an administrator's permission");
    refused_with(400, "graph-subject-unchangeable", "wouldn't change this message's subject");
}

/// A subject change answered with `status`: said with `words`, the server, the list and the
/// source here as they were.
fn refused_with(status: u16, name: &str, words: &str) {
    let mut d = Data { subject_refused: Some(status), ..Default::default() };
    let inbox = d.folder("Inbox", None, Some("inbox"));
    let id = d.deliver(&inbox, &mail("Invoice", "m2"), true, "2026-11-18T09:00:00Z");
    let (server, store, mut pool) = started(name, d);
    eventually("listed", || store.load_folder("a1", "INBOX").is_ok_and(|st| !st.messages.is_empty()));
    let key = store.load_folder("a1", "INBOX").unwrap().messages[0].key.clone();
    pool.submit(Job::Apply { account: "a1".into(), op: Op::SetSubject { key: key.clone(), subject: "Paid".into(), was: "Invoice".into() } });
    let seen = until(&pool, "refused", |e| matches!(e, Event::OpFailed { op: Op::SetSubject { .. }, .. }));
    let said = seen.iter().find_map(|e| match e {
        Event::OpFailed { error, .. } => Some(error.clone()),
        _ => None,
    });
    assert!(said.as_deref().is_some_and(|e| e.contains(words)), "{status}: {said:?}");
    let raw = server.data.lock().unwrap().message(&id).unwrap().raw.clone();
    assert_eq!(quatrelle_mime::parse(&raw).unwrap().subject, "Invoice", "unchanged there");
    eventually("and listed as it was", || store.load_folder("a1", "INBOX").is_ok_and(|f| f.find(key.uid).is_some_and(|m| m.subject == "Invoice")));
    let here = store.read_body(&key).and_then(|raw| quatrelle_mime::parse(&raw)).map(|p| p.subject);
    assert!(here.as_deref().is_none_or(|s| s == "Invoice"), "and its source here: {here:?}");
    assert!(store.first_op("a1").unwrap().is_none(), "not asked again");
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}
