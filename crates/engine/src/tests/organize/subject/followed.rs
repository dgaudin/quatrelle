// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a message replaced on its server by its copy with a new subject
//! ([`Event::Replaced`]). What pointed at the message points at the copy: the selection, the
//! message open and its window, Undo, the Answered mark a reply owes it, its follow-up, a Search
//! Folder open, the lists kept in memory. And the copy coming in isn't new mail.

use super::*;

/// On a server, the message open and its subject changed; the change kept by the account's
/// thread. The copy's key, as the server will name it.
fn changed(name: &str) -> (Session, String, MessageKey, MessageKey) {
    let (mut s, account, key) = on_a_server(name);
    s.prefs.notify = true;
    s.prefs.envelope = true;
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.run("mail.editSubject", &json!({"subject": "Paid"})).unwrap();
    kept_by_the_thread(&mut s);
    let to = MessageKey { uid: 8, ..key.clone() };
    (s, account, key, to)
}

/// The copy as the server lists it: with the marks the message has (read once opened, in
/// category `work`).
fn the_copy(s: &mut Session, key: &MessageKey) -> Summary {
    let flags = s.folder_state(&key.account, &key.folder).messages.iter().find(|m| m.key.uid == key.uid).map(|m| m.flags.clone());
    let flags = flags.unwrap_or_else(|| Flags { keywords: vec!["work".into()], ..Default::default() });
    Summary { received: NOW, ..copy_of(MAIL, key, 8, "Paid", flags) }
}

/// The server's word that the change was made: the account's thread has taken it off its
/// journal, kept the copy's source, and said where the copy went.
fn said(s: &mut Session, account: &str, from: &MessageKey, to: &MessageKey, kept: Option<&str>) {
    let store = s.store.clone().unwrap();
    let op = Op::SetSubject { key: from.clone(), subject: "Paid".into(), was: "Invoice 42".into() };
    store.remove_op_then(account, &op, |_| {}).unwrap();
    store.write_body(to, &quatrelle_mime::with_subject(MAIL, "Paid")).unwrap();
    s.apply(Event::Replaced { from: from.clone(), to: to.clone(), kept: kept.map(str::to_string) });
}

/// Whether a rule flagged message `uid` (a change asked for it).
fn flagged_by_a_rule(jobs: &[Job], uid: u32) -> bool {
    jobs.iter().any(|j| matches!(j, Job::Apply { op: Op::SetFlag { keys, on: true, .. }, .. } if keys.iter().any(|k| k.uid == uid)))
}

/// Unread in the Inbox, as its list counts them.
fn unread(s: &mut Session, account: &str) -> usize {
    s.folder_state(account, "INBOX").messages.iter().filter(|m| !m.flags.seen).count()
}

/// Another message from Ana, unread, come in after: `uid`.
fn next_one(key: &MessageKey, uid: u32) -> Summary {
    Summary { message_id: "43@x.example".into(), received: NOW, ..copy_of(MAIL, key, uid, "Invoice 43", Flags::default()) }
}

/// A rule flagging Ana's mail, as it comes in.
fn flag_anas_mail(s: &mut Session) {
    let rule = json!({"name": "Ana", "conditions": [{"if": "from", "value": "ana@"}], "actions": [{"do": "flag"}]});
    s.run("rules.add", &json!({ "rule": rule })).unwrap();
    s.take_jobs();
}

/// The server said where the copy went, then listed it in the message's place: the copy isn't
/// announced, filed by a rule, added to the envelope or counted unread once more; the next
/// message, all of that.
#[test]
fn the_copy_coming_in_is_not_new_mail() {
    let (mut s, account, key, to) = changed("subject-not-new");
    flag_anas_mail(&mut s);
    let copy = the_copy(&mut s, &key);
    let was_unread = unread(&mut s, &account);
    said(&mut s, &account, &key, &to, None);
    listed(&mut s, &account, 9, vec![copy.clone()]);
    assert!(s.new_mail.is_empty(), "{:?}", s.new_mail);
    assert!(s.envelope_keys().is_empty(), "{:?}", s.envelope_keys());
    let jobs = s.take_jobs();
    assert!(!flagged_by_a_rule(&jobs, 8), "no rule ran: {jobs:?}");
    assert_eq!(unread(&mut s, &account), was_unread, "as many unread as before");
    // Mail with another Message-ID after it is new mail, and the rule runs on it.
    listed(&mut s, &account, 10, vec![copy, next_one(&key, 9)]);
    assert_eq!(s.new_mail.iter().map(|m| m.key.uid).collect::<Vec<_>>(), [9]);
    assert_eq!(s.envelope_keys().iter().map(|k| k.uid).collect::<Vec<_>>(), [9]);
    assert!(flagged_by_a_rule(&s.take_jobs(), 9), "the rule ran on it");
}

/// Refused with its copy put and not taken away again, or given up after the connection was lost
/// each time (the copy may have been put): the message shows its subject again, and the copy
/// coming in beside it isn't new mail: not announced, no rule runs on it. A plain refusal (no
/// copy put) lets mail with the Message-ID be new mail again.
#[test]
fn a_copy_left_by_a_refused_change_is_not_new_mail() {
    let given_up = format!("{} (closed)", quatrelle_model::job::GIVEN_UP);
    for (error, stays) in [(quatrelle_model::job::COPY_STAYS, true), (given_up.as_str(), true), ("this folder can only be read", false)] {
        let (mut s, account, key, to) = changed("subject-copy-left");
        flag_anas_mail(&mut s);
        // The account's thread puts the list back as the refusal comes.
        let store = s.store.clone().unwrap();
        let op = Op::SetSubject { key: key.clone(), subject: "Paid".into(), was: "Invoice 42".into() };
        store.remove_op_then(&account, &op, |_| {}).unwrap();
        store.apply_op(&account, &Op::SetSubject { key: key.clone(), subject: "Invoice 42".into(), was: "Paid".into() }).unwrap();
        s.apply(Event::OpFailed { account: account.clone(), op, error: error.to_string() });
        assert_eq!(shown(&s).as_deref(), Some("Invoice 42"), "{error}");
        assert_eq!(s.subjects.awaits(&key), stays, "{error}");
        let message = s.folder_state(&account, "INBOX").messages.iter().find(|m| m.key == key).map(|m| (**m).clone()).unwrap();
        let copy = Summary { received: NOW, ..copy_of(MAIL, &key, to.uid, "Paid", Flags::default()) };
        listed(&mut s, &account, 9, vec![message, copy]);
        let jobs = s.take_jobs();
        assert_eq!(s.new_mail.is_empty(), stays, "{error}: {:?}", s.new_mail);
        assert_eq!(flagged_by_a_rule(&jobs, to.uid), !stays, "{error}: {jobs:?}");
    }
}

/// While the copy is awaited, mail coming in with the message's Message-ID but another subject (a
/// second delivery, or a sender who knows the Message-ID) is new mail: announced, and the rule
/// runs on it. One with the subject asked is the copy, and only one: a second is new mail.
#[test]
fn mail_with_the_message_id_is_the_copy_only_with_the_subject_asked() {
    let (mut s, account, key, _) = changed("subject-same-id-other");
    flag_anas_mail(&mut s);
    let copy = the_copy(&mut s, &key);
    let stranger = Summary { received: NOW, ..copy_of(MAIL, &key, 9, "Invoice 42 again", Flags::default()) };
    listed(&mut s, &account, 10, vec![copy.clone(), stranger.clone()]);
    assert_eq!(s.new_mail.iter().map(|m| m.key.uid).collect::<Vec<_>>(), [9], "the copy isn't announced; the other one is");
    let jobs = s.take_jobs();
    assert!(!flagged_by_a_rule(&jobs, 8) && flagged_by_a_rule(&jobs, 9), "{jobs:?}");
    // The rule's change kept by the account's thread, and told back.
    let store = s.store.clone().unwrap();
    for j in jobs {
        if let Job::Apply { account, op } = j {
            store.add_op(&account, op.clone()).unwrap();
            for folder in store.apply_op(&account, &op).unwrap() {
                s.apply(Event::FolderChanged { account: account.clone(), folder });
            }
        }
    }
    let twin = Summary { received: NOW, ..copy_of(MAIL, &key, 10, "Paid", Flags::default()) };
    listed(&mut s, &account, 11, vec![copy, stranger, twin]);
    assert!(s.new_mail.iter().any(|m| m.key.uid == 10), "a second one with the subject asked is announced: {:?}", s.new_mail);
    assert!(flagged_by_a_rule(&s.take_jobs(), 10), "the rule ran on it");
}

/// The copy listed (by the server's push) before the server's word: not new mail either, and the
/// message open follows it rather than closing; the word coming after changes nothing more.
#[test]
fn the_copy_listed_before_the_word_is_not_new_mail() {
    let (mut s, account, key, to) = changed("subject-listed-first");
    flag_anas_mail(&mut s);
    let copy = the_copy(&mut s, &key);
    listed(&mut s, &account, 10, vec![copy, next_one(&key, 9)]);
    assert_eq!(s.new_mail.iter().map(|m| m.key.uid).collect::<Vec<_>>(), [9], "the copy isn't announced; the next one is");
    let jobs = s.take_jobs();
    assert!(!flagged_by_a_rule(&jobs, 8) && flagged_by_a_rule(&jobs, 9), "{jobs:?}");
    assert_eq!(s.reading.as_ref().map(|r| r.key.clone()), Some(to.clone()), "the message open is the copy");
    assert!(s.reading.as_ref().is_some_and(|r| r.parsed.is_some()), "still shown");
    said(&mut s, &account, &key, &to, None);
    assert_eq!(s.new_mail.len(), 1);
    assert_eq!(s.reading.as_ref().map(|r| r.key.clone()), Some(to));
}

/// The selection, the message open, its own window (and its zoom) follow the copy; nothing is
/// closed.
#[test]
fn the_selection_and_the_message_open_follow_the_copy() {
    let (mut s, account, key, to) = changed("subject-selection");
    let copy = the_copy(&mut s, &key);
    s.pop_out(&key).unwrap();
    s.run("view.zoom", &json!({"key": key.to_id(), "percent": 150})).unwrap();
    assert_eq!(s.selection, std::slice::from_ref(&key));
    said(&mut s, &account, &key, &to, None);
    assert_eq!(s.selection, std::slice::from_ref(&to));
    assert_eq!(s.focus.as_ref(), Some(&to));
    let r = s.reading.as_ref().unwrap();
    assert_eq!((r.key.clone(), r.parsed.as_ref().map(|p| p.subject.clone())), (to.clone(), Some("Paid".into())));
    assert_eq!(s.windows.iter().map(|w| w.key.clone()).collect::<Vec<_>>(), std::slice::from_ref(&to));
    assert_eq!(s.window_zoom(&to), 150);
    // The folder read again: the copy alone; still open.
    listed(&mut s, &account, 9, vec![copy]);
    assert_eq!(s.reading.as_ref().map(|r| r.key.clone()), Some(to.clone()));
    assert_eq!(s.windows.len(), 1);
    assert_eq!(s.take_replaced(), [(key, to)], "for the window to follow what it keeps by message");
}

/// The lists kept in memory have the copy in the message's place before the folder is read
/// again; its source is the copy's.
#[test]
fn the_cache_has_the_copy_in_its_place() {
    let (mut s, account, key, to) = changed("subject-cache");
    said(&mut s, &account, &key, &to, None);
    let keys: Vec<MessageKey> = s.folder_state(&account, "INBOX").messages.iter().map(|m| m.key.clone()).collect();
    assert_eq!(keys, std::slice::from_ref(&to));
    assert_eq!(subjects(&s), ["Paid"]);
    assert_eq!(s.list.iter().map(|m| m.key.clone()).collect::<Vec<_>>(), std::slice::from_ref(&to));
    let raw = s.store.as_ref().unwrap().read_body(&to).unwrap();
    assert_eq!(quatrelle_mime::parse(&raw).unwrap().subject, "Paid");
}

/// The message couldn't be deleted after its copy was checked: both are there, the message open
/// stays open, and that's said.
#[test]
fn both_kept_are_both_listed_and_said() {
    let (mut s, account, key, to) = changed("subject-both");
    said(&mut s, &account, &key, &to, Some("the server didn't delete it"));
    let mut keys: Vec<u32> = s.folder_state(&account, "INBOX").messages.iter().map(|m| m.key.uid).collect();
    keys.sort_unstable();
    assert_eq!(keys, [7, 8]);
    assert_eq!(s.reading.as_ref().map(|r| r.key.clone()), Some(to));
    assert!(s.notices.iter().any(|n| n.error && n.text.contains("both are in its folder") && n.text.contains("didn't delete")), "{:?}", s.notices);
}

/// Undo after the copy: the subject asked back of the copy; a flag set before, undone after,
/// taken off the copy.
#[test]
fn undo_asks_the_copy() {
    let (mut s, account, key) = on_a_server("subject-undo");
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.run("mail.flag", &json!({"key": key.to_id()})).unwrap();
    s.run("mail.editSubject", &json!({"subject": "Paid"})).unwrap();
    kept_by_the_thread(&mut s);
    let to = MessageKey { uid: 8, ..key.clone() };
    said(&mut s, &account, &key, &to, None);
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(subject_job(&s.take_jobs()), Some((to.clone(), "Invoice 42".into(), "Paid".into())));
    s.run("edit.undo", &json!({})).unwrap();
    let jobs = s.take_jobs();
    let unflagged = jobs.iter().any(|j| matches!(j, Job::Apply { op: Op::SetFlag { keys, on: false, .. }, .. } if *keys == [to.clone()]));
    assert!(unflagged, "{jobs:?}");
}

/// A reply waiting in the Outbox when the message was replaced: once it goes, the copy is
/// marked Answered, not the message gone.
#[test]
fn a_reply_waiting_marks_the_copy_answered() {
    let (mut s, account, key) = on_a_server("subject-replied");
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.run("mail.reply", &json!({})).unwrap();
    s.run("compose.send", &json!({})).unwrap();
    let send_id = match s.take_jobs().into_iter().find(|j| matches!(j, Job::Send { .. })) {
        Some(Job::Send { id, .. }) => id,
        other => panic!("{other:?}"),
    };
    s.apply(Event::Queued { account: account.clone(), id: send_id, error: "offline".into() });
    s.run("mail.editSubject", &json!({"key": key.to_id(), "subject": "Paid"})).unwrap();
    kept_by_the_thread(&mut s);
    let to = MessageKey { uid: 8, ..key.clone() };
    said(&mut s, &account, &key, &to, None);
    s.apply(Event::Sent { account: account.clone(), id: send_id });
    let jobs = s.take_jobs();
    let marked = jobs.iter().find_map(|j| match j {
        Job::Apply { op: Op::SetFlag { keys, flag: quatrelle_model::Flag::Answered, on: true, .. }, .. } => Some(keys.clone()),
        _ => None,
    });
    assert_eq!(marked, Some(vec![to]), "{jobs:?}");
}

/// A follow-up's date is kept by the message's Message-ID: the copy has it.
#[test]
fn a_follow_up_follows_the_copy() {
    let (mut s, account, key) = on_a_server("subject-follow-up");
    s.run("mail.flag", &json!({"key": key.to_id(), "due": "2026-12-20"})).unwrap();
    kept_by_the_thread(&mut s);
    let m = s.folder_state(&account, "INBOX").messages[0].clone();
    let due = s.follow_up_due(&m);
    assert!(due.is_some());
    s.run("mail.editSubject", &json!({"key": key.to_id(), "subject": "Paid"})).unwrap();
    kept_by_the_thread(&mut s);
    let to = MessageKey { uid: 8, ..key.clone() };
    let copy = the_copy(&mut s, &key);
    assert!(copy.flags.flagged, "flagged, as the message is");
    said(&mut s, &account, &key, &to, None);
    listed(&mut s, &account, 9, vec![copy]);
    let copy = s.folder_state(&account, "INBOX").messages[0].clone();
    assert_eq!(copy.key, to);
    assert_eq!(s.follow_up_due(&copy), due);
}

/// A Search Folder open with the message in it: the copy is in its place, selected.
#[test]
fn a_search_folder_open_has_the_copy() {
    let (mut s, account, key) = on_a_server("subject-search-folder");
    s.run("searchFolder.create", &json!({"name": "From Ana", "query": "from:ana"})).unwrap();
    assert_eq!(s.list.iter().map(|m| m.key.clone()).collect::<Vec<_>>(), std::slice::from_ref(&key));
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.run("mail.editSubject", &json!({"subject": "Paid"})).unwrap();
    kept_by_the_thread(&mut s);
    let to = MessageKey { uid: 8, ..key.clone() };
    let copy = the_copy(&mut s, &key);
    said(&mut s, &account, &key, &to, None);
    listed(&mut s, &account, 9, vec![copy]);
    assert_eq!(s.open_search_folder_name(), Some("From Ana"));
    assert_eq!(s.list.iter().map(|m| (m.key.clone(), m.subject.clone())).collect::<Vec<_>>(), [(to.clone(), "Paid".into())]);
    assert_eq!(s.selection, [to]);
}
