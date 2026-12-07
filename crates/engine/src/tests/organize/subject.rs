// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a received message's subject changed (adapted from upstream 8b0e7fa), as
//! Outlook lets one be changed to keep mail in order: shown at once, asked of the server like a
//! flag, kept across a restart, put back when refused, rewritten here where the mail is kept
//! here. What follows a message replaced by its copy is in `subject/followed.rs`.

use quatrelle_model::{Flags, MessageKey, Summary};

use super::*;

mod edited;
mod followed;

const MAIL: &[u8] = b"From: Ana <ana@x.example>\r\nTo: zoe@example.org\r\nSubject: Invoice 42\r\nMessage-ID: <42@x.example>\r\nDate: Mon, 2 Nov 2026 10:00:00 +0000\r\n\r\nPlease pay.\r\n";

/// A session on an IMAP account whose Inbox holds one message, unread, in category `work`, its
/// source downloaded; the Inbox open. Its key.
fn on_a_server(name: &str) -> (Session, String, MessageKey) {
    on_a_server_with(name, MAIL)
}

/// [`on_a_server`], the message being `mail`.
fn on_a_server_with(name: &str, mail: &[u8]) -> (Session, String, MessageKey) {
    on_an_account(name, mail, json!({"email": "zoe@example.org", "password": "pw"}))
}

/// [`on_a_server_with`], the account added with `add`.
fn on_an_account(name: &str, mail: &[u8], add: Value) -> (Session, String, MessageKey) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let account = s.run("account.add", &add).unwrap()["account"].as_str().unwrap().to_string();
    let folder =
        |path: &str, role| quatrelle_model::Folder { account: account.clone(), path: path.into(), role, selectable: true, ..Default::default() };
    let folders = vec![folder("INBOX", FolderRole::Inbox), folder("Drafts", FolderRole::Drafts)];
    let store = s.store.clone().unwrap();
    store.save_folders(&account, &folders).unwrap();
    s.apply(Event::Folders { account: account.clone(), folders });
    let key = MessageKey { account: account.clone(), folder: "INBOX".into(), validity: 9, uid: 7 };
    let flags = Flags { keywords: vec!["work".into()], ..Default::default() };
    let m: Summary = quatrelle_mime::summary_from_full(mail, key.clone(), flags, 0, NOW);
    store
        .save_folder(&account, "INBOX", &quatrelle_store::FolderState { validity: 9, uid_next: 8, messages: vec![m], ..Default::default() })
        .unwrap();
    store.write_body(&key, mail).unwrap();
    s.apply(Event::FolderChanged { account: account.clone(), folder: "INBOX".into() });
    s.run("folder.open", &json!({"account": account, "folder": "INBOX"})).unwrap();
    s.take_jobs();
    (s, account, key)
}

fn subjects(s: &Session) -> Vec<&str> {
    s.list.iter().map(|m| m.subject.as_str()).collect()
}

/// The subject a message open shows (its header, as parsed).
fn shown(s: &Session) -> Option<String> {
    s.reading.as_ref().and_then(|r| r.parsed.as_ref()).map(|p| p.subject.clone())
}

/// The change asked of the server.
fn subject_job(jobs: &[Job]) -> Option<(MessageKey, String, String)> {
    jobs.iter().find_map(|j| match j {
        Job::Apply { op: Op::SetSubject { key, subject, was }, .. } => Some((key.clone(), subject.clone(), was.clone())),
        _ => None,
    })
}

/// The jobs asked, kept by the account's thread as the pool keeps them until the server has them,
/// and told back as it tells them (each folder changed: the echo of a change made here).
fn kept_by_the_thread(s: &mut Session) {
    let store = s.store.clone().unwrap();
    for j in s.take_jobs() {
        if let Job::Apply { account, op } = j {
            store.add_op(&account, op.clone()).unwrap();
            for folder in store.apply_op(&account, &op).unwrap() {
                s.apply(Event::FolderChanged { account: account.clone(), folder });
            }
        }
    }
}

/// The folder as the server's list has it after the change: `messages` only.
fn listed(s: &mut Session, account: &str, uid_next: u32, messages: Vec<Summary>) {
    let store = s.store.clone().unwrap();
    store.save_folder(account, "INBOX", &quatrelle_store::FolderState { validity: 9, uid_next, messages, ..Default::default() }).unwrap();
    s.apply(Event::FolderChanged { account: account.into(), folder: "INBOX".into() });
}

/// The message as its copy with `subject`, under `uid`, with `flags`.
fn copy_of(mail: &[u8], key: &MessageKey, uid: u32, subject: &str, flags: Flags) -> Summary {
    quatrelle_mime::summary_from_full(&quatrelle_mime::with_subject(mail, subject), MessageKey { uid, ..key.clone() }, flags, 0, NOW)
}

/// On a server: shown at once (the list, the message open), asked of the server with the subject
/// it had; Undo asks for that back.
#[test]
fn a_subject_changes_at_once_and_is_asked_of_the_server() {
    let (mut s, _account, key) = on_a_server("subject-server");
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    let r = s.run("mail.editSubject", &json!({"subject": "  [Paid] Invoice 42\n"})).unwrap();
    assert_eq!(r["subject"], "[Paid] Invoice 42", "made one line");
    assert_eq!(subjects(&s), ["[Paid] Invoice 42"]);
    assert_eq!(shown(&s).as_deref(), Some("[Paid] Invoice 42"));
    let jobs = s.take_jobs();
    assert_eq!(subject_job(&jobs), Some((key.clone(), "[Paid] Invoice 42".into(), "Invoice 42".into())), "{jobs:?}");
    assert!(s.subjects.awaits(&key), "its copy awaited");
    // Its source here is the server's until the server has the change.
    assert_eq!(s.store.as_ref().unwrap().read_body(&key).as_deref(), Some(MAIL));
    // The same again: nothing asked.
    s.run("mail.editSubject", &json!({"subject": "[Paid] Invoice 42"})).unwrap();
    assert_eq!(subject_job(&s.take_jobs()), None);

    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(subjects(&s), ["Invoice 42"]);
    assert_eq!(subject_job(&s.take_jobs()), Some((key, "Invoice 42".into(), "[Paid] Invoice 42".into())));
}

/// A stranger's text: line breaks and control characters can't make a header line of their own,
/// and a subject longer than any is cut, at a character's edge.
#[test]
fn a_hostile_subject_is_one_line_and_bounded() {
    let (mut s, _account, key) = on_a_server("subject-hostile");
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.run("mail.editSubject", &json!({"subject": "Paid\r\nBcc: eve@evil.example\u{0}\u{85}\u{2028}x\ty"})).unwrap();
    let (_, subject, _) = subject_job(&s.take_jobs()).unwrap();
    assert!(!subject.chars().any(|c| c.is_control() || c == '\u{2028}'), "{subject:?}");
    assert!(subject.starts_with("Paid") && subject.contains("Bcc: eve"), "{subject:?}");
    let long = "é".repeat(quatrelle_mime::SUBJECT_MAX + 50);
    s.run("mail.editSubject", &json!({"subject": long})).unwrap();
    let (_, subject, _) = subject_job(&s.take_jobs()).unwrap();
    assert_eq!(subject.chars().count(), quatrelle_mime::SUBJECT_MAX);
    assert_eq!(shown(&s), Some(subject));
}

/// Offline, the change waiting for the server: the message opened again shows its new subject
/// (its source here is the server's until then), in its own window and the reading pane, after
/// Quatrelle starts again too.
#[test]
fn a_message_opened_again_shows_the_subject_waiting() {
    let (mut s, account, key) = on_a_server("subject-waiting");
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.run("mail.editSubject", &json!({"subject": "Paid"})).unwrap();
    kept_by_the_thread(&mut s);
    s.pop_out(&key).unwrap();
    assert_eq!(s.windows[0].parsed.as_ref().map(|p| p.subject.as_str()), Some("Paid"), "its window");

    let root = s.store.as_ref().unwrap().root().to_path_buf();
    drop(s);
    let mut s = Session::open(Some(Store::open(&root).unwrap()), quatrelle_model::dates::Clock::new(NOW, 0));
    s.run("folder.open", &json!({"account": account, "folder": "INBOX"})).unwrap();
    assert_eq!(subjects(&s), ["Paid"]);
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    assert_eq!(shown(&s).as_deref(), Some("Paid"), "opened again after a start");
    // Still waiting for the server: the account's thread has it.
    assert!(s.store.as_ref().unwrap().load_ops(&account).unwrap().iter().any(|op| matches!(op, Op::SetSubject { subject, .. } if subject == "Paid")));
}

/// Refused by the server: the subject it has is shown again, and why it wasn't changed is said.
#[test]
fn a_subject_the_server_refuses_is_put_back() {
    let (mut s, account, key) = on_a_server("subject-refused");
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.run("mail.editSubject", &json!({"subject": "Paid"})).unwrap();
    assert!(s.subjects.awaits(&key), "its copy awaited");
    let op = Op::SetSubject { key: key.clone(), subject: "Paid".into(), was: "Invoice 42".into() };
    // The account's thread puts the list back as the refusal comes.
    kept_by_the_thread(&mut s);
    let store = s.store.clone().unwrap();
    store.remove_op_then(&account, &op, |_| {}).unwrap();
    store.apply_op(&account, &Op::SetSubject { key: key.clone(), subject: "Invoice 42".into(), was: "Paid".into() }).unwrap();
    s.apply(Event::OpFailed { account: account.clone(), op, error: "this server keeps one copy of a message, so its subject can't change".into() });
    assert!(!s.subjects.awaits(&key), "no copy coming");
    assert_eq!(shown(&s).as_deref(), Some("Invoice 42"));
    assert_eq!(subjects(&s), ["Invoice 42"]);
    assert!(s.notices.iter().any(|n| n.error && n.text.contains("subject couldn't be changed") && n.text.contains("one copy")), "{:?}", s.notices);
}

/// Changed twice, the first refused while the second still waits: the second is what's shown,
/// not the subject before the first, until it's made or refused too.
#[test]
fn a_refusal_with_another_change_waiting_shows_that_one() {
    let (mut s, account, key) = on_a_server("subject-refused-then");
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.run("mail.editSubject", &json!({"subject": "Paid"})).unwrap();
    s.run("mail.editSubject", &json!({"subject": "Done"})).unwrap();
    // Kept by the account's thread: the second, from the subject the server has, as the first
    // was refused.
    let store = s.store.clone().unwrap();
    s.take_jobs();
    let later = Op::SetSubject { key: key.clone(), subject: "Done".into(), was: "Invoice 42".into() };
    store.add_op(&account, later.clone()).unwrap();
    store.apply_op(&account, &later).unwrap();
    let op = Op::SetSubject { key: key.clone(), subject: "Paid".into(), was: "Invoice 42".into() };
    s.apply(Event::OpFailed { account: account.clone(), op, error: "this folder can only be read".into() });
    assert_eq!(shown(&s).as_deref(), Some("Done"));
    assert_eq!(subjects(&s), ["Done"]);
}

/// Kept on this computer (the sample's local mailbox, as a data file's): the list and the
/// source here are changed in place, under the same key; Undo puts the subject back.
#[test]
fn a_message_kept_here_is_rewritten_in_place() {
    let mut s = sample_session("subject-local");
    let key = s.list[0].key.clone();
    let was = s.list[0].subject.clone();
    s.run("mail.editSubject", &json!({"key": key.to_id(), "subject": "Résumé: Storyboard"})).unwrap();
    assert!(s.take_jobs().iter().all(|j| !matches!(j, Job::Apply { .. })), "nothing for a server");
    assert!(!s.subjects.awaits(&key), "no copy");
    let store = s.store.clone().unwrap();
    let kept = store.load_folder(&key.account, &key.folder).unwrap();
    assert_eq!(kept.find(key.uid).map(|m| m.subject.clone()).as_deref(), Some("Résumé: Storyboard"));
    let raw = store.read_body(&key).unwrap();
    assert_eq!(quatrelle_mime::parse(&raw).unwrap().subject, "Résumé: Storyboard");
    assert!(String::from_utf8_lossy(&raw).contains("=?utf-8?"), "written as encoded words");
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(store.load_folder(&key.account, &key.folder).unwrap().find(key.uid).map(|m| m.subject.clone()), Some(was.clone()));
    assert_eq!(quatrelle_mime::parse(&store.read_body(&key).unwrap()).unwrap().subject, was);
    done(s);
}

/// No copy is coming: on a POP account (its message rewritten here, under its key), on Exchange
/// (changed where it is), or once the server made the change without one (in place, or the
/// message gone). A message with its Message-ID coming in after is mail arriving.
#[test]
fn where_no_copy_comes_none_is_awaited() {
    let pop = json!({"email": "zoe@example.org", "password": "pw", "pop": true, "popHost": "pop.example.org"});
    let (mut s, _, key) = on_an_account("subject-pop", MAIL, pop);
    s.run("mail.editSubject", &json!({"key": key.to_id(), "subject": "Paid"})).unwrap();
    assert!(!s.subjects.awaits(&key), "POP");

    let ews = json!({"email": "zoe@example.org", "password": "pw", "ews": "https://mail.example.org/EWS/Exchange.asmx"});
    let (mut s, _, key) = on_an_account("subject-ews", MAIL, ews);
    s.run("mail.editSubject", &json!({"key": key.to_id(), "subject": "Paid"})).unwrap();
    assert_eq!(subject_job(&s.take_jobs()), Some((key.clone(), "Paid".into(), "Invoice 42".into())), "asked of Exchange");
    assert!(!s.subjects.awaits(&key), "Exchange");

    let (mut s, account, key) = on_a_server("subject-no-copy");
    s.prefs.notify = true;
    s.run("mail.editSubject", &json!({"key": key.to_id(), "subject": "Paid"})).unwrap();
    assert!(s.subjects.awaits(&key), "its copy awaited");
    // Its folder read again: the change may still be on its way, so the copy is still awaited.
    kept_by_the_thread(&mut s);
    s.apply(Event::FolderChanged { account: account.clone(), folder: "INBOX".into() });
    assert!(s.subjects.awaits(&key));
    // Made by the account's thread with no copy (the message gone, or the subject it had): none
    // is coming.
    s.apply(Event::Replaced { from: key.clone(), to: key.clone(), kept: None });
    assert!(!s.subjects.awaits(&key));
    // Mail with its Message-ID coming in after is new mail.
    let again = copy_of(MAIL, &key, 8, "Invoice 42 (again)", Flags::default());
    let kept = s.store.as_ref().unwrap().load_folder(&account, "INBOX").unwrap().messages;
    listed(&mut s, &account, 9, kept.into_iter().chain([again]).collect());
    assert_eq!(s.new_mail.len(), 1, "{:?}", s.new_mail);
}

/// The changes waiting set aside (the journal damaged: they're never sent), or the account
/// removed: no copy is coming, and mail with the message's Message-ID after is mail arriving. A
/// change still queued after the set-aside has its copy awaited still.
#[test]
fn set_aside_or_the_account_gone_no_copy_is_awaited() {
    let (mut s, account, key) = on_a_server("subject-set-aside");
    s.run("mail.editSubject", &json!({"key": key.to_id(), "subject": "Paid"})).unwrap();
    assert!(s.subjects.awaits(&key));
    // Set aside by the account's thread before it reached the journal: none of it left.
    s.take_jobs();
    s.apply(Event::OpsSetAside { account: account.clone(), count: 1 });
    assert!(!s.subjects.awaits(&key), "set aside");

    s.run("mail.editSubject", &json!({"key": key.to_id(), "subject": "Done"})).unwrap();
    kept_by_the_thread(&mut s);
    s.apply(Event::OpsSetAside { account: account.clone(), count: 1 });
    assert!(s.subjects.awaits(&key), "still queued");
    s.remove_account(&account).unwrap();
    assert!(!s.subjects.awaits(&key), "the account gone");
}

/// Microsoft 365 (Graph) changes it where it is, as Exchange does: asked of the server, no copy
/// awaited (it keeps its key).
#[test]
fn microsoft_365_changes_it_in_place() {
    let (mut s, account, key) = on_a_server("subject-graph");
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == account) {
        a.config.graph = Some(quatrelle_model::GRAPH_URL.into());
    }
    s.run("mail.editSubject", &json!({"key": key.to_id(), "subject": "Paid"})).unwrap();
    assert_eq!(subjects(&s), ["Paid"]);
    assert_eq!(subject_job(&s.take_jobs()), Some((key.clone(), "Paid".into(), "Invoice 42".into())));
    assert!(!s.subjects.awaits(&key), "no copy coming");
}

/// Kept here, its source can't be rewritten (it can't be read): nothing changes, in the list,
/// the message open or its window, and there's nothing to undo.
#[test]
fn a_source_that_cant_be_rewritten_changes_nothing() {
    let mut s = sample_session("subject-local-fails");
    let key = s.list[0].key.clone();
    let was = s.list[0].subject.clone();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.pop_out(&key).unwrap();
    let undo = s.undo.len();
    let store = s.store.clone().unwrap();
    let path = store.body_path(&key);
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir_all(&path).unwrap();
    assert!(s.run("mail.editSubject", &json!({"key": key.to_id(), "subject": "Not kept"})).is_err());
    assert_eq!(store.load_folder(&key.account, &key.folder).unwrap().find(key.uid).map(|m| m.subject.clone()), Some(was.clone()));
    assert_eq!(s.undo.len(), undo, "nothing to undo");
    assert_eq!(shown(&s), Some(was.clone()), "the message open");
    assert_eq!(s.windows[0].parsed.as_ref().map(|p| p.subject.clone()), Some(was.clone()), "its window");
    assert!(s.list.iter().any(|m| m.key == key && m.subject == was), "the list");
    done(s);
}

/// What can't have its subject changed says why; junk params are refused, never a panic.
#[test]
fn refused_where_it_cant_change() {
    let (mut s, account, key) = on_a_server("subject-refusals");
    // A draft, a message waiting to be sent, a message that isn't there.
    let draft = MessageKey { folder: "Drafts".into(), uid: 1, ..key.clone() };
    let m: Summary = quatrelle_mime::summary_from_full(MAIL, draft.clone(), Flags { draft: true, ..Default::default() }, 0, NOW);
    let store = s.store.clone().unwrap();
    store
        .save_folder(&account, "Drafts", &quatrelle_store::FolderState { validity: 9, uid_next: 2, messages: vec![m], ..Default::default() })
        .unwrap();
    s.apply(Event::FolderChanged { account: account.clone(), folder: "Drafts".into() });
    for (k, why) in [
        (draft, "where it's written"),
        (MessageKey { folder: crate::session::OUTBOX.into(), ..key.clone() }, "waiting to be sent"),
        (MessageKey { uid: 99, ..key.clone() }, "isn't here"),
    ] {
        let e = s.run("mail.editSubject", &json!({"key": k.to_id(), "subject": "x"})).unwrap_err().to_string();
        assert!(e.contains(why), "{e}");
    }
    for v in [json!({}), json!({"subject": 5}), json!({"subject": "x", "key": 3}), json!({"subject": "x", "key": "nonsense"})] {
        assert!(s.run("mail.editSubject", &v).is_err(), "{v}");
    }
    // Nothing open, no key: nothing to change.
    assert!(s.run("mail.editSubject", &json!({"subject": "x"})).is_err());
    assert!(subject_job(&s.take_jobs()).is_none());
    assert_eq!(subjects(&s), ["Invoice 42"]);
}
