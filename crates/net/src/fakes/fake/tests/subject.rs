// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A message's subject changed on an IMAP server (issue #392): a copy with it appended, marked
//! and dated as the message is, read back and checked, then the message deleted. At least one
//! copy on the server at every step: each way it can fail leaves the message, or both.

use quatrelle_store::Store;

use super::*;
use crate::NetError;
use crate::worker::imap_set_subject;

mod after_copy;
mod gmail;
mod limits;
mod resumed;

fn inbox(uid: u32) -> MessageKey {
    MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 100, uid }
}

/// The Inbox on the server: each message's UID, subject (as written) and flags.
fn held(st: &Arc<Mutex<State>>) -> Vec<(u32, String, Vec<String>)> {
    held_in(st, "INBOX")
}

fn held_in(st: &Arc<Mutex<State>>, name: &str) -> Vec<(u32, String, Vec<String>)> {
    let mut s = st.lock().unwrap();
    s.mailbox(name)
        .map(|b| b.msgs.iter().map(|m| (m.uid, quatrelle_mime::parse(&m.raw).map(|p| p.subject).unwrap_or_default(), m.flags.clone())).collect())
        .unwrap_or_default()
}

/// Each message's UID and subject.
fn subjects(st: &Arc<Mutex<State>>) -> Vec<(u32, String)> {
    held(st).into_iter().map(|(u, s, _)| (u, s)).collect()
}

/// The Inbox as [`server`] makes it: no change made.
fn untouched() -> Vec<(u32, String)> {
    vec![(1, "Invoice".to_string()), (2, "Other".to_string())]
}

/// A server whose Inbox holds `Invoice` (read, flagged, in category `$label1`) and `Other`.
fn server() -> Arc<Mutex<State>> {
    let st = State::new();
    st.lock().unwrap().add("INBOX", "Invoice", &["\\Seen", "\\Flagged", "$label1"]);
    st.lock().unwrap().add("INBOX", "Other", &[]);
    st
}

/// Whether the Inbox holds a message with the `Invoice` Message-ID: always, whatever failed.
fn one_at_least(st: &Arc<Mutex<State>>) -> bool {
    st.lock().unwrap().mailbox("INBOX").unwrap().msgs.iter().any(|m| quatrelle_mime::written_message_id(&m.raw) == "Invoice-1@studio.example")
}

/// Message `uid` of the Inbox marked deleted, as another program marks it (without expunging).
fn marked_deleted(st: &Arc<Mutex<State>>, uid: u32) {
    let mut s = st.lock().unwrap();
    s.modseq += 1;
    let ms = s.modseq;
    if let Some(m) = s.mailbox("INBOX").and_then(|b| b.msgs.iter_mut().find(|m| m.uid == uid)) {
        m.flags.push("\\Deleted".into());
        m.modseq = ms;
    }
}

/// Whether message `uid` of the Inbox is marked deleted.
fn is_marked(st: &Arc<Mutex<State>>, uid: u32) -> bool {
    held(st).iter().any(|(u, _, f)| *u == uid && f.iter().any(|f| f == "\\Deleted"))
}

/// The copy is the message with the new subject, marked and dated as it was; the message is gone,
/// the other one untouched, and the copy's source kept here under its key.
#[test]
fn the_message_is_replaced_by_its_checked_copy() {
    let st = server();
    let store = store("subject-replaced");
    let mut c = login(&st);
    let r = imap_set_subject(&mut c, &store, &inbox(1), "[Paid] Invoice", None, 0).unwrap().unwrap();
    assert_eq!((r.to.clone(), r.kept), (inbox(3), None));
    let flags: Vec<String> = ["\\Seen", "\\Flagged", "$label1"].map(String::from).to_vec();
    assert_eq!(held(&st), [(2, "Other".to_string(), Vec::new()), (3, "[Paid] Invoice".to_string(), flags)]);
    let raw = st.lock().unwrap().mailbox("INBOX").unwrap().msgs[1].raw.clone();
    assert_eq!(quatrelle_mime::written_message_id(&raw), "Invoice-1@studio.example", "the same message");
    assert!(raw.ends_with(b"\r\n\r\nBody of Invoice.\r\n"));
    assert_eq!(store.read_body(&r.to), Some(raw));
    let log = st.lock().unwrap().log.clone();
    // Dated as the server kept it, read back before anything was deleted.
    let append = log.iter().position(|l| l.contains("APPEND") && l.contains("14-Oct-2026")).expect("appended with its date");
    let read_back = log.iter().position(|l| l.contains("UID FETCH 3 (UID FLAGS BODY.PEEK[])")).expect("read back");
    let deleted = log.iter().position(|l| l.contains("UID STORE 1 +FLAGS")).expect("deleted");
    assert!(append < read_back && read_back < deleted, "{log:?}");
}

/// The source kept here isn't the server's (a damaged file still read, an old write): the copy is
/// made from the server's, the message the delete takes, never from the one kept here.
#[test]
fn the_copy_is_made_from_the_servers_source() {
    let st = server();
    let store = store("subject-server-source");
    let raw = st.lock().unwrap().mailbox("INBOX").unwrap().msgs[0].raw.clone();
    store.write_body(&inbox(1), raw.get(..raw.len().saturating_sub(10)).unwrap()).unwrap();
    let mut c = login(&st);
    let r = imap_set_subject(&mut c, &store, &inbox(1), "Paid", None, 0).unwrap().unwrap();
    assert_eq!(r.to, inbox(3));
    let copy = st.lock().unwrap().mailbox("INBOX").unwrap().msgs.iter().find(|m| m.uid == 3).map(|m| m.raw.clone()).unwrap();
    assert!(quatrelle_mime::same_but_subject(&raw, &copy), "the server's source: {}", String::from_utf8_lossy(&copy));
    assert_eq!(store.read_body(&r.to), Some(copy));
}

/// Asked again after an answer that never came (the copy put, the message still there: a stop
/// between the copy and the delete): the copy is found, not put twice, and the message deleted.
/// Asked once more (deleted, no answer): nothing more is done.
#[test]
fn asked_again_it_puts_no_second_copy() {
    let st = server();
    let store = store("subject-again");
    let mut c = login(&st);
    let raw = st.lock().unwrap().mailbox("INBOX").unwrap().msgs[0].raw.clone();
    store.write_body(&inbox(1), &raw).unwrap();
    // The try noted, then its copy put.
    let message_id = quatrelle_mime::written_message_id(&raw);
    quatrelle_jmap::note_subject_try(
        &store,
        quatrelle_jmap::SubjectTry { key: inbox(1), subject: "Paid".into(), message_id, since: 3, before: Vec::new() },
    );
    let copy = quatrelle_mime::with_subject(&raw, "Paid");
    c.append("INBOX", "\\Seen", &copy).unwrap();
    let r = imap_set_subject(&mut c, &store, &inbox(1), "Paid", None, 0).unwrap().unwrap();
    assert_eq!(r.to, inbox(3));
    assert_eq!(subjects(&st), [(2, "Other".to_string()), (3, "Paid".to_string())]);
    let again = imap_set_subject(&mut c, &store, &inbox(1), "Paid", None, 0).unwrap().map(|r| r.to);
    assert_eq!(again, Some(inbox(3)), "the copy found, the message gone");
    assert_eq!(held(&st).len(), 2);
}

/// Given the subject it has already: no copy put, nothing deleted.
#[test]
fn the_subject_it_has_puts_no_copy() {
    let st = server();
    let mut c = login(&st);
    assert!(imap_set_subject(&mut c, &store("subject-same"), &inbox(1), " Invoice ", None, 0).unwrap().is_none());
    assert_eq!(subjects(&st), untouched());
    assert!(!st.lock().unwrap().log.iter().any(|l| l.contains("APPEND")));
}

/// The server says it kept the copy, and didn't: not found, so the message stays and the change
/// is refused; with UIDPLUS (a number given for nothing) and without (none found since).
#[test]
fn a_copy_not_found_keeps_the_message() {
    for caps in ["IMAP4rev1 UIDPLUS MOVE", "IMAP4rev1 MOVE"] {
        let st = server();
        st.lock().unwrap().caps = caps;
        st.lock().unwrap().drop_appends = 1;
        let mut c = login(&st);
        let r = imap_set_subject(&mut c, &store("subject-lost"), &inbox(1), "Paid", None, 0);
        // Without UIDPLUS, not seen where it went: it may be there (a server that shows it only
        // later), and that's said.
        match caps.contains("UIDPLUS") {
            true => assert!(matches!(&r, Err(NetError::No(m)) if m.contains("kept as it was")), "{caps}: {r:?}"),
            false => assert!(matches!(&r, Err(NetError::Refused(m)) if m == quatrelle_model::job::COPY_STAYS), "{caps}: {r:?}"),
        }
        assert_eq!(subjects(&st), untouched(), "{caps}");
        assert!(!st.lock().unwrap().log.iter().any(|l| l.contains("+FLAGS") && l.contains("Deleted")), "nothing deleted");
    }
}

/// The copy the server kept isn't the one given (a server that stamps what it keeps): it's taken
/// away again, the message stays, and the change is refused.
#[test]
fn a_copy_kept_otherwise_is_taken_away_and_the_message_kept() {
    let st = server();
    st.lock().unwrap().stamp_appends = Some("X-Stamped: yes".into());
    let mut c = login(&st);
    let r = imap_set_subject(&mut c, &store("subject-stamped"), &inbox(1), "Paid", None, 0);
    assert!(matches!(&r, Err(NetError::No(m)) if m.contains("couldn't be checked")), "{r:?}");
    assert_eq!(subjects(&st), untouched());
    assert!(one_at_least(&st));
}

/// Without UIDPLUS, the copy that couldn't be checked (not found by its Message-ID: a server
/// whose search is behind) is taken away by an EXPUNGE, which takes every message marked
/// deleted: with the message marked by another program, the copy is left marked rather than
/// expunged, the message stays as it was, and the copy staying is said.
#[test]
fn without_uidplus_a_copy_taken_away_never_takes_the_message() {
    let st = server();
    st.lock().unwrap().caps = "IMAP4rev1 MOVE";
    st.lock().unwrap().ignore_command("UID SEARCH HEADER", 1);
    marked_deleted(&st, 1);
    let mut c = login(&st);
    let r = imap_set_subject(&mut c, &store("subject-stamped-no-uidplus"), &inbox(1), "Paid", None, 0);
    assert!(matches!(&r, Err(NetError::Refused(m)) if m == quatrelle_model::job::COPY_STAYS), "{r:?}");
    assert!(one_at_least(&st), "{:?}", held(&st));
    assert!(is_marked(&st, 1), "the message as it was, marked by the other program: {:?}", held(&st));
    assert!(!st.lock().unwrap().log.iter().any(|l| l == "EXPUNGE"), "no EXPUNGE sent");
}

/// A server that keeps one message of a Message-ID answers with the message's own number:
/// nothing is deleted.
#[test]
fn a_server_answering_with_the_message_itself_keeps_it() {
    let st = server();
    st.lock().unwrap().one_per_message_id = true;
    let mut c = login(&st);
    let r = imap_set_subject(&mut c, &store("subject-one-per-id"), &inbox(1), "Paid", None, 0);
    assert!(matches!(&r, Err(NetError::No(m)) if m.contains("keeps one copy")), "{r:?}");
    assert_eq!(subjects(&st), untouched());
    assert!(!st.lock().unwrap().log.iter().any(|l| l.contains("+FLAGS") && l.contains("Deleted")), "nothing deleted");
}

/// The message can't be deleted once its copy is checked (refused, or let go by): both stay, the
/// message unmarked again, and it's said.
#[test]
fn a_delete_refused_or_let_go_by_keeps_both() {
    for refuse in [true, false] {
        let st = server();
        if refuse {
            st.lock().unwrap().refuse_expunge(1);
        } else {
            st.lock().unwrap().ignore_command("UID EXPUNGE", 1);
        }
        let mut c = login(&st);
        let r = imap_set_subject(&mut c, &store("subject-kept"), &inbox(1), "Paid", None, 0).unwrap().unwrap();
        assert_eq!(r.to, inbox(3));
        assert!(r.kept.is_some(), "said");
        assert_eq!(subjects(&st), [(1, "Invoice".to_string()), (2, "Other".to_string()), (3, "Paid".to_string())], "refused: {refuse}");
        assert!(!held(&st)[0].2.iter().any(|f| f == "\\Deleted"), "unmarked again: {:?}", held(&st));
    }
}

/// Its copy can't be put: nothing's deleted.
#[test]
fn a_copy_refused_deletes_nothing() {
    let st = server();
    st.lock().unwrap().refuse_append(1);
    let mut c = login(&st);
    assert!(imap_set_subject(&mut c, &store("subject-append-refused"), &inbox(1), "Paid", None, 0).is_err());
    assert_eq!(subjects(&st), untouched());
}

/// A message without a Message-ID: its copy couldn't be told from another message alike, so
/// nothing is put or deleted, and the change is refused.
#[test]
fn a_message_without_a_message_id_is_left_as_it_is() {
    let st = State::new();
    st.lock().unwrap().add_raw("INBOX", b"From: Cron <cron@studio.example>\r\nSubject: Backup\r\n\r\nBackup ran.\r\n".to_vec());
    let mut c = login(&st);
    let r = imap_set_subject(&mut c, &store("subject-no-id"), &inbox(1), "Done", None, 0);
    assert!(matches!(&r, Err(NetError::No(m)) if m.contains("Message-ID")), "{r:?}");
    assert_eq!(subjects(&st), [(1, "Backup".to_string())]);
    assert!(!st.lock().unwrap().log.iter().any(|l| l.contains("APPEND")));
}

/// Gone from the server meanwhile, with no copy of it there: nothing is done.
#[test]
fn a_message_gone_from_the_server_isnt_put_back() {
    let st = server();
    st.lock().unwrap().expunge("INBOX", 1);
    let mut c = login(&st);
    assert_eq!(imap_set_subject(&mut c, &store("subject-gone"), &inbox(1), "Paid", None, 0).unwrap(), None);
    assert_eq!(subjects(&st), [(2, "Other".to_string())]);
}

/// Without UIDPLUS the server doesn't say where the copy went: it's found among those numbered
/// since the folder was opened, checked, and the message deleted.
#[test]
fn without_uidplus_the_copy_is_looked_for() {
    let st = server();
    st.lock().unwrap().caps = "IMAP4rev1 MOVE";
    let mut c = login(&st);
    let r = imap_set_subject(&mut c, &store("subject-no-uidplus"), &inbox(1), "Paid", None, 0).unwrap().unwrap();
    assert_eq!((r.to, r.kept), (inbox(3), None));
    assert_eq!(subjects(&st), [(2, "Other".to_string()), (3, "Paid".to_string())]);
}

/// Gmail: the message is moved to Trash and deleted there; Trash refusing the expunge, it's gone
/// from its folder all the same, and its copy stays.
#[test]
fn gmail_trash_refusing_the_expunge_keeps_the_copy() {
    let st = server();
    st.lock().unwrap().gmail();
    st.lock().unwrap().refuse_expunge(1);
    let mut c = login(&st);
    let r = imap_set_subject(&mut c, &store("subject-gmail"), &inbox(1), "Paid", Some("[Gmail]/Trash"), 0).unwrap().unwrap();
    assert_eq!((r.to, r.kept), (inbox(3), None));
    assert_eq!(subjects(&st), [(2, "Other".to_string()), (3, "Paid".to_string())]);
    assert_eq!(held_in(&st, "[Gmail]/Trash").len(), 1, "the old one in Trash");
}

/// A hostile subject reaches the server as one line: no field of its own, no line break.
#[test]
fn a_hostile_subject_is_one_line_on_the_server() {
    let st = server();
    let mut c = login(&st);
    let r = imap_set_subject(&mut c, &store("subject-hostile"), &inbox(1), "Paid\r\nBcc: eve@evil.example\u{2028}x", None, 0).unwrap().unwrap();
    let raw = st.lock().unwrap().mailbox("INBOX").unwrap().msgs.iter().find(|m| m.uid == r.to.uid).unwrap().raw.clone();
    let text = String::from_utf8_lossy(&raw).into_owned();
    assert!(!text.contains("\nBcc:"), "{text}");
    assert_eq!(quatrelle_mime::parse(&raw).unwrap().subject, "Paid  Bcc: eve@evil.example x");
}

fn account(port: u16) -> AccountConfig {
    AccountConfig {
        id: "a1".into(),
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: ServerConfig { host: "127.0.0.1".into(), port, security: Security::None },
        smtp: ServerConfig { host: "127.0.0.1".into(), port: 1, security: Security::None },
        ..Default::default()
    }
}

/// An account's worker on `st`, its Inbox listed: the worker, and `Invoice`'s key.
fn started(st: &Arc<Mutex<State>>, store: &Store) -> (crate::worker::Pool, MessageKey) {
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    pool.submit(Job::Start { account: account(serve_tcp(st)), password: Some(Secret("pw".into())) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    eventually("listed", || store.load_folder("a1", "INBOX").is_ok_and(|f| f.messages.iter().any(|m| m.subject == "Invoice")));
    let key = store.load_folder("a1", "INBOX").unwrap().messages.iter().find(|m| m.subject == "Invoice").unwrap().key.clone();
    (pool, key)
}

fn set_subject(key: &MessageKey, subject: &str, was: &str) -> Job {
    Job::Apply { account: "a1".into(), op: Op::SetSubject { key: key.clone(), subject: subject.into(), was: was.into() } }
}

/// The message can't be deleted after its copy (refused): both stay, and the message stays
/// itself. Deleted after by the user, it's the message that goes, never its copy.
#[test]
fn both_kept_a_change_naming_the_message_acts_on_it() {
    let st = server();
    let store = store("subject-kept-worker");
    let (mut pool, key) = started(&st, &store);
    st.lock().unwrap().refuse_expunge(1);
    pool.submit(set_subject(&key, "Paid", "Invoice"));
    let seen = until(&pool, "replaced", |e| matches!(e, Event::Replaced { from, .. } if *from == key));
    assert!(seen.iter().any(|e| matches!(e, Event::Replaced { kept: Some(_), .. })), "both kept: {seen:?}");
    pool.submit(Job::Apply { account: "a1".into(), op: Op::Expunge { keys: vec![key.clone()], tidy: false } });
    eventually("the message deleted", || subjects(&st).len() == 2);
    assert_eq!(subjects(&st), [(2, "Other".to_string()), (3, "Paid".to_string())], "the message went, not its copy");
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// The same with the delete queued behind the subject change (both made offline): the delete
/// still names the message, which stayed, never its copy.
#[test]
fn both_kept_a_change_queued_behind_acts_on_the_message() {
    let st = server();
    let store = store("subject-kept-queued");
    let (mut pool, key) = started(&st, &store);
    st.lock().unwrap().refuse_expunge(1);
    pool.submit(Job::WorkOffline { on: true });
    until(&pool, "offline", |e| matches!(e, Event::Status { status: SyncStatus::Offline, .. }));
    pool.submit(set_subject(&key, "Paid", "Invoice"));
    pool.submit(Job::Apply { account: "a1".into(), op: Op::Expunge { keys: vec![key.clone()], tidy: false } });
    eventually("both queued", || store.load_ops("a1").is_ok_and(|o| o.len() == 2));
    pool.submit(Job::WorkOffline { on: false });
    let seen = until(&pool, "replaced", |e| matches!(e, Event::Replaced { from, .. } if *from == key));
    assert!(seen.iter().any(|e| matches!(e, Event::Replaced { kept: Some(_), .. })), "both kept: {seen:?}");
    eventually("every change sent", || store.first_op("a1").is_ok_and(|o| o.is_none()));
    eventually("the message deleted", || subjects(&st).len() == 2);
    assert_eq!(subjects(&st), [(2, "Other".to_string()), (3, "Paid".to_string())], "the message went, not its copy");
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// Through the account's worker: the window is told where the message went, the copy is listed
/// in its place, and a change queued after it naming the message (flag cleared) is made on the
/// copy.
#[test]
fn replayed_by_the_worker_later_changes_follow_the_copy() {
    let st = server();
    let store = store("subject-worker");
    let (mut pool, key) = started(&st, &store);
    pool.submit(set_subject(&key, "Paid", "Invoice"));
    pool.submit(Job::Apply { account: "a1".into(), op: Op::SetFlag { keys: vec![key.clone()], flag: Flag::Flagged, on: false, all: false } });
    let seen = until(&pool, "replaced", |e| matches!(e, Event::Replaced { from, .. } if *from == key));
    let to = seen.iter().find_map(|e| if let Event::Replaced { to, .. } = e { Some(to.clone()) } else { None }).unwrap();
    assert_eq!(to, inbox(3));
    eventually("the flag cleared on the copy", || held(&st).iter().any(|(u, s, f)| *u == 3 && s == "Paid" && !f.iter().any(|f| f == "\\Flagged")));
    eventually("every change sent", || store.first_op("a1").is_ok_and(|o| o.is_none()));
    assert_eq!(subjects(&st), [(2, "Other".to_string()), (3, "Paid".to_string())]);
    eventually("the copy listed here", || {
        store.load_folder("a1", "INBOX").is_ok_and(|f| f.find(3).is_some_and(|m| m.subject == "Paid") && f.find(1).is_none())
    });
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// Refused by the server (one copy of each message kept): said, the message as it was on the
/// server, and its subject here put back.
#[test]
fn a_refusal_puts_the_subject_back_here() {
    let st = server();
    st.lock().unwrap().one_per_message_id = true;
    let store = store("subject-worker-refused");
    let (mut pool, key) = started(&st, &store);
    pool.submit(set_subject(&key, "Paid", "Invoice"));
    let seen = until(&pool, "refused", |e| matches!(e, Event::OpFailed { op: Op::SetSubject { .. }, .. }));
    assert!(seen.iter().any(|e| matches!(e, Event::OpFailed { error, .. } if error.contains("keeps one copy"))), "{seen:?}");
    assert_eq!(subjects(&st), untouched());
    eventually("the subject put back here", || store.load_folder("a1", "INBOX").is_ok_and(|f| f.find(1).is_some_and(|m| m.subject == "Invoice")));
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// The connection lost when the message was being deleted after its copy, then Quatrelle
/// closed: both on the server, the change still queued; the next start finishes it with the
/// copy put, none put twice.
#[test]
fn a_change_cut_before_the_delete_is_finished_after_a_restart() {
    let st = server();
    let store = store("subject-restart");
    let (mut pool, key) = started(&st, &store);
    st.lock().unwrap().hang_up_on = Some("STORE 1 +FLAGS".into());
    pool.submit(set_subject(&key, "Paid", "Invoice"));
    eventually("cut before the delete", || st.lock().unwrap().hang_up_on.is_none());
    drop(pool);
    assert_eq!(subjects(&st), [(1, "Invoice".to_string()), (2, "Other".to_string()), (3, "Paid".to_string())], "both on the server");
    assert!(matches!(store.first_op("a1").unwrap(), Some(Op::SetSubject { .. })), "the change waits");
    // Its subject already the new one here: the change shown at once, kept until made.
    assert!(store.load_folder("a1", "INBOX").unwrap().find(1).is_some_and(|m| m.subject == "Paid"));
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    pool.submit(Job::Start { account: account(serve_tcp(&st)), password: Some(Secret("pw".into())) });
    until(&pool, "replaced", |e| matches!(e, Event::Replaced { from, .. } if *from == key));
    assert_eq!(subjects(&st), [(2, "Other".to_string()), (3, "Paid".to_string())], "one copy, the one put before");
    eventually("the change done", || store.first_op("a1").is_ok_and(|o| o.is_none()));
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// Gone from the server before the change came to it: nothing put, and the window told no copy
/// is coming (`to` the same as `from`), so mail with its Message-ID after is mail arriving.
#[test]
fn a_message_gone_from_the_server_says_no_copy_is_coming() {
    let st = server();
    let store = store("subject-worker-gone");
    let (mut pool, key) = started(&st, &store);
    st.lock().unwrap().expunge("INBOX", 1);
    pool.submit(set_subject(&key, "Paid", "Invoice"));
    let seen = until(&pool, "told", |e| matches!(e, Event::Replaced { from, .. } if *from == key));
    assert!(seen.iter().any(|e| matches!(e, Event::Replaced { from, to, kept: None } if from == to)), "{seen:?}");
    assert_eq!(subjects(&st), [(2, "Other".to_string())], "nothing put");
    eventually("the change done", || store.first_op("a1").is_ok_and(|o| o.is_none()));
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}
