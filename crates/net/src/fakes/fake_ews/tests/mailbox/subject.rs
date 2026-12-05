// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A message's subject changed on Exchange and on grommunio (issue #392): in place, as Outlook
//! changes it, the message keeping its key; 255 characters at most, written as text however
//! it's spelt, on one line.

use super::*;

#[test]
fn a_subject_changes_in_place() {
    for grommunio in [Grommunio::default(), Grommunio::all()] {
        let mut d = Data { grommunio: grommunio.clone(), ..Default::default() };
        let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
        let id = d.deliver(&inbox, &super::mail("Invoice", "m1"), true, "2026-11-18T09:00:00Z");
        let server = serve(d);
        let data = server.data.clone();
        let store = crate::fake::tests_store("ews-subject");
        let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
        let account = AccountConfig {
            id: "a1".into(),
            email: "riley@contoso.example".into(),
            username: format!("{DOMAIN}\\{USER}"),
            ews: Some(server.url.clone()),
            ..Default::default()
        };
        pool.submit(Job::Start { account, password: Some(Secret(PASSWORD.into())) });
        until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
        eventually("listed", || store.load_folder("a1", "INBOX").is_ok_and(|st| !st.messages.is_empty()));
        let key = store.load_folder("a1", "INBOX").unwrap().messages[0].key.clone();
        let on_server = || quatrelle_mime::parse(&data.lock().unwrap().items.iter().find(|i| i.id == id).unwrap().raw).unwrap().subject;
        let subject = "[Paid] Invoice & <receipt>";
        pool.submit(Job::Apply { account: "a1".into(), op: Op::SetSubject { key: key.clone(), subject: subject.into(), was: "Invoice".into() } });
        eventually("changed on the server", || on_server() == subject);
        eventually("every change sent", || store.first_op("a1").is_ok_and(|o| o.is_none()));
        let listed = store.load_folder("a1", "INBOX").unwrap().find(key.uid).map(|m| m.subject.clone());
        assert_eq!(listed.as_deref(), Some(subject), "{grommunio:?}: the same key");
        // Its source kept here says it too (opened, replied to, it's read here).
        let here = || store.read_body(&key).and_then(|raw| quatrelle_mime::parse(&raw)).map(|p| p.subject);
        eventually("its source here says it", || here().is_none_or(|s| s == subject));
        // Longer than Exchange keeps: cut there. On one line, whatever was given.
        let long = format!("{}\r\nBcc: eve@evil.example", "y".repeat(300));
        pool.submit(Job::Apply { account: "a1".into(), op: Op::SetSubject { key: key.clone(), subject: long.clone(), was: subject.into() } });
        eventually("cut at 255", || on_server() == long[..255]);
        let raw = data.lock().unwrap().items.iter().find(|i| i.id == id).unwrap().raw.clone();
        assert!(!String::from_utf8_lossy(&raw).contains("Bcc:"), "{grommunio:?}");
        let mut replaced = false;
        while let Some(e) = pool.wait(std::time::Duration::from_millis(200)) {
            replaced |= matches!(e, Event::Replaced { .. });
        }
        assert!(!replaced, "{grommunio:?}: changed in place, no new key");
        assert_eq!(data.lock().unwrap().items.len(), 1, "{grommunio:?}: one message");
        drop(pool);
        let _ = std::fs::remove_dir_all(store.root());
    }
}
