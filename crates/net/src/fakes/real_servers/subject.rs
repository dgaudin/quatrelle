// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A message's subject changed through the account's worker (issue #392), on servers started on
//! this computer for it (never a real account; an address that isn't this computer's is
//! skipped), run by hand:
//!
//! ```text
//! QUATRELLE_REAL_SUBJECT_IMAP="127.0.0.1:1143 user password" \
//! QUATRELLE_REAL_SUBJECT_JMAP="http://127.0.0.1:8080 user password 127.0.0.1:1143" \
//! QUATRELLE_REAL_SUBJECT_EWS="http://127.0.0.1:8080/EWS/Exchange.asmx user password" \
//!   cargo test -p quatrelle-net real_subject -- --ignored --nocapture --test-threads 1
//! ```
//!
//! IMAP on Dovecot or Stalwart; JMAP on Stalwart (its own IMAP, the last address, puts the
//! message in and looks at it); Exchange (EWS) on grommunio. On the server's side, after the
//! change and after Undo: one copy, read and flagged as it was, the day it came kept (IMAP and
//! JMAP put a checked copy in its place; Exchange changes it where it is); here, listed once.

use std::io::{Read, Write};
use std::time::{Duration, Instant};

use quatrelle_model::job::Secret;
use quatrelle_model::{AccountConfig, Event, Job, Op, Security, ServerConfig, SyncStatus};

use super::{server, until};
use crate::worker::{MemoryCredentials, Pool};

/// Whether `host` is this computer: the only servers these tests reach.
fn here(host: &str) -> bool {
    matches!(host.trim_start_matches('[').trim_end_matches(']'), "127.0.0.1" | "localhost" | "::1")
}

/// A message called `subject`, with a Message-ID of its own: the message, and its Message-ID.
fn message(subject: &str) -> (Vec<u8>, String) {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let id = format!("subject-{nanos}@studio.test");
    let raw = format!(
        "From: Ana <ana@studio.test>\r\nTo: kim@studio.test\r\nSubject: {subject}\r\nDate: Mon, 30 Nov 2026 09:00:00 +0000\r\n\
         Message-ID: <{id}>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nThe figures.\r\n"
    );
    (raw.into_bytes(), id)
}

/// A message as the server holds it: its subject, its flags (as IMAP names them) and when it came.
#[derive(Debug, PartialEq)]
struct Held {
    subject: String,
    flags: Vec<String>,
    came: String,
}

/// The Inbox's messages written with Message-ID `id`, over IMAP.
fn imap_held<S: Read + Write>(c: &mut crate::imap::Client<S>, id: &str) -> Vec<Held> {
    c.select("INBOX", true).unwrap();
    let uids = c.uid_search(&format!("HEADER Message-ID \"{id}\"")).unwrap();
    if uids.is_empty() {
        return Vec::new();
    }
    let fetched = c.uid_fetch(&crate::imap::uid_set(&uids), "UID FLAGS INTERNALDATE BODY.PEEK[HEADER.FIELDS (SUBJECT MESSAGE-ID)]", "").unwrap();
    fetched
        .into_iter()
        .filter(|f| f.header.as_deref().is_some_and(|h| quatrelle_mime::written_message_id(h).trim_matches(['<', '>']) == id))
        .map(|f| {
            let head = f.header.unwrap_or_default();
            let summary = quatrelle_mime::summary_from_header(&head, Default::default(), Default::default(), 0, 0);
            let mut flags: Vec<String> = f.flags.unwrap_or_default().into_iter().filter(|f| f != "\\Recent").collect();
            flags.sort();
            Held { subject: summary.subject, flags, came: f.internal_date.map(|d| d.to_string()).unwrap_or_default() }
        })
        .collect()
}

/// The messages listed here with Message-ID `id`: their subjects.
fn listed(store: &quatrelle_store::Store, account: &str, id: &str) -> Vec<String> {
    let f = store.load_folder(account, "INBOX").unwrap_or_default();
    f.messages.iter().filter(|m| m.message_id.trim_matches(['<', '>']) == id).map(|m| m.subject.clone()).collect()
}

/// Waits for `what` (60 s at most), the worker's news taken meanwhile.
fn eventually(pool: &Pool, what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        let _ = pool.wait(Duration::from_millis(100));
    }
}

/// The account's worker on `account`, the message written with `id` listed: the worker, and the
/// message's key.
fn started(store: &quatrelle_store::Store, account: AccountConfig, password: &str, id: &str) -> (Pool, quatrelle_model::MessageKey) {
    let mut pool = Pool::new(store.clone(), std::sync::Arc::new(MemoryCredentials::default()));
    let name = account.id.clone();
    pool.submit(Job::Start { account, password: Some(Secret(password.into())) });
    until(&pool, 120, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    pool.submit(Job::SyncFolder { account: name.clone(), folder: "INBOX".into() });
    eventually(&pool, "the message listed", || listed(store, &name, id).len() == 1);
    let key = store.load_folder(&name, "INBOX").unwrap().messages.iter().find(|m| m.message_id.trim_matches(['<', '>']) == id).unwrap().key.clone();
    (pool, key)
}

/// `key`'s subject changed from `was` to `subject` by the worker: where the message is now (a
/// copy's key on IMAP and JMAP, its own on Exchange), every change sent.
fn change(
    pool: &mut Pool,
    store: &quatrelle_store::Store,
    key: &quatrelle_model::MessageKey,
    subject: &str,
    was: &str,
    copied: bool,
) -> quatrelle_model::MessageKey {
    pool.submit(Job::Apply { account: key.account.clone(), op: Op::SetSubject { key: key.clone(), subject: subject.into(), was: was.into() } });
    let to = if copied {
        let seen = until(pool, 120, "replaced", |e| matches!(e, Event::Replaced { from, .. } if from == key));
        seen.iter().rev().find_map(|e| if let Event::Replaced { to, .. } = e { Some(to.clone()) } else { None }).unwrap_or_else(|| key.clone())
    } else {
        key.clone()
    };
    eventually(pool, "every change sent", || store.first_op(&key.account).is_ok_and(|o| o.is_none()));
    to
}

/// The IMAP or JMAP account (`over` its own IMAP, `imap` to put the message in and look at it):
/// changed and changed back, a copy each time, checked on both sides.
fn copied_twice(name: &str, account: AccountConfig, password: &str, imap: &ServerConfig, user: &str) {
    let store = crate::fake::store(name);
    let tag = std::process::id();
    let (was, new) = (format!("Figures {tag}"), format!("[Filed] Figures {tag}"));
    let (raw, id) = message(&was);
    let mut other = crate::imap::Client::connect(imap).unwrap();
    other.login(user, password).unwrap();
    other.append("INBOX", "\\Seen \\Flagged $label1", &raw).unwrap();
    let before = imap_held(&mut other, &id);
    assert_eq!(before.len(), 1, "put in: {before:?}");
    let (mut pool, key) = started(&store, account, password, &id);

    let to = change(&mut pool, &store, &key, &new, &was, true);
    assert_ne!(to, key, "a copy in its place");
    // One copy, read, flagged and in its category as it was, the day it came kept.
    let expected: Vec<Held> = before.iter().map(|h| Held { subject: new.clone(), flags: h.flags.clone(), came: h.came.clone() }).collect();
    assert_eq!(imap_held(&mut other, &id), expected);
    eventually(&pool, "listed once here, with the new subject", || listed(&store, &key.account, &id) == [new.clone()]);

    // Undo: the old subject back the same way.
    change(&mut pool, &store, &to, &was, &new, true);
    assert_eq!(imap_held(&mut other, &id), before, "as it was, one copy");
    eventually(&pool, "listed once here, as it was", || listed(&store, &key.account, &id) == [was.clone()]);

    let uids = other.uid_search(&format!("HEADER Message-ID \"{id}\"")).unwrap_or_default();
    if !uids.is_empty() {
        let set = crate::imap::uid_set(&uids);
        let _ = other.select("INBOX", false);
        let _ = other.uid_store(&set, true, "\\Deleted");
        let _ = other.expunge(&set);
    }
    pool.submit(Job::Remove { account: key.account.clone() });
    let _ = std::fs::remove_dir_all(store.root());
}

#[test]
#[ignore = "needs an IMAP server on this computer in QUATRELLE_REAL_SUBJECT_IMAP"]
fn real_subject_imap() {
    let Some((imap, user, pass, _)) = server("QUATRELLE_REAL_SUBJECT_IMAP").filter(|(c, ..)| here(&c.host)) else {
        eprintln!("QUATRELLE_REAL_SUBJECT_IMAP isn't set to a server on this computer: skipped");
        return;
    };
    let account = AccountConfig {
        id: "s1".into(),
        email: user.clone(),
        username: user.clone(),
        imap: imap.clone(),
        smtp: ServerConfig { host: "127.0.0.1".into(), port: 1, security: Security::None },
        ..Default::default()
    };
    copied_twice("real-subject-imap", account, &pass, &imap, &user);
}

#[test]
#[ignore = "needs a JMAP server on this computer in QUATRELLE_REAL_SUBJECT_JMAP"]
fn real_subject_jmap() {
    let Some(v) = std::env::var("QUATRELLE_REAL_SUBJECT_JMAP").ok() else {
        eprintln!("QUATRELLE_REAL_SUBJECT_JMAP isn't set: skipped");
        return;
    };
    let parts: Vec<&str> = v.split_whitespace().collect();
    let [base, user, pass, imap] = parts[..] else { panic!("QUATRELLE_REAL_SUBJECT_JMAP: url user password imap-host:port") };
    let Some((host, port)) = imap.rsplit_once(':') else { panic!("{imap}: host:port") };
    let base_host = base.split("://").nth(1).and_then(|r| r.split(['/', ':']).next()).unwrap_or_default();
    if !here(base_host) || !here(host) {
        eprintln!("QUATRELLE_REAL_SUBJECT_JMAP names a server that isn't this computer's: skipped");
        return;
    }
    let imap = ServerConfig { host: host.into(), port: port.parse().unwrap(), security: Security::None };
    let account = AccountConfig { id: "s2".into(), email: user.into(), username: user.into(), jmap: Some(base.into()), ..Default::default() };
    copied_twice("real-subject-jmap", account, pass, &imap, user);
}

/// The Inbox's messages with `tag` in their subject, over EWS.
fn ews_held(c: &crate::ews::Client, tag: &str) -> Vec<Held> {
    let doc = c
        .call(
            "<m:FindItem Traversal=\"Shallow\"><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>\
             <t:FieldURI FieldURI=\"item:Subject\"/><t:FieldURI FieldURI=\"message:IsRead\"/><t:FieldURI FieldURI=\"item:Flag\"/>\
             <t:FieldURI FieldURI=\"item:DateTimeReceived\"/></t:AdditionalProperties></m:ItemShape>\
             <m:ParentFolderIds><t:DistinguishedFolderId Id=\"inbox\"/></m:ParentFolderIds></m:FindItem>",
        )
        .unwrap();
    let mut found = Vec::new();
    doc.all("Message", &mut found);
    found
        .into_iter()
        .filter(|m| m.text_of("Subject").is_some_and(|s| s.contains(tag)))
        .map(|m| {
            let mut flags = Vec::new();
            if m.text_of("IsRead") == Some("true") {
                flags.push("\\Seen".to_string());
            }
            if m.find("FlagStatus").is_some_and(|f| f.text == "Flagged") {
                flags.push("\\Flagged".to_string());
            }
            Held { subject: m.text_of("Subject").unwrap_or_default().into(), flags, came: m.text_of("DateTimeReceived").unwrap_or_default().into() }
        })
        .collect()
}

#[test]
#[ignore = "needs an Exchange (EWS) server on this computer in QUATRELLE_REAL_SUBJECT_EWS"]
fn real_subject_ews() {
    let Some(v) = std::env::var("QUATRELLE_REAL_SUBJECT_EWS").ok() else {
        eprintln!("QUATRELLE_REAL_SUBJECT_EWS isn't set: skipped");
        return;
    };
    let parts: Vec<&str> = v.split_whitespace().collect();
    let [url, user, pass] = parts[..] else { panic!("QUATRELLE_REAL_SUBJECT_EWS: url user password") };
    if !here(url.split("://").nth(1).and_then(|r| r.split(['/', ':']).next()).unwrap_or_default()) {
        eprintln!("QUATRELLE_REAL_SUBJECT_EWS names a server that isn't this computer's: skipped");
        return;
    }
    let c = crate::ews::Client::new(url, user, pass, user).unwrap();
    let tag = format!("{}", std::process::id());
    let (was, new) = (format!("Figures {tag}"), format!("[Filed] Figures {tag}"));
    let (raw, id) = message(&was);
    let put = c
        .call(&format!(
            "<m:CreateItem MessageDisposition=\"SaveOnly\"><m:SavedItemFolderId><t:DistinguishedFolderId Id=\"inbox\"/></m:SavedItemFolderId>\
             <m:Items><t:Message><t:MimeContent CharacterSet=\"UTF-8\">{}</t:MimeContent>\
             <t:Flag><t:FlagStatus>Flagged</t:FlagStatus></t:Flag><t:IsRead>true</t:IsRead></t:Message></m:Items></m:CreateItem>",
            crate::imap::base64(&raw)
        ))
        .unwrap();
    assert!(put.find("ItemId").is_some(), "not put in");
    let before = ews_held(&c, &tag);
    assert_eq!(before.len(), 1, "{before:?}");
    let store = crate::fake::store("real-subject-ews");
    let account = AccountConfig { id: "s3".into(), email: user.into(), username: user.into(), ews: Some(url.into()), ..Default::default() };
    let (mut pool, key) = started(&store, account, pass, &id);

    let to = change(&mut pool, &store, &key, &new, &was, false);
    assert_eq!(to, key, "changed where it is");
    let changed = ews_held(&c, &tag);
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert_eq!(changed.first().map(|h| (&h.subject, &h.flags, &h.came)), before.first().map(|h| (&new, &h.flags, &h.came)));
    eventually(&pool, "listed once here, with the new subject", || listed(&store, "s3", &id) == [new.clone()]);
    change(&mut pool, &store, &key, &was, &new, false);
    assert_eq!(ews_held(&c, &tag), before, "as it was");
    eventually(&pool, "listed once here, as it was", || listed(&store, "s3", &id) == [was.clone()]);
    pool.submit(Job::Remove { account: "s3".into() });
    let _ = std::fs::remove_dir_all(store.root());
}

/// The same checks, run on every build against the in-memory IMAP server on this computer: what
/// the real servers are asked is what it's asked.
#[test]
fn the_same_checks_pass_on_the_in_memory_imap_server() {
    let st = crate::fake::State::new();
    let imap = ServerConfig { host: "127.0.0.1".into(), port: crate::fake::serve_tcp(&st), security: Security::None };
    let account = AccountConfig {
        id: "s1".into(),
        email: "me@studio.test".into(),
        username: "me@studio.test".into(),
        imap: imap.clone(),
        smtp: ServerConfig { host: "127.0.0.1".into(), port: 1, security: Security::None },
        ..Default::default()
    };
    copied_twice("in-memory-subject-imap", account, "pw", &imap, "me@studio.test");
}
