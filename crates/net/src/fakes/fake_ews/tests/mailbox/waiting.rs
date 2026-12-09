// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A change waiting to go out when the server stops taking the account's sign-in (its password
//! changed meanwhile): the change stays on this computer, the account asks for the password, and
//! nothing is said as refused. The password given again, the change goes.

use super::*;

#[test]
fn a_sign_in_refused_as_a_change_goes_leaves_it_waiting() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let id = d.deliver(&inbox, &mail("Contract", "c1"), false, "2026-10-19T09:00:00Z");
    let server = serve(d);
    let data = server.data.clone();
    let store = crate::fake::tests_store("ews-sign-in-refused-change");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    pool.submit(Job::Start { account: account.clone(), password: Some(Secret(PASSWORD.into())) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    // At rest first: a sync's own request refused would ask for the password before the change.
    eventually("the account at rest", || data.lock().unwrap().calls.iter().any(|c| c == "Subscribe"));
    let mut key = None;
    eventually("listed", || {
        key = store.load_folder("a1", "INBOX").ok().and_then(|f| f.messages.first().map(|m| m.key.clone()));
        key.is_some()
    });
    {
        let mut d = data.lock().unwrap();
        d.password_changed = true;
        d.forget_sign_in = true;
    }
    let flag = Op::SetFlag { keys: vec![key.unwrap()], flag: Flag::Flagged, on: true, all: false };
    pool.submit(Job::Apply { account: "a1".into(), op: flag.clone() });
    let seen = until(&pool, "the password asked for, or the change refused", |e| {
        matches!(e, Event::OpFailed { .. } | Event::Status { status: SyncStatus::NeedsPassword { .. }, .. })
    });
    assert!(!seen.iter().any(|e| matches!(e, Event::OpFailed { .. })), "the change dropped: {seen:?}");
    assert_eq!(store.first_op("a1").ok().flatten(), Some(flag), "the change waits");
    assert!(!data.lock().unwrap().items.iter().any(|i| i.id == id && i.flagged));
    // The new password given: the change goes.
    data.lock().unwrap().password_changed = false;
    pool.submit(Job::Start { account, password: Some(Secret(PASSWORD.into())) });
    eventually("flagged on the server", || data.lock().unwrap().items.iter().any(|i| i.id == id && i.flagged));
    eventually("the journal empty", || store.load_ops("a1").is_ok_and(|o| o.is_empty()));
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}
