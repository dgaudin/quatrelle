// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: Ctrl+Z after mail moved or copied to another account.

use quatrelle_model::job::transfer::{TRANSFER_CANCELLED, TRANSFER_UNDO_CHANGED, TRANSFER_UNDO_LAST};

use super::*;
use crate::session::Undo;

/// A lot's messages all filed, the ids of the copies being the numbers they get in Work of `a2`;
/// that folder's list then has them, as its sync brings them.
fn file_all(s: &mut Session, job: &Job) {
    let Job::Transfer { job: transfer::Job::File { account, from, lot, .. } } = job else { panic!("{job:?}") };
    let store = s.store.clone().unwrap();
    let listed = store.load_folder(from, "INBOX").unwrap().messages;
    let mut there = store.load_folder(account, "Work").unwrap();
    let filed = store.update_transfer_lot(from, *lot, |l| {
        let mut filed = Vec::new();
        for e in l.entries.iter_mut().filter(|e| e.needs_source()) {
            let uid = there.messages.iter().map(|m| m.key.uid).max().unwrap_or(0) + 1;
            let mut copy = listed.iter().find(|m| m.key == e.key).unwrap().clone();
            copy.key = MessageKey { account: account.clone(), folder: "Work".into(), validity: there.validity, uid };
            there.messages.push(copy);
            e.state = TransferState::Filed { id: uid.to_string() };
            filed.push((e.key.clone(), uid.to_string()));
        }
        filed
    });
    store.save_folder(account, "Work", &there).unwrap();
    let event = transfer::Event::Filed {
        account: account.clone(),
        from: from.clone(),
        lot: *lot,
        filed: filed.unwrap().unwrap(),
        numbers: Vec::new(),
        kept: Vec::new(),
        more: false,
        halt: None,
    };
    s.apply(Event::Transfer { event });
    s.apply(Event::FolderChanged { account: account.clone(), folder: "Work".into() });
}

fn trash() -> quatrelle_model::Folder {
    quatrelle_model::Folder { path: "Trash".into(), name: Some("Trash".into()), role: FolderRole::Trash, selectable: true, ..Default::default() }
}

/// The Inbox of `a1` sent to Work of `a2`, all the way.
fn sent(name: &str, subjects: &[&str], command: &str) -> Session {
    let mut s = three_accounts(name, subjects);
    let trash = trash();
    s.accounts.iter_mut().filter(|a| a.config.id != "a3").for_each(|a| a.folders.push(trash.clone()));
    let jobs = send_all(&mut s, command);
    net(&mut s, &jobs[0], 20, None, None);
    let jobs = s.take_jobs();
    file_all(&mut s, &jobs[0]);
    s.take_jobs();
    s
}

/// The question Undo asks the target account, and its answer: the copies its folder still has
/// but those in `gone`.
fn answer(s: &mut Session, gone: &[&str], read: bool) -> Vec<Job> {
    let jobs = s.take_jobs();
    answer_to(s, jobs, gone, read)
}

fn answer_to(s: &mut Session, jobs: Vec<Job>, gone: &[&str], read: bool) -> Vec<Job> {
    let ask = jobs.iter().find_map(|j| {
        if let Job::Transfer { job: transfer::Job::Find { account, folder, undo, ids, .. } } = j {
            Some((account.clone(), folder.clone(), *undo, ids.clone()))
        } else {
            None
        }
    });
    let (account, folder, undo, ids) = ask.unwrap_or_else(|| panic!("the copies are looked for: {jobs:?}"));
    let list = s.store.as_ref().unwrap().load_folder(&account, &folder).unwrap();
    let asked = ids.clone();
    let found =
        ids.into_iter().filter(|id| !gone.contains(&id.as_str())).filter_map(|id| Some((id.clone(), list.find(id.parse().ok()?)?.key.clone())));
    let event = transfer::Event::Found { account, folder, undo, asked, found: found.collect(), read };
    s.apply(Event::Transfer { event });
    s.take_jobs()
}

fn back_lot(s: &Session) -> Option<TransferLot> {
    s.store.as_ref().unwrap().transfer_lots("a2").unwrap().0.pop()
}

#[test]
fn a_move_is_offered_to_undo_and_goes_back_by_the_same_way() {
    let mut s = sent("undo-move", &["Plans", "Budget"], "mail.move");
    assert!(s.notices.last().is_some_and(|n| n.undo), "{:?}", s.notices);
    s.run("edit.undo", &json!({})).unwrap();
    let jobs = answer(&mut s, &[], true);
    let l = back_lot(&s).expect("a carnet of its own, from the target");
    assert_eq!((l.source.as_str(), l.to_account.as_str(), l.to_folder.as_str(), l.copy, l.entries.len()), ("a2", "a1", "INBOX", false, 2));
    assert_eq!(steps(&jobs), [format!("read {}", l.lot)], "nothing is deleted before it's back");
    assert!(s.undo.is_empty(), "the way back isn't undone in turn");
    done(s);
}

#[test]
fn a_copy_undone_goes_to_the_targets_trash() {
    let mut s = sent("undo-copy", &["Plans", "Budget"], "mail.copy");
    s.run("edit.undo", &json!({})).unwrap();
    let jobs = answer(&mut s, &[], true);
    let moved = jobs
        .iter()
        .find_map(|j| if let Job::Apply { account, op: Op::Move { keys, to } } = j { Some((account.clone(), keys.len(), to.clone())) } else { None });
    assert_eq!(moved, Some(("a2".into(), 2, "Trash".into())));
    assert!(back_lot(&s).is_none() && s.undo.is_empty());
    assert_eq!(s.list.len(), 2, "the originals never left");
    done(s);
}

/// One moved elsewhere since, one whose subject is another now: neither is touched, and it's said.
#[test]
fn what_changed_since_is_left_and_said() {
    for command in ["mail.move", "mail.copy"] {
        let mut s = sent(&format!("undo-changed-{command}"), &["Plans", "Budget", "Rushes"], command);
        let store = s.store.clone().unwrap();
        let mut there = store.load_folder("a2", "Work").unwrap();
        let another = there.messages.iter_mut().find(|m| m.key.uid == 2).unwrap();
        another.subject = "Budget, second version".into();
        store.save_folder("a2", "Work", &there).unwrap();
        s.apply(Event::FolderChanged { account: "a2".into(), folder: "Work".into() });
        s.run("edit.undo", &json!({})).unwrap();
        let jobs = answer(&mut s, &["1"], true);
        let went: Vec<u32> = match back_lot(&s) {
            Some(l) => l.entries.iter().map(|e| e.key.uid).collect(),
            None => jobs
                .iter()
                .filter_map(|j| if let Job::Apply { op: Op::Move { keys, .. }, .. } = j { Some(keys.iter().map(|k| k.uid)) } else { None })
                .flatten()
                .collect(),
        };
        assert_eq!(went, [3], "{command}");
        assert!(s.notices.iter().any(|n| n.error && n.text.contains('2') && n.text.ends_with(TRANSFER_UNDO_CHANGED)), "{command}: {:?}", s.notices);
        done(s);
    }
}

/// Its account can't be asked, and the list here doesn't say: nothing is supposed, Undo stays.
#[test]
fn offline_what_isnt_known_waits_for_another_undo() {
    let mut s = sent("undo-offline", &["Plans", "Budget"], "mail.move");
    s.run("edit.undo", &json!({})).unwrap();
    answer(&mut s, &["1"], false);
    assert_eq!(back_lot(&s).map(|l| l.entries.len()), Some(1), "the one known goes back");
    assert!(matches!(s.undo.last(), Some(Undo::Transfer { .. })), "{:?}", s.undo);
    s.run("edit.undo", &json!({})).unwrap();
    answer(&mut s, &[], true);
    assert_eq!(s.store.as_ref().unwrap().transfer_lots("a2").unwrap().0.iter().map(|l| l.entries.len()).sum::<usize>(), 2);
    assert!(s.undo.is_empty());
    done(s);
}

/// Undone on its way: what isn't handed over stays, the one handed over is seen to its end and
/// its copy taken back, its original never deleted.
#[test]
fn undone_while_it_goes_stops_the_rest_and_takes_back_what_went() {
    let mut s = three_accounts("undo-going", &["Plans", "Budget", "Rushes"]);
    let trash = trash();
    s.accounts.iter_mut().filter(|a| a.config.id == "a2").for_each(|a| a.folders.push(trash.clone()));
    let jobs = send_all(&mut s, "mail.move");
    net(&mut s, &jobs[0], 3, None, None);
    let jobs = s.take_jobs();
    let store = s.store.clone().unwrap();
    store.update_transfer_lot("a1", 1, |l| l.entries[0].state = TransferState::Sending { before: Vec::new(), uid_next: Some(1), tries: 1 }).unwrap();
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(steps(&s.take_jobs()), ["settle 1 2"]);
    assert_eq!(s.list.len(), 2, "two are back at once");
    file_all(&mut s, &jobs[0]);
    let after = s.take_jobs();
    assert_eq!(steps(&after), ["settle 1 1"], "its original isn't deleted: {after:?}");
    assert_eq!(s.list.len(), 3, "all three where they were");
    // Its copy looked for, and put in the target's Trash.
    let jobs = answer_to(&mut s, after, &[], true);
    assert!(
        jobs.iter().any(|j| matches!(j, Job::Apply { account, op: Op::Move { keys, to } } if account == "a2" && to == "Trash" && keys.len() == 1)),
        "{jobs:?}"
    );
    assert!(said(&s).iter().any(|t| t.starts_with('3') && t.ends_with(TRANSFER_CANCELLED)), "{:?}", said(&s));
    assert!(back_lot(&s).is_none() && s.undo.is_empty());
    done(s);
}

/// Twenty filed, the next handed over: undone, then that one filed before the first answer comes.
/// That answer says nothing of its copy, asked about after: it isn't taken for gone.
#[test]
fn an_answer_says_nothing_of_a_copy_it_wasnt_asked_about() {
    let mut s = fill("undo-two-answers", 21);
    let trash = trash();
    s.accounts.iter_mut().filter(|a| a.config.id == "a2").for_each(|a| a.folders.push(trash.clone()));
    let jobs = send_all(&mut s, "mail.move");
    net(&mut s, &jobs[0], 20, None, None);
    let jobs = s.take_jobs();
    let file = |jobs: &[Job]| jobs.iter().find(|j| matches!(j, Job::Transfer { job: transfer::Job::File { .. } })).cloned();
    let read = jobs.iter().find(|j| matches!(j, Job::Transfer { job: transfer::Job::Read { .. } })).cloned();
    file_all(&mut s, &file(&jobs).unwrap());
    s.take_jobs();
    net(&mut s, &read.unwrap(), 20, None, None);
    let last = file(&s.take_jobs()).unwrap();
    let sending = |l: &mut TransferLot| {
        let e = l.entries.iter_mut().find(|e| matches!(e.state, TransferState::Staged)).unwrap();
        e.state = TransferState::Sending { before: Vec::new(), uid_next: Some(21), tries: 1 };
    };
    s.store.as_ref().unwrap().update_transfer_lot("a1", 1, sending).unwrap();
    s.run("edit.undo", &json!({})).unwrap();
    let first = s.take_jobs();
    file_all(&mut s, &last);
    let second = s.take_jobs();
    let find = |jobs: &[Job]| jobs.iter().filter(|j| matches!(j, Job::Transfer { job: transfer::Job::Find { .. } })).cloned().collect::<Vec<_>>();
    assert_eq!((find(&first).len(), find(&second).len()), (1, 1), "each asked about once");
    answer_to(&mut s, first, &[], true);
    assert!(!s.notices.iter().any(|n| n.text.ends_with(TRANSFER_UNDO_CHANGED)), "{:?}", s.notices);
    let jobs = answer_to(&mut s, second, &[], true);
    assert!(
        jobs.iter().any(|j| matches!(j, Job::Apply { account, op: Op::Move { keys, to } } if account == "a2" && to == "Trash" && keys.len() == 1)),
        "its copy goes to Deleted Items: {jobs:?}"
    );
    assert_eq!(back_lot(&s).map(|l| l.entries.len()), Some(20));
    done(s);
}

/// Some gone and their originals deleted, the rest not yet: the former come back, the latter stay.
#[test]
fn undone_halfway_brings_back_those_that_left() {
    let mut s = fill("undo-halfway", 21);
    let trash = trash();
    s.accounts.iter_mut().filter(|a| a.config.id == "a2").for_each(|a| a.folders.push(trash.clone()));
    let jobs = send_all(&mut s, "mail.move");
    net(&mut s, &jobs[0], 20, None, None);
    let jobs = s.take_jobs();
    let file = jobs.iter().find(|j| matches!(j, Job::Transfer { job: transfer::Job::File { .. } })).unwrap();
    file_all(&mut s, file);
    assert!(steps(&s.take_jobs()).contains(&"expunge 20".to_string()));
    s.run("edit.undo", &json!({})).unwrap();
    answer(&mut s, &[], true);
    assert_eq!(back_lot(&s).map(|l| (l.to_account, l.entries.len())), Some(("a1".into(), 20)));
    assert!(s.list.iter().any(|m| m.key.account == "a1"), "the one that hadn't gone is back in the list");
    done(s);
}

/// A selection of several accounts is one gesture: one Undo.
#[test]
fn a_mixed_selection_is_undone_at_once() {
    let mut s = three_accounts("undo-mixed", &["Plans"]);
    for a in &mut s.accounts {
        a.folders.iter_mut().filter(|f| f.path == "INBOX").for_each(|f| f.role = FolderRole::Inbox);
    }
    s.run("folder.unified", &json!({"role": "inbox"})).unwrap();
    s.take_jobs();
    send_all(&mut s, "mail.move");
    assert_eq!(s.undo.len(), 1, "{:?}", s.undo);
    done(s);
}

/// Quatrelle opened again: nothing to undo, as for every other change.
#[test]
fn nothing_to_undo_after_a_restart() {
    let mut s = three_accounts("undo-restart", &["Plans"]);
    send_all(&mut s, "mail.move");
    assert!(!s.undo.is_empty());
    let store = s.store.clone().unwrap();
    drop(s);
    let mut s = open(store);
    s.follow_transfers();
    assert!(s.undo.is_empty());
    assert!(matches!(s.run("edit.undo", &json!({})), Err(CmdError::Disabled(_))));
    done(s);
}

/// The account or its folder gone since: nothing goes anywhere, and it's said.
#[test]
fn a_target_on_another_server_is_left_alone() {
    let mut s = sent("undo-server", &["Plans"], "mail.move");
    s.accounts.iter_mut().filter(|a| a.config.id == "a2").for_each(|a| a.config.imap.host = "imap.other.example".into());
    assert!(s.run("edit.undo", &json!({})).is_err());
    assert!(steps(&s.take_jobs()).is_empty() && back_lot(&s).is_none());
    done(s);
}

/// Copied in its own account: the copy goes to Deleted Items, a message of the same Message-ID
/// that was there before stays; undone again while nothing has come yet, Undo waits.
#[test]
fn a_copy_in_one_account_is_undone_too() {
    let mut s = three_accounts("undo-own-copy", &["Plans"]);
    let store = s.store.clone().unwrap();
    let mail = store.load_folder("a1", "INBOX").unwrap().messages.remove(0);
    let numbered = |uid| Summary { key: MessageKey { folder: "Work".into(), uid, ..mail.key.clone() }, ..mail.clone() };
    keep(&store, "a1", "Work", &[]);
    let mut work = store.load_folder("a1", "Work").unwrap();
    work.messages = vec![numbered(1)];
    store.save_folder("a1", "Work", &work).unwrap();
    let mut folders = store.load_folders("a1").unwrap();
    folders.push(trash());
    s.apply(Event::Folders { account: "a1".into(), folders });
    s.take_jobs();
    s.run("list.selectAll", &json!({})).unwrap();
    s.run("mail.copy", &json!({"folder": "Work"})).unwrap();
    s.take_jobs();
    assert!(matches!(s.run("edit.undo", &json!({})), Err(CmdError::Failed(_))), "not there yet");
    assert_eq!(s.undo.len(), 1);
    work.messages.push(numbered(2));
    store.save_folder("a1", "Work", &work).unwrap();
    s.apply(Event::FolderChanged { account: "a1".into(), folder: "Work".into() });
    s.run("edit.undo", &json!({})).unwrap();
    let jobs = s.take_jobs();
    let moved = jobs.iter().find_map(|j| {
        if let Job::Apply { op: Op::Move { keys, to }, .. } = j { Some((keys.iter().map(|k| k.uid).collect::<Vec<_>>(), to.clone())) } else { None }
    });
    assert_eq!(moved, Some((vec![2], "Trash".into())));
    assert!(s.undo.is_empty());
    done(s);
}

/// A copy with no Deleted Items to go to: its account can't say whether the original is still
/// there, so it stays, and Undo is offered again; then only those whose original is there go.
#[test]
fn a_copy_is_deleted_for_good_only_once_its_original_is_seen() {
    let mut s = three_accounts("undo-for-good", &["Plans", "Budget"]);
    s.accounts.iter_mut().filter(|a| a.config.id == "a2").for_each(|a| a.config.imap.host.clear());
    let jobs = send_all(&mut s, "mail.copy");
    net(&mut s, &jobs[0], 20, None, None);
    let jobs = s.take_jobs();
    file_all(&mut s, &jobs[0]);
    s.take_jobs();
    let copies = |s: &Session| s.store.as_ref().unwrap().load_folder("a2", "Work").unwrap().messages.len();
    for (read, left, again) in [(false, 2, true), (true, 1, false)] {
        s.run("edit.undo", &json!({})).unwrap();
        let jobs = answer(&mut s, &[], true);
        let [Job::Transfer { job: transfer::Job::Check { account, folder, undo, keys } }] = jobs.as_slice() else { panic!("{jobs:?}") };
        assert_eq!((account.as_str(), folder.as_str(), keys.len(), copies(&s)), ("a1", "INBOX", 2, 2), "asked before anything goes");
        let there = if read { keys[..1].to_vec() } else { Vec::new() };
        let event = transfer::Event::Checked { account: "a1".into(), folder: "INBOX".into(), undo: *undo, asked: keys.clone(), there, read };
        s.apply(Event::Transfer { event });
        assert_eq!((copies(&s), !s.undo.is_empty()), (left, again), "read: {read}");
    }
    assert!(s.notices.iter().any(|n| n.error && n.text.starts_with('1') && n.text.ends_with(TRANSFER_UNDO_LAST)), "{:?}", s.notices);
    done(s);
}

/// Its account is connected and its folder still can't be read: offered again once, then after the
/// changes made before it, which Undo reaches.
#[test]
fn what_cant_be_asked_doesnt_bar_the_way_to_earlier_changes() {
    let mut s = sent("undo-unread", &["Plans", "Budget"], "mail.move");
    s.undo.insert(0, Undo::Ops { account: "a1".into(), ops: Vec::new() });
    s.apply(Event::Status { account: "a2".into(), status: quatrelle_model::SyncStatus::Online { at: NOW } });
    for left in [2, 2] {
        assert!(matches!(s.undo.last(), Some(Undo::Transfer { .. })), "{:?}", s.undo);
        s.run("edit.undo", &json!({})).unwrap();
        answer(&mut s, &["1", "2"], false);
        assert_eq!(s.undo.len(), left, "nothing forgotten: {:?}", s.undo);
    }
    assert!(matches!(s.undo.last(), Some(Undo::Ops { .. })), "{:?}", s.undo);
    s.run("edit.undo", &json!({})).unwrap();
    s.run("edit.undo", &json!({})).unwrap();
    answer(&mut s, &[], true);
    assert_eq!(back_lot(&s).map(|l| l.entries.len()), Some(2), "still taken back once it can be");
    done(s);
}

/// What an agent's Undo would do is said: messages moved come back where they were, copies go to
/// the Deleted Items of their account; the same change is told from another.
#[test]
fn what_an_undo_takes_back_is_said() {
    use crate::agents::UndoSaid;
    let place = |account: &str, folder: &str| (account.to_string(), folder.to_string());
    let s = sent("undo-said-move", &["Plans", "Budget"], "mail.move");
    let undo = s.agent_undo().unwrap();
    assert_eq!(undo.does, [UndoSaid::Back { n: 2, from: place("a2", "Work"), to: place("a1", "INBOX") }]);
    assert_eq!(s.agent_undo().unwrap().stamp, undo.stamp, "the same change");
    let mut s = sent("undo-said-copy", &["Plans", "Budget"], "mail.copy");
    let undo = s.agent_undo().unwrap();
    assert_eq!(undo.does, [UndoSaid::Trash { n: 2, account: "a2".into() }]);
    s.run("list.selectAll", &json!({})).unwrap();
    s.run("mail.copy", &json!({"account": "a2", "folder": "Work"})).unwrap();
    assert_ne!(s.agent_undo().unwrap().stamp, undo.stamp, "another change");
}
