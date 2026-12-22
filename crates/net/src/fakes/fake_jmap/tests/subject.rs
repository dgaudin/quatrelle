// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A message's subject changed on a JMAP server (issue #392): a copy with it imported, in its
//! mailboxes, with its keywords and when it came, read back and checked, then the message
//! destroyed. At least one copy on the server at every step: each way it can fail leaves the
//! message, or both.

use quatrelle_model::MessageKey;

use super::*;

/// A cache in a folder of its own, emptied first.
fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("quatrelle-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// A server whose Inbox holds `Invoice` (read, flagged, in category `$label1`, also in
/// `Projects`) and `Other`.
fn invoice_server() -> (Data, String) {
    let mut d = Data::default();
    let inbox = d.mailbox("Inbox", None, Some("inbox"));
    let projects = d.mailbox("Projects", None, None);
    let id = d.deliver(&inbox, &mail("Invoice", "i1"), &["$seen", "$flagged", "$label1"], "2024-05-06T09:00:00Z");
    if let Some(e) = d.emails.iter_mut().find(|e| e.id == id) {
        e.mailboxes.insert(projects);
    }
    d.deliver(&inbox, &mail("Other", "o1"), &[], "2024-05-07T09:00:00Z");
    (d, id)
}

/// That server, and a client on it with the Inbox read: the server, the client, its numbering,
/// a cache, and the key of `Invoice` and its id.
fn invoice(name: &str, change: impl FnOnce(&mut Data)) -> (Server, crate::jmap::Client, crate::jmap::State, Store, MessageKey, String) {
    let (mut d, id) = invoice_server();
    change(&mut d);
    let server = serve(d);
    let store = Store::open(scratch(name)).unwrap();
    let c = crate::jmap::Client::connect(&server.base, USER, PASSWORD, false, &quatrelle_model::addr::trust::Trust::default()).unwrap();
    let mut st = crate::jmap::State::on_its_own();
    crate::jmap::list_folders(&c, &mut st, "a1").unwrap();
    crate::jmap::sync_folder(&c, &mut st, &store, "a1", "INBOX", &crate::sync::SyncOptions { window: 100, ..Default::default() }).unwrap();
    let key = store.load_folder("a1", "INBOX").unwrap().messages.iter().find(|m| m.subject == "Invoice").unwrap().key.clone();
    (server, c, st, store, key, id)
}

/// The emails on the server: each one's subject, keywords, how many mailboxes and when it came.
fn held(server: &Server) -> Vec<(String, Vec<String>, usize, String)> {
    let d = server.data.lock().unwrap();
    d.emails
        .iter()
        .map(|e| {
            let raw = d.blobs.get(&e.blob).cloned().unwrap_or_default();
            (quatrelle_mime::parse(&raw).unwrap().subject, e.keywords.iter().cloned().collect(), e.mailboxes.len(), e.received.clone())
        })
        .collect()
}

fn subjects(server: &Server) -> Vec<String> {
    held(server).into_iter().map(|h| h.0).collect()
}

/// The copy is the message with the new subject, in both its mailboxes, marked and dated as it
/// was; the message is gone.
#[test]
fn the_message_is_replaced_by_its_checked_copy() {
    let (server, c, mut st, store, key, id) = invoice("jmap-subject", |_| {});
    let r = crate::jmap::set_subject(&c, &mut st, &store, &key, "[Paid] Invoice", 0).unwrap().unwrap();
    assert_ne!(r.to, key);
    assert_eq!(r.kept, None);
    let kw: Vec<String> = ["$flagged", "$label1", "$seen"].map(String::from).to_vec();
    assert_eq!(
        held(&server),
        [
            ("Other".to_string(), Vec::new(), 1, "2024-05-07T09:00:00Z".to_string()),
            ("[Paid] Invoice".to_string(), kw, 2, "2024-05-06T09:00:00Z".to_string())
        ]
    );
    assert!(server.data.lock().unwrap().email(&id).is_none());
    assert_eq!(quatrelle_mime::parse(&store.read_body(&r.to).unwrap()).unwrap().subject, "[Paid] Invoice");
}

/// The source kept here isn't the server's (a damaged file still read, an old write): the copy is
/// made from the server's, the message destroyed, never from the one kept here.
#[test]
fn the_copy_is_made_from_the_servers_source() {
    let (server, c, mut st, store, key, _) = invoice("jmap-subject-server-source", |_| {});
    let raw = mail("Invoice", "i1");
    store.write_body(&key, raw.get(..raw.len().saturating_sub(10)).unwrap()).unwrap();
    let r = crate::jmap::set_subject(&c, &mut st, &store, &key, "Paid", 0).unwrap().unwrap();
    let copy = {
        let d = server.data.lock().unwrap();
        d.emails.iter().find(|e| st.id(r.to.uid).as_deref() == Some(e.id.as_str())).and_then(|e| d.blobs.get(&e.blob).cloned()).unwrap()
    };
    assert!(quatrelle_mime::same_but_subject(&raw, &copy), "the server's source: {}", String::from_utf8_lossy(&copy));
    assert_eq!(subjects(&server), ["Other", "Paid"]);
}

/// Asked again after an answer that never came: the copy found, none imported twice.
#[test]
fn asked_again_it_imports_no_second_copy() {
    let (server, c, mut st, store, key, id) = invoice("jmap-subject-again", |_| {});
    let raw = mail("Invoice", "i1");
    store.write_body(&key, &raw).unwrap();
    // The try noted, then its copy imported.
    let message_id = quatrelle_mime::written_message_id(&raw);
    quatrelle_jmap::note_subject_try(
        &store,
        quatrelle_jmap::SubjectTry { key: key.clone(), subject: "Paid".into(), message_id, since: 0, before: Vec::new() },
    );
    let inbox = server.data.lock().unwrap().by_name("Inbox").unwrap().id.clone();
    let copy = server.data.lock().unwrap().deliver(&inbox, &quatrelle_mime::with_subject(&raw, "Paid"), &["$seen"], "2024-05-06T09:00:00Z");
    let r = crate::jmap::set_subject(&c, &mut st, &store, &key, "Paid", 0).unwrap().unwrap();
    assert_eq!(st.id(r.to.uid), Some(copy));
    assert!(server.data.lock().unwrap().email(&id).is_none());
    assert_eq!(subjects(&server), ["Other", "Paid"]);
    // Once more, the message gone: the copy found, nothing more done.
    assert_eq!(crate::jmap::set_subject(&c, &mut st, &store, &key, "Paid", 0).unwrap().map(|r| r.to), Some(r.to));
    assert_eq!(subjects(&server), ["Other", "Paid"]);
}

/// Two copies of one message, byte for byte (imported twice), each given the same subject, one
/// after the other: the first one's copy isn't taken for the second's, so two stay.
#[test]
fn two_copies_of_a_message_each_get_their_own_copy() {
    let (server, c, mut st, store, key, _) = invoice("jmap-subject-twins", |d| {
        let inbox = d.by_name("Inbox").unwrap().id.clone();
        d.deliver(&inbox, &mail("Invoice", "i1"), &["$flagged"], "2024-05-06T09:00:00Z");
    });
    let twin = store.load_folder("a1", "INBOX").unwrap().messages.iter().find(|m| m.subject == "Invoice" && m.key != key).unwrap().key.clone();
    let first = crate::jmap::set_subject(&c, &mut st, &store, &key, "Paid", 0).unwrap().unwrap();
    let second = crate::jmap::set_subject(&c, &mut st, &store, &twin, "Paid", 0).unwrap().unwrap();
    assert_ne!(first.to, second.to, "a copy of its own");
    assert_eq!(subjects(&server), ["Other", "Paid", "Paid"]);
}

/// A try cut once the message was destroyed, its source taken away from here after: asked again,
/// its copy is found by what the try noted.
#[test]
fn the_message_gone_and_its_source_its_copy_is_found_by_the_try() {
    let (server, c, mut st, store, key, id) = invoice("jmap-subject-noted", |_| {});
    let message_id = quatrelle_mime::written_message_id(&mail("Invoice", "i1"));
    quatrelle_jmap::note_subject_try(
        &store,
        quatrelle_jmap::SubjectTry { key: key.clone(), subject: "Paid".into(), message_id, since: 0, before: Vec::new() },
    );
    let copy = {
        let mut d = server.data.lock().unwrap();
        let inbox = d.by_name("Inbox").unwrap().id.clone();
        let copy = d.deliver(&inbox, &quatrelle_mime::with_subject(&mail("Invoice", "i1"), "Paid"), &["$seen"], "2024-05-06T09:00:00Z");
        d.emails.retain(|e| e.id != id);
        copy
    };
    store.remove_body(&key);
    let r = crate::jmap::set_subject(&c, &mut st, &store, &key, "Paid", 0).unwrap().unwrap();
    assert_eq!(st.id(r.to.uid), Some(copy));
    assert_eq!(subjects(&server), ["Other", "Paid"]);
}

/// Given the subject it has already: no copy imported, nothing destroyed.
#[test]
fn the_subject_it_has_imports_no_copy() {
    let (server, c, mut st, store, key, _) = invoice("jmap-subject-same", |_| {});
    assert_eq!(crate::jmap::set_subject(&c, &mut st, &store, &key, " Invoice ", 0).unwrap(), None);
    assert_eq!(subjects(&server), ["Invoice", "Other"]);
    assert!(!server.data.lock().unwrap().calls.iter().any(|c| c == "Email/import"));
}

/// The server says it made the copy and keeps nothing: it isn't found, the message stays.
#[test]
fn a_copy_not_found_keeps_the_message() {
    let (server, c, mut st, store, key, id) = invoice("jmap-subject-lost", |d| d.imports_lost = 1);
    let e = crate::jmap::set_subject(&c, &mut st, &store, &key, "Paid", 0).unwrap_err();
    assert!(e.to_string().contains("couldn't be checked"), "{e}");
    assert_eq!(subjects(&server), ["Invoice", "Other"]);
    assert!(server.data.lock().unwrap().email(&id).is_some());
}

/// The server keeps the copy otherwise than it was given: it's destroyed again, the message stays.
#[test]
fn a_copy_kept_otherwise_is_taken_away_and_the_message_kept() {
    let (server, c, mut st, store, key, id) = invoice("jmap-subject-stamp", |d| d.import_stamp = Some("X-Scanned: yes".into()));
    let e = crate::jmap::set_subject(&c, &mut st, &store, &key, "Paid", 0).unwrap_err();
    assert!(e.to_string().contains("couldn't be checked"), "{e}");
    assert_eq!(subjects(&server), ["Invoice", "Other"]);
    assert!(server.data.lock().unwrap().email(&id).is_some());
}

/// The copy kept otherwise, and the server won't destroy it: the refusal says it stays, the
/// message as it was, and the try noted is kept, so the next finds it.
#[test]
fn a_copy_that_cant_be_taken_away_is_said() {
    let (server, c, mut st, store, key, id) = invoice("jmap-subject-copy-stays", |d| {
        d.import_stamp = Some("X-Scanned: yes".into());
        d.keep_imported = true;
    });
    let e = crate::jmap::set_subject(&c, &mut st, &store, &key, "Paid", 0).unwrap_err();
    assert!(matches!(&e, crate::NetError::Refused(m) if m == quatrelle_model::job::COPY_STAYS), "{e:?}");
    assert_eq!(subjects(&server), ["Invoice", "Other", "Paid"]);
    assert!(server.data.lock().unwrap().email(&id).is_some());
    assert!(quatrelle_jmap::subject_try(&store, &key, "Paid").is_some(), "the try kept");
}

/// A server keeping one message of each Message-ID answers the import with the message itself:
/// destroying it would destroy the only copy, so nothing is.
#[test]
fn a_server_answering_with_the_message_itself_keeps_it() {
    let (server, c, mut st, store, key, id) = invoice("jmap-subject-one", |d| d.one_per_message_id = true);
    let e = crate::jmap::set_subject(&c, &mut st, &store, &key, "Paid", 0).unwrap_err();
    assert!(e.to_string().contains("keeps one copy"), "{e}");
    assert_eq!(subjects(&server), ["Invoice", "Other"]);
    assert!(server.data.lock().unwrap().email(&id).is_some());
}

/// The message can't be destroyed after its copy is checked: both stay, and that's said.
#[test]
fn a_delete_refused_keeps_both() {
    let (server, c, mut st, store, key, id) = invoice("jmap-subject-refused", |_| {});
    server.data.lock().unwrap().keep.push(id.clone());
    let r = crate::jmap::set_subject(&c, &mut st, &store, &key, "Paid", 0).unwrap().unwrap();
    assert!(r.kept.as_deref().is_some_and(|k| k.contains("forbidden")), "{r:?}");
    assert_eq!(subjects(&server), ["Invoice", "Other", "Paid"]);
}

/// The connection lost between the copy and the delete: both stay; asked again, the copy is
/// found (none imported twice) and the message destroyed.
#[test]
fn a_delete_lost_on_the_way_is_made_when_asked_again() {
    let (server, c, mut st, store, key, id) = invoice("jmap-subject-cut", |d| d.destroys_cut = 1);
    assert!(crate::jmap::set_subject(&c, &mut st, &store, &key, "Paid", 0).is_err());
    assert_eq!(subjects(&server), ["Invoice", "Other", "Paid"]);
    let r = crate::jmap::set_subject(&c, &mut st, &store, &key, "Paid", 0).unwrap().unwrap();
    assert_eq!(r.kept, None);
    assert_eq!(subjects(&server), ["Other", "Paid"]);
    assert!(server.data.lock().unwrap().email(&id).is_none());
}

/// A message without a Message-ID can't have its copy told from another message alike: it's
/// left as it is, and the change refused.
#[test]
fn a_message_without_a_message_id_is_left_as_it_is() {
    let mut d = Data::default();
    let inbox = d.mailbox("Inbox", None, Some("inbox"));
    d.deliver(&inbox, b"From: Cron <cron@studio.example>\r\nSubject: Backup\r\n\r\nBackup ran.\r\n", &[], "2024-05-06T09:00:00Z");
    let server = serve(d);
    let store = Store::open(scratch("jmap-subject-no-id")).unwrap();
    let c = crate::jmap::Client::connect(&server.base, USER, PASSWORD, false, &quatrelle_model::addr::trust::Trust::default()).unwrap();
    let mut st = crate::jmap::State::on_its_own();
    crate::jmap::list_folders(&c, &mut st, "a1").unwrap();
    crate::jmap::sync_folder(&c, &mut st, &store, "a1", "INBOX", &crate::sync::SyncOptions { window: 100, ..Default::default() }).unwrap();
    let key = store.load_folder("a1", "INBOX").unwrap().messages[0].key.clone();
    let e = crate::jmap::set_subject(&c, &mut st, &store, &key, "[Done] Backup", 0).unwrap_err();
    assert!(e.to_string().contains("no Message-ID"), "{e}");
    assert_eq!(subjects(&server), ["Backup"]);
}

/// Found in the review: a try noted with a Message-ID longer than a try is read back with (in
/// bytes: up to 998 letters are kept, and these take two each) was never found again, so a
/// change whose answer didn't come imported a second copy when tried again. Refused before
/// anything is imported, the message as it was.
#[test]
fn a_message_id_too_long_to_be_noted_is_refused_before_anything_is_imported() {
    let (server, c, mut st, store, key, _) = invoice("jmap-subject-long-id", |d| {
        let inbox = d.mailboxes.iter().find(|m| m.name == "Inbox").map(|m| m.id.clone()).unwrap_or_default();
        d.deliver(&inbox, &mail("Overlong", &"\u{e9}".repeat(1000)), &[], "2024-05-08T09:00:00Z");
    });
    let long = store.load_folder("a1", "INBOX").unwrap().messages.iter().find(|m| m.subject == "Overlong").unwrap().key.clone();
    let e = crate::jmap::set_subject(&c, &mut st, &store, &long, "Paid", 0).unwrap_err();
    assert!(e.to_string().contains("too long"), "{e}");
    assert_eq!(subjects(&server), ["Invoice", "Other", "Overlong"]);
    assert!(!server.data.lock().unwrap().calls.iter().any(|m| m == "Email/import"), "nothing imported");
    let _ = key;
}

/// Found in the review: the account removed while its subject change was on its way, what the
/// change wrote here after (the try noted, the copy's source) brought the account's files back.
/// Written only while it's kept: nothing comes back.
#[test]
fn a_change_whose_account_was_removed_meanwhile_writes_nothing_here() {
    let (_server, c, mut st, store, key, _) = invoice("jmap-subject-account-removed", |_| {});
    let seen = store.removals("a1");
    store.remove_account("a1").unwrap();
    crate::jmap::set_subject(&c, &mut st, &store, &key, "Paid", seen).unwrap().unwrap();
    assert!(!store.root().join("a1").exists(), "the account's files came back");
}

/// A message the server says is bigger than a source Quatrelle downloads at most: refused before
/// anything is imported (its copy couldn't be downloaded again to be checked), the message kept.
#[test]
fn a_message_too_big_to_be_read_back_is_refused_before_anything_is_imported() {
    let (server, c, mut st, store, key, _) = invoice("jmap-subject-too-big", |d| d.size_said = Some(64 << 20));
    let e = crate::jmap::set_subject(&c, &mut st, &store, &key, "Paid", 0).unwrap_err();
    assert!(e.to_string().contains("too big"), "{e}");
    assert_eq!(subjects(&server), ["Invoice", "Other"]);
    assert!(!server.data.lock().unwrap().calls.iter().any(|m| m == "Email/import"), "nothing imported");
}

/// A subject with line breaks, controls and a field after it is one line on the server.
#[test]
fn a_hostile_subject_is_one_line_on_the_server() {
    let (server, c, mut st, store, key, _) = invoice("jmap-subject-hostile", |_| {});
    crate::jmap::set_subject(&c, &mut st, &store, &key, "Paid\r\nBcc: eve@evil.example\u{7}x", 0).unwrap().unwrap();
    let d = server.data.lock().unwrap();
    let texts: Vec<String> = d.emails.iter().map(|e| String::from_utf8_lossy(&d.blobs[&e.blob]).into_owned()).collect();
    assert!(texts.iter().all(|t| !t.contains("\r\nBcc:")), "{texts:?}");
    assert!(texts.iter().any(|t| t.contains("Subject: Paid  Bcc: eve@evil.example x\r\n")), "{texts:?}");
}

fn account(base: &str) -> AccountConfig {
    AccountConfig { id: "a1".into(), email: USER.into(), username: USER.into(), jmap: Some(base.into()), ..Default::default() }
}

/// Through the account's worker: the window is told where the message went, the copy is
/// listed in its place, and it isn't news (no new mail said for it).
#[test]
fn replayed_by_the_worker() {
    let (d, _) = invoice_server();
    let server = serve(d);
    let dir = scratch("jmap-subject-worker");
    let store = Store::open(&dir).unwrap();
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    pool.submit(Job::Start { account: account(&server.base), password: Some(Secret::from(PASSWORD)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    eventually("listed", || store.load_folder("a1", "INBOX").is_ok_and(|f| f.messages.iter().any(|m| m.subject == "Invoice")));
    let key = store.load_folder("a1", "INBOX").unwrap().messages.iter().find(|m| m.subject == "Invoice").unwrap().key.clone();
    pool.submit(Job::Apply { account: "a1".into(), op: Op::SetSubject { key: key.clone(), subject: "Paid".into(), was: "Invoice".into() } });
    until(&pool, "replaced", |e| matches!(e, Event::Replaced { from, .. } if *from == key));
    eventually("the copy listed here", || {
        store.load_folder("a1", "INBOX").is_ok_and(|f| f.messages.iter().any(|m| m.subject == "Paid") && f.find(key.uid).is_none())
    });
    assert_eq!(subjects(&server), ["Other", "Paid"]);
    assert!(store.first_op("a1").unwrap().is_none(), "the change is done");
    drop(pool);
    let _ = std::fs::remove_dir_all(dir);
}

/// The connection lost between the copy and the delete, then the app closed: the change waits
/// in the queue with both on the server, and the next start finishes it with the copy put.
#[test]
fn a_change_cut_before_the_delete_is_finished_after_a_restart() {
    let (d, id) = invoice_server();
    let server = serve(d);
    let dir = scratch("jmap-subject-restart");
    let store = Store::open(&dir).unwrap();
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    pool.submit(Job::Start { account: account(&server.base), password: Some(Secret::from(PASSWORD)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    eventually("listed", || store.load_folder("a1", "INBOX").is_ok_and(|f| f.messages.iter().any(|m| m.subject == "Invoice")));
    let key = store.load_folder("a1", "INBOX").unwrap().messages.iter().find(|m| m.subject == "Invoice").unwrap().key.clone();
    server.data.lock().unwrap().destroys_cut = 1_000;
    let op = Op::SetSubject { key: key.clone(), subject: "Paid".into(), was: "Invoice".into() };
    pool.submit(Job::Apply { account: "a1".into(), op });
    eventually("the copy put", || subjects(&server).iter().any(|s| s == "Paid"));
    drop(pool);
    assert_eq!(subjects(&server), ["Invoice", "Other", "Paid"], "both on the server");
    assert!(matches!(store.first_op("a1").unwrap(), Some(Op::SetSubject { .. })), "the change waits");
    server.data.lock().unwrap().destroys_cut = 0;
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    pool.submit(Job::Start { account: account(&server.base), password: Some(Secret::from(PASSWORD)) });
    until(&pool, "replaced", |e| matches!(e, Event::Replaced { from, .. } if *from == key));
    assert_eq!(subjects(&server), ["Other", "Paid"], "one copy, the one put before");
    assert!(server.data.lock().unwrap().email(&id).is_none());
    eventually("the change done", || store.first_op("a1").is_ok_and(|o| o.is_none()));
    drop(pool);
    let _ = std::fs::remove_dir_all(dir);
}
