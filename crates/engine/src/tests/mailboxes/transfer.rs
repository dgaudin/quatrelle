// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: mail copied to a folder, and mail moved or copied to another account.

use quatrelle_model::AccountConfig;
use quatrelle_model::job::transfer::{
    self, Halt, StepOf, TRANSFER_ARCHIVE_TARGET, TRANSFER_OUTBOX, TRANSFER_QUOTA, TRANSFER_TARGET_CHANGED, TRANSFER_TOO_BIG, TRANSFER_TOO_MANY,
    TransferLot, TransferState,
};

use super::archive::{imap, keep};
use super::*;
use crate::WorkKind;
use crate::session::OUTBOX;

mod by_rule;
mod followed;
mod limits;
mod resume;
mod unanswered;
mod undo;

/// On this computer (a local account), a copy is made at once: the messages stay, and are in the
/// other folder too under new numbers with their sources and marks; into their own folder, they
/// are there twice.
#[test]
fn copy_op_on_local() {
    let mut s = sample_session("copy-local");
    let store = s.store.clone().unwrap();
    let inbox = store.load_folder("sample", "INBOX").unwrap().messages;
    let before = store.load_folder("sample", "Projects").unwrap().messages;
    let two: Vec<MessageKey> = inbox.iter().take(2).map(|m| m.key.clone()).collect();
    s.apply_op("sample", Op::Copy { keys: two.clone(), to: "Projects".into(), ahead: None });
    let after = store.load_folder("sample", "Projects").unwrap().messages;
    assert_eq!(after.len(), before.len() + 2);
    assert_eq!(store.load_folder("sample", "INBOX").unwrap().messages.len(), inbox.len(), "the originals stay");
    for m in inbox.iter().take(2) {
        let copy = after.iter().find(|c| c.message_id == m.message_id && !before.iter().any(|b| b.key == c.key)).unwrap();
        assert_eq!((&copy.subject, copy.size, copy.flags.seen), (&m.subject, m.size, m.flags.seen));
        assert_eq!(store.load_body(&copy.key).unwrap(), store.load_body(&m.key).unwrap(), "its source too");
    }
    s.apply_op("sample", Op::Copy { keys: two, to: "INBOX".into(), ahead: None });
    assert_eq!(store.load_folder("sample", "INBOX").unwrap().messages.len(), inbox.len() + 2);
    done(s);
}

/// Mail between accounts: `a1` and `a2` on IMAP servers, `a3` on this computer.
fn three_accounts(name: &str, subjects: &[&str]) -> Session {
    let store = temp(name);
    let here = AccountConfig { id: "a3".into(), name: "Old mail".into(), email: "Old mail".into(), ..Default::default() };
    store.save_accounts(&[imap("a1", "Studio", "me@studio.example"), imap("a2", "Home", "me@home.example"), here]).unwrap();
    keep(&store, "a1", "INBOX", subjects);
    keep(&store, "a2", "INBOX", &["Recipes"]);
    keep(&store, "a2", "Work", &[]);
    keep(&store, "a3", "INBOX", &["Letters"]);
    open(store)
}

fn open(store: Store) -> Session {
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    s.take_jobs();
    s.run("folder.open", &json!({"account": "a1", "folder": "INBOX"})).unwrap();
    s.take_jobs();
    s
}

/// The whole Inbox of `a1` sent to the folder Work of `a2`.
fn send_all(s: &mut Session, command: &str) -> Vec<Job> {
    s.run("list.selectAll", &json!({})).unwrap();
    s.run(command, &json!({"account": "a2", "folder": "Work"})).unwrap();
    // The message shown may be asked for, or marked as read, too: the steps come first here.
    let mut jobs: Vec<Job> = s.take_jobs().into_iter().filter(|j| !matches!(j, Job::FetchBody { .. } | Job::FetchTextFirst { .. })).collect();
    jobs.sort_by_key(|j| !matches!(j, Job::Transfer { .. }));
    assert!(matches!(jobs.first(), Some(Job::Transfer { .. })), "{jobs:?}");
    jobs
}

fn lot(s: &Session, n: u64) -> Option<TransferLot> {
    s.store.as_ref().unwrap().transfer_lot("a1", n).unwrap()
}

/// The transfer steps among these jobs, as `read 1`, `file 1`, `settle 1 3` (messages), and the
/// deletions, as `expunge 3`.
fn steps(jobs: &[Job]) -> Vec<String> {
    let one = |j: &Job| match j {
        Job::Transfer { job: transfer::Job::Read { lot, .. } } => Some(format!("read {lot}")),
        Job::Transfer { job: transfer::Job::File { lot, .. } } => Some(format!("file {lot}")),
        Job::Transfer { job: transfer::Job::Settle { lot, keys, .. } } => Some(format!("settle {lot} {}", keys.len())),
        Job::Apply { op: Op::Expunge { keys, .. }, .. } => Some(format!("expunge {}", keys.len())),
        _ => None,
    };
    jobs.iter().filter_map(one).collect()
}

/// The network layer's side of a step, on the carnet and in what it says: `take` messages set
/// aside or filed, and `keep` more kept with that reason.
fn net(s: &mut Session, job: &Job, take: usize, keep: Option<(usize, &str)>, halt: Option<Halt>) {
    let Job::Transfer { job } = job else { return };
    let store = s.store.clone().unwrap();
    let event = match job.clone() {
        transfer::Job::Settle { account, lot, keys } => {
            let left = store.update_transfer_lot(&account, lot, |l| {
                l.entries.retain(|e| !keys.contains(&e.key));
                l.entries.len()
            });
            transfer::Event::Settled { account, lot, done: left.unwrap() == Some(0) }
        }
        transfer::Job::Read { account, lot } => {
            let (staged, kept) = advance(&store, &account, lot, take, keep, StepOf::Waiting);
            transfer::Event::Staged { account, lot, staged, kept, more: false, halt }
        }
        transfer::Job::File { account, from, lot, .. } => {
            let (filed, kept) = advance(&store, &from, lot, take, keep, StepOf::Staged);
            // A web API's ids aren't numbers: the network layer says which it gives.
            let api = s.account(&account).is_some_and(|a| a.config.is_api());
            let (id, numbers) = if api { ("AAMk7", vec![("AAMk7".to_string(), 7)]) } else { ("7", Vec::new()) };
            let filed = filed.into_iter().map(|k| (k, id.to_string())).collect();
            transfer::Event::Filed { account, from, lot, filed, numbers, kept, more: false, halt }
        }
        transfer::Job::Find { .. } | transfer::Job::Check { .. } => return,
    };
    s.apply(Event::Transfer { event });
}

type Went = (Vec<MessageKey>, Vec<(MessageKey, String)>);

fn advance(store: &Store, from: &str, lot: u64, take: usize, keep: Option<(usize, &str)>, of: StepOf) -> Went {
    store
        .update_transfer_lot(from, lot, |l| {
            let (mut went, mut kept) = (Vec::new(), Vec::new());
            for i in l.step(of) {
                let e = &mut l.entries[i];
                if went.len() < take {
                    e.state = if of == StepOf::Waiting { TransferState::Staged } else { TransferState::Filed { id: "7".into() } };
                    (e.sha256, e.size) = (Some("a".repeat(64)), Some(100));
                    went.push(e.key.clone());
                } else if let Some((n, why)) = keep.filter(|(n, _)| kept.len() < *n) {
                    let _ = n;
                    e.keep(why);
                    kept.push((e.key.clone(), why.to_string()));
                }
            }
            (went, kept)
        })
        .unwrap()
        .unwrap()
}

/// Play the network layer until nothing is left to do; the most `File`s a target had at once.
fn play(s: &mut Session, mut jobs: Vec<Job>) -> usize {
    let mut most = 0;
    while !jobs.is_empty() {
        most = most.max(jobs.iter().filter(|j| matches!(j, Job::Transfer { job: transfer::Job::File { .. } })).count());
        let job = jobs.remove(0);
        net(s, &job, 20, None, None);
        jobs.extend(s.take_jobs());
    }
    most
}

fn said(s: &Session) -> Vec<&str> {
    s.notices.iter().map(|n| n.text.as_str()).collect()
}

/// Mail in a folder of `a1`, by the thousand.
fn fill(name: &str, n: usize) -> Session {
    let subjects: Vec<String> = (0..n).map(|i| format!("m{i}")).collect();
    three_accounts(name, &subjects.iter().map(String::as_str).collect::<Vec<_>>())
}

#[test]
fn a_move_hides_the_originals_and_queues_one_read_per_lot() {
    let mut s = fill("transfer-lots", 1_200);
    let jobs = send_all(&mut s, "mail.move");
    assert_eq!(steps(&jobs), ["read 1", "read 2", "read 3"]);
    assert!(s.list.is_empty(), "out of the list at once");
    let sizes: Vec<usize> = (1..=3).map(|n| lot(&s, n).unwrap().entries.len()).collect();
    assert_eq!(sizes, [500, 500, 200], "written before anything is asked");
    done(s);
}

/// Two filed of three: those two are deleted, and leave the carnet after that; the third is back.
#[test]
fn filed_messages_alone_are_expunged() {
    let mut s = three_accounts("transfer-filed", &["Plans", "Budget", "Rushes"]);
    let jobs = send_all(&mut s, "mail.move");
    net(&mut s, &jobs[0], 3, None, None);
    let jobs = s.take_jobs();
    assert_eq!(steps(&jobs), ["file 1"]);
    net(&mut s, &jobs[0], 2, Some((1, "no such thing")), None);
    let jobs = s.take_jobs();
    assert_eq!(steps(&jobs), ["expunge 2", "settle 1 3"]);
    assert_eq!(s.list.len(), 1, "the one kept is back in the list");
    assert_eq!(said(&s), ["2 messages moved to Home › Work", "1 messages stay where they were: no such thing"]);
    done(s);
}

#[test]
fn a_kept_message_comes_back_to_the_list() {
    let mut s = three_accounts("transfer-kept", &["Plans"]);
    let jobs = send_all(&mut s, "mail.move");
    assert!(s.list.is_empty());
    net(&mut s, &jobs[0], 0, Some((1, TRANSFER_TOO_BIG)), None);
    assert_eq!(s.list.len(), 1);
    assert_eq!(steps(&s.take_jobs()), ["settle 1 1"]);
    assert!(s.notices.iter().any(|n| n.error && n.text.ends_with(TRANSFER_TOO_BIG)), "{:?}", s.notices);
    done(s);
}

#[test]
fn a_copy_never_expunges() {
    let mut s = three_accounts("transfer-copy", &["Plans", "Budget"]);
    let jobs = send_all(&mut s, "mail.copy");
    assert_eq!(s.list.len(), 2, "they stay in the list");
    net(&mut s, &jobs[0], 2, None, None);
    let jobs = s.take_jobs();
    net(&mut s, &jobs[0], 2, None, None);
    assert_eq!(steps(&s.take_jobs()), ["settle 1 2"]);
    assert_eq!(said(&s), ["2 messages copied to Home › Work"]);
    assert_eq!(s.list.len(), 2);
    done(s);
}

/// Cancel all: what isn't handed over stays; the message on its way is seen to its end.
#[test]
fn cancel_all_keeps_what_is_waiting_and_lets_sending_finish() {
    let mut s = three_accounts("transfer-cancel", &["Plans", "Budget", "Rushes"]);
    let jobs = send_all(&mut s, "mail.move");
    net(&mut s, &jobs[0], 3, None, None);
    let jobs = s.take_jobs();
    let store = s.store.clone().unwrap();
    store.update_transfer_lot("a1", 1, |l| l.entries[0].state = TransferState::Sending { before: Vec::new(), uid_next: Some(1), tries: 1 }).unwrap();
    s.run("work.cancelAll", &json!({})).unwrap();
    assert_eq!(steps(&s.take_jobs()), ["settle 1 2"]);
    assert_eq!(s.list.len(), 2, "two are back, the one on its way isn't");
    // Its step ends: it was filed.
    let key = lot(&s, 1).unwrap().entries[0].key.clone();
    store.update_transfer_lot("a1", 1, |l| l.entries[0].state = TransferState::Filed { id: "7".into() }).unwrap();
    assert_eq!(steps(&jobs), ["file 1"]);
    let filed = transfer::Event::Filed {
        account: "a2".into(),
        from: "a1".into(),
        lot: 1,
        filed: vec![(key, "7".into())],
        numbers: Vec::new(),
        kept: Vec::new(),
        more: false,
        halt: None,
    };
    s.apply(Event::Transfer { event: filed });
    assert_eq!(steps(&s.take_jobs()), ["expunge 1", "settle 1 1"]);
    assert_eq!(said(&s), ["1 messages moved to Home › Work", "2 messages stay where they were: cancelled"]);
    assert!(s.work_lines().iter().all(|l| l.kind.code() != "transfer"));
    done(s);
}

#[test]
fn the_outbox_and_the_online_archive_are_refused() {
    let mut s = three_accounts("transfer-refused", &["Plans"]);
    s.run("list.selectAll", &json!({})).unwrap();
    let a2 = s.accounts.iter_mut().find(|a| a.config.id == "a2").unwrap();
    a2.folders.iter_mut().find(|f| f.path == "Work").unwrap().archive = true;
    for command in ["mail.move", "mail.copy"] {
        let r = s.run(command, &json!({"account": "a2", "folder": "Work"}));
        assert!(matches!(&r, Err(CmdError::Disabled(m)) if m == TRANSFER_ARCHIVE_TARGET), "{r:?}");
    }
    // A message waiting to be sent, whatever way it was picked.
    let waiting = MessageKey { account: "a1".into(), folder: OUTBOX.into(), validity: 1, uid: 1 };
    s.list.push(std::sync::Arc::new(Summary { key: waiting.clone(), ..Default::default() }));
    s.selection = vec![waiting];
    for command in ["mail.move", "mail.copy"] {
        let r = s.run(command, &json!({"account": "a2", "folder": "INBOX"}));
        assert!(matches!(&r, Err(CmdError::Disabled(m)) if m == TRANSFER_OUTBOX), "{command}: {r:?}");
    }
    assert!(steps(&s.take_jobs()).is_empty() && lot(&s, 1).is_none());
    done(s);
}

/// All Inboxes, everything into `a2`: its own by its server, the others each from its account.
#[test]
fn a_mixed_selection_goes_to_one_folder() {
    let mut s = three_accounts("transfer-mixed", &["Plans"]);
    for a in &mut s.accounts {
        a.folders.iter_mut().filter(|f| f.path == "INBOX").for_each(|f| f.role = FolderRole::Inbox);
    }
    s.run("folder.unified", &json!({"role": "inbox"})).unwrap();
    s.take_jobs();
    assert_eq!(s.list.len(), 3);
    let jobs = send_all(&mut s, "mail.move");
    let own: Vec<&str> =
        jobs.iter().filter_map(|j| if let Job::Apply { account, op: Op::Move { .. } } = j { Some(account.as_str()) } else { None }).collect();
    assert_eq!(own, ["a2"]);
    assert_eq!(steps(&jobs), ["read 1", "read 2"]);
    assert!(s.list.is_empty());
    assert_eq!(s.store.as_ref().unwrap().transfer_lots("a3").unwrap().0.len(), 1);
    done(s);
}

#[test]
fn copy_in_one_account_is_an_op_copy() {
    let mut s = three_accounts("transfer-own-copy", &["Plans"]);
    keep(s.store.as_ref().unwrap(), "a1", "Work", &[]);
    let folders = s.store.as_ref().unwrap().load_folders("a1").unwrap();
    s.apply(Event::Folders { account: "a1".into(), folders });
    s.take_jobs();
    s.run("list.selectAll", &json!({})).unwrap();
    assert!(s.run("mail.copy", &json!({"folder": "Nowhere"})).is_err());
    s.run("mail.copy", &json!({"folder": "Work"})).unwrap();
    let jobs = s.take_jobs();
    assert!(
        jobs.iter().any(
            |j| matches!(j, Job::Apply { account, op: Op::Copy { keys, to, ahead: None } } if account == "a1" && keys.len() == 1 && to == "Work")
        ),
        "{jobs:?}"
    );
    assert!(steps(&jobs).is_empty());
    assert_eq!(s.list.len(), 1);
    done(s);
}

#[test]
fn the_work_line_counts_a_transfer() {
    let mut s = three_accounts("transfer-line", &["Plans", "Budget", "Rushes"]);
    let jobs = send_all(&mut s, "mail.move");
    net(&mut s, &jobs[0], 3, None, None);
    let line = |s: &Session| {
        let lines = s.work_lines();
        lines.into_iter().find(|l| l.kind == WorkKind::Transfer { copy: false }).map(|l| (l.account.unwrap_or_default(), l.what, l.done, l.total))
    };
    assert_eq!(line(&s), Some(("a2".into(), "Work".into(), Some(0), Some(3))));
    let jobs = s.take_jobs();
    net(&mut s, &jobs[0], 2, None, None);
    assert_eq!(line(&s), Some(("a2".into(), "Work".into(), Some(2), Some(3))));
    let jobs = s.take_jobs();
    play(&mut s, jobs);
    assert_eq!(line(&s), None);
    assert_eq!(said(&s), ["3 messages moved to Home › Work"]);
    done(s);
}

/// Ctrl+Z after a transfer takes back the transfer, not what was done before it, which waits
/// under it.
#[test]
fn a_transfer_is_undone_before_what_came_before_it() {
    let mut s = three_accounts("transfer-undo", &["Plans", "Budget"]);
    s.run("list.select", &key_of(&s, "Plans")).unwrap();
    s.run("mail.flag", &json!({})).unwrap();
    let before = s.undo.clone();
    send_all(&mut s, "mail.copy");
    assert!(matches!(s.undo.last(), Some(crate::session::Undo::Transfer { .. })), "{:?}", s.undo);
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(s.undo, before);
    done(s);
}

/// The mailbox full after two of three lots' first messages: every lot into it stops, said once.
#[test]
fn a_full_target_says_so_once() {
    let mut s = fill("transfer-full", 1_200);
    let mut jobs = send_all(&mut s, "mail.move");
    for j in jobs.drain(..) {
        net(&mut s, &j, 20, None, None);
    }
    let file = s.take_jobs().into_iter().find(|j| matches!(j, Job::Transfer { job: transfer::Job::File { .. } })).unwrap();
    net(&mut s, &file, 2, Some((18, TRANSFER_QUOTA)), Some(Halt::Refuse { why: TRANSFER_QUOTA.into() }));
    // The reads asked for meanwhile answer that nothing is left.
    let jobs = s.take_jobs();
    assert!(!steps(&jobs).iter().any(|j| j.starts_with("file")), "no other message is handed over");
    let reads: Vec<u64> = (1..=3).collect();
    for lot in reads {
        s.apply(Event::Transfer {
            event: transfer::Event::Staged { account: "a1".into(), lot, staged: Vec::new(), kept: Vec::new(), more: false, halt: None },
        });
    }
    assert_eq!(said(&s), ["2 messages moved to Home › Work", "1198 messages stay where they were: the target mailbox is full"]);
    assert_eq!(s.list.len(), 1_198);
    done(s);
}

/// The connection lost: nothing is asked until the account is back.
#[test]
fn a_step_that_waits_goes_on_once_connected() {
    let mut s = three_accounts("transfer-waits", &["Plans"]);
    let jobs = send_all(&mut s, "mail.move");
    net(&mut s, &jobs[0], 0, None, Some(Halt::Wait { why: "offline".into() }));
    assert!(s.take_jobs().is_empty());
    let online = |a: &str| Event::Status { account: a.into(), status: SyncStatus::Online { at: 0 } };
    s.apply(online("a2"));
    assert!(steps(&s.take_jobs()).is_empty(), "not the target's to wait for");
    s.apply(online("a1"));
    let jobs = s.take_jobs();
    assert_eq!(steps(&jobs), ["read 1"]);
    // Asked, and the connection stopped before the answer.
    s.apply(Event::Status { account: "a1".into(), status: SyncStatus::Offline });
    s.apply(online("a1"));
    assert_eq!(steps(&s.take_jobs()), ["read 1"]);
    done(s);
}

/// The target account taken off meanwhile: everything stays.
#[test]
fn a_removed_target_gives_the_messages_back() {
    let mut s = three_accounts("transfer-removed", &["Plans"]);
    let jobs = send_all(&mut s, "mail.move");
    net(&mut s, &jobs[0], 1, None, None);
    s.run("account.remove", &json!({"account": "a2"})).unwrap();
    assert_eq!(s.list.len(), 1);
    assert!(said(&s).iter().any(|t| t.ends_with(TRANSFER_TARGET_CHANGED)), "{:?}", s.notices);
    done(s);
}

#[test]
fn fifty_thousand_and_one_are_refused_before_anything() {
    let mut s = fill("transfer-too-many", 50_001);
    s.run("list.selectAll", &json!({})).unwrap();
    let r = s.run("mail.move", &json!({"account": "a2", "folder": "Work"}));
    assert!(matches!(&r, Err(CmdError::Disabled(m)) if m == TRANSFER_TOO_MANY), "{r:?}");
    assert!(steps(&s.take_jobs()).is_empty() && lot(&s, 1).is_none());
    assert_eq!(s.list.len(), 50_001);
    done(s);
}

/// A gesture as large as can be: a hundred carnets, and never two steps filed at once in the
/// target, to the last one of the first lots (the others the same).
#[test]
fn fifty_thousand_make_a_hundred_lots_and_one_deposit_at_a_time() {
    let mut s = fill("transfer-most", 50_000);
    let mut jobs = send_all(&mut s, "mail.move");
    assert_eq!(steps(&jobs).len(), 100);
    assert!(lot(&s, 100).is_some() && lot(&s, 101).is_none());
    let mut filing = 0;
    // The hundred reads, then deposits as soon as there is one.
    let mut deposits = 0;
    for round in 0..140 {
        if jobs.is_empty() {
            break;
        }
        let file = jobs.iter().position(|j| matches!(j, Job::Transfer { job: transfer::Job::File { .. } }));
        let job = jobs.remove(file.filter(|_| round >= 100).unwrap_or(0));
        let deposit = usize::from(steps(std::slice::from_ref(&job)).iter().any(|j| j.starts_with("file")));
        (filing, deposits) = (filing - deposit, deposits + deposit);
        net(&mut s, &job, 20, None, None);
        let more = s.take_jobs();
        filing += steps(&more).iter().filter(|j| j.starts_with("file")).count();
        assert!(filing <= 1, "one at a time");
        jobs.extend(more);
    }
    assert!(deposits > 5, "{deposits}");
    done(s);
}

/// As many as can be, named one by one (a drag names what was grabbed): looked for in the list by
/// their places, not one after the other for each, which held the window for seconds (13 of them in
/// a debug build). Timed against the same mail selected, which writes the same hundred carnets: a
/// slow disk or a busy machine takes its time for both.
#[test]
fn fifty_thousand_named_one_by_one_go_at_once() {
    let timed = |name: &str, named: bool| {
        let mut s = fill(name, 50_000);
        let mut params = json!({"account": "a2", "folder": "Work"});
        if named {
            params["keys"] = json!(s.list.iter().map(|m| m.key.to_id()).collect::<Vec<_>>());
            assert!(params.to_string().len() < 4 << 20, "{} bytes", params.to_string().len());
        } else {
            s.run("list.selectAll", &json!({})).unwrap();
        }
        let walks = s.list_walks();
        let started = std::time::Instant::now();
        s.run("mail.move", &params).unwrap();
        let took = started.elapsed();
        assert_eq!(s.list_walks(), walks);
        assert!(s.list.is_empty() && lot(&s, 100).is_some());
        done(s);
        took
    };
    let selected = timed("transfer-selected", false);
    let named = timed("transfer-named", true);
    assert!(named < selected * 3 + std::time::Duration::from_secs(4), "named {named:?}, selected {selected:?}");
}

/// A conversation shown as one row moves whole, as Outlook's does: none of its messages is left
/// behind.
#[test]
fn a_conversations_row_sends_all_its_messages() {
    let mut s = three_accounts("transfer-conversation", &["Plans", "RE: Plans"]);
    s.run("view.conversations", &json!({"on": true})).unwrap();
    let row = s.row_keys();
    assert_eq!((row.len(), s.list.len()), (1, 2), "one row for both");
    s.run("list.select", &json!({"key": row[0].to_id()})).unwrap();
    s.run("mail.move", &json!({"account": "a2", "folder": "Work"})).unwrap();
    assert_eq!(lot(&s, 1).unwrap().entries.len(), 2);
    assert!(s.list.is_empty());
    done(s);
}
