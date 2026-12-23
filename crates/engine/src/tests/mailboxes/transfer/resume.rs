// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: transfers taken up again from their carnets, one test for each state a stop can
//! leave them in.

use quatrelle_model::job::transfer::{TRANSFER_GRAPH_LEFT, TRANSFER_MAYBE_TWICE, TRANSFER_SOURCE_CHANGED, TransferEntry, target_server};

use super::*;

/// A carnet of `a1`'s whole Inbox to Work of `a2`, each message in the state given, and the app
/// opened on it.
pub(super) fn left(name: &str, copy: bool, states: &[TransferState]) -> Session {
    left_with(name, copy, states, |_, _| {})
}

fn left_with(name: &str, copy: bool, states: &[TransferState], meanwhile: impl FnOnce(&Store, &mut TransferLot)) -> Session {
    let subjects: Vec<String> = (0..states.len()).map(|i| format!("m{i}")).collect();
    let s = three_accounts(name, &subjects.iter().map(String::as_str).collect::<Vec<_>>());
    let store = s.store.clone().unwrap();
    let list = store.load_folder("a1", "INBOX").unwrap().messages;
    let entries = list.iter().zip(states).map(|(m, state)| TransferEntry {
        sha256: Some("a".repeat(64)),
        size: Some(100),
        state: state.clone(),
        ..TransferEntry::waiting(m)
    });
    let mut lot = TransferLot {
        lot: 4,
        source: "a1".into(),
        to_account: "a2".into(),
        to_folder: "Work".into(),
        target_server: target_server(&s.account("a2").unwrap().config),
        source_server: target_server(&s.account("a1").unwrap().config),
        copy,
        by_rule: false,
        unanswered_since: None,
        entries: entries.collect(),
    };
    meanwhile(&store, &mut lot);
    if !lot.entries.is_empty() {
        store.add_transfer_lot(&lot).unwrap();
    }
    drop(s);
    let mut s = open(store);
    assert!(steps(&s.take_jobs()).is_empty(), "a session that only opens does nothing of it (the CLI's)");
    s.follow_transfers();
    s
}

pub(super) fn sending() -> TransferState {
    TransferState::Sending { before: Vec::new(), uid_next: Some(3), tries: 1 }
}

fn filed() -> TransferState {
    TransferState::Filed { id: "7".into() }
}

#[test]
fn a_waiting_lot_is_read_again_at_start() {
    let mut s = left("resume-waiting", false, &[TransferState::Waiting, TransferState::Waiting]);
    let jobs = s.take_jobs();
    assert_eq!(steps(&jobs), ["read 4"]);
    play(&mut s, jobs);
    assert_eq!(said(&s), ["2 messages moved to Home › Work"]);
    // The next gesture's carnet takes a number of its own.
    keep(s.store.as_ref().unwrap(), "a1", "Later", &["Notes"]);
    let folders = s.store.as_ref().unwrap().load_folders("a1").unwrap();
    s.apply(Event::Folders { account: "a1".into(), folders });
    s.run("folder.open", &json!({"account": "a1", "folder": "Later"})).unwrap();
    s.take_jobs();
    assert_eq!(steps(&send_all(&mut s, "mail.copy")), ["read 5"]);
    done(s);
}

#[test]
fn a_staged_lot_is_filed_at_start_without_reading() {
    let mut s = left("resume-staged", false, &[TransferState::Staged, TransferState::Staged]);
    assert_eq!(steps(&s.take_jobs()), ["file 4"]);
    done(s);
}

/// What was set aside is gone or damaged: the network layer finds it so as it files, and the
/// message is read again.
#[test]
fn a_staged_entry_without_its_source_is_read_again() {
    let mut s = left("resume-unread", false, &[TransferState::Staged]);
    assert_eq!(steps(&s.take_jobs()), ["file 4"]);
    s.store.as_ref().unwrap().update_transfer_lot("a1", 4, |l| l.entries[0].state = TransferState::Waiting).unwrap();
    let nothing = transfer::Event::Filed {
        account: "a2".into(),
        from: "a1".into(),
        lot: 4,
        filed: Vec::new(),
        numbers: Vec::new(),
        kept: Vec::new(),
        more: false,
        halt: None,
    };
    s.apply(Event::Transfer { event: nothing });
    assert_eq!(steps(&s.take_jobs()), ["read 4"]);
    done(s);
}

/// One on its way: the target is asked before anything else is read or filed (the step that files
/// starts with it).
#[test]
fn a_sending_lot_is_checked_before_anything_else() {
    let mut s = left("resume-sending", false, &[sending()]);
    assert_eq!(steps(&s.take_jobs()), ["file 4"]);
    assert!(s.list.is_empty(), "not back while nobody knows");
    done(s);
}

#[test]
fn a_kept_entry_comes_back_once_with_its_reason() {
    let kept = TransferState::Kept { why: TRANSFER_TOO_BIG.into() };
    let mut s = left("resume-kept", false, &[kept.clone(), kept]);
    let jobs = s.take_jobs();
    assert_eq!(steps(&jobs), ["settle 4 2"]);
    assert_eq!(s.list.len(), 2);
    assert_eq!(said(&s), ["2 messages stay where they were: it is larger than 64 MB"]);
    play(&mut s, jobs);
    let store = s.store.clone().unwrap();
    drop(s);
    let mut again = open(store);
    again.follow_transfers();
    assert!(said(&again).is_empty(), "said once");
    done(again);
}

#[test]
fn an_offline_target_waits_then_resumes_when_it_connects() {
    let mut s = left("resume-offline", false, &[TransferState::Staged]);
    let jobs = s.take_jobs();
    net(&mut s, &jobs[0], 0, None, Some(Halt::Wait { why: "offline".into() }));
    assert!(steps(&s.take_jobs()).is_empty());
    s.apply(Event::Status { account: "a2".into(), status: SyncStatus::Online { at: 0 } });
    let jobs = s.take_jobs();
    assert_eq!(steps(&jobs), ["file 4"]);
    // Send / Receive asks for them too.
    net(&mut s, &jobs[0], 0, None, Some(Halt::Wait { why: "offline".into() }));
    s.run("mail.sync", &json!({})).unwrap();
    assert_eq!(steps(&s.take_jobs()), ["file 4"]);
    done(s);
}

/// The target account has another server now: nothing goes there, and what may have gone is said.
#[test]
fn a_changed_target_server_keeps_everything() {
    let states = [TransferState::Waiting, TransferState::Staged, sending()];
    let mut s = left_with("resume-changed", false, &states, |_, l| l.target_server = "imap old.example.org:993 me".into());
    assert_eq!(steps(&s.take_jobs()), ["settle 4 3"]);
    assert_eq!(s.list.len(), 3);
    let expected = [TRANSFER_MAYBE_TWICE, TRANSFER_TARGET_CHANGED].map(|w| s.notices.iter().any(|n| n.text.ends_with(w)));
    assert_eq!(expected, [true, true], "{:?}", s.notices);
    done(s);
    // In Microsoft 365, what was begun may be elsewhere than in its folder.
    let mut s = left_with("resume-changed-365", false, &states, |_, l| l.target_server = "graph https://graph.example.com/v1.0 me".into());
    assert_eq!(steps(&s.take_jobs()), ["settle 4 3"]);
    assert!(s.notices.iter().any(|n| n.text.ends_with(TRANSFER_GRAPH_LEFT)), "{:?}", s.notices);
    done(s);
}

#[test]
fn originals_of_a_move_stay_hidden_across_a_restart() {
    let s = left("resume-hidden", false, &[TransferState::Waiting, TransferState::Staged, sending()]);
    assert!(s.list.is_empty());
    done(s);
    let s = left("resume-shown", true, &[TransferState::Waiting, TransferState::Staged, sending()]);
    assert_eq!(s.list.len(), 3, "a copy hides nothing");
    done(s);
}

/// Stopped between a message filed and its original deleted: that one alone is deleted, then
/// leaves the carnet; it isn't filed again.
#[test]
fn filed_but_not_expunged_is_expunged_at_start() {
    let mut s = left("resume-filed", false, &[filed(), filed(), TransferState::Kept { why: "no".into() }]);
    let jobs = s.take_jobs();
    let gone: Vec<u32> = jobs
        .iter()
        .find_map(|j| if let Job::Apply { op: Op::Expunge { keys, .. }, .. } = j { Some(keys.iter().map(|k| k.uid).collect()) } else { None })
        .unwrap();
    assert_eq!((gone, steps(&jobs)), (vec![1, 2], vec!["expunge 2".to_string(), "settle 4 3".to_string()]));
    done(s);
    let mut s = left("resume-copied", true, &[filed()]);
    assert_eq!(steps(&s.take_jobs()), ["settle 4 1"]);
    done(s);
}

/// A carnet that can't be read says nothing certain: no message is deleted, all are in the list.
#[test]
fn a_damaged_carnet_leaves_the_originals_in_place() {
    let mut s = left_with("resume-damaged", false, &[filed(), TransferState::Waiting], |store, l| {
        let dir = store.root().join("a1").join("transfers");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("4.json"), br#"{"lot":4,"source":"a1","entries":[{"key"#).unwrap();
        l.entries.clear();
    });
    assert!(steps(&s.take_jobs()).is_empty());
    assert_eq!(s.list.len(), 2);
    assert!(s.notices.iter().any(|n| n.error && n.text.starts_with("A damaged transfer file")), "{:?}", s.notices);
    done(s);
}

/// Two carnets to one folder, `a1`'s 4 and `a3`'s 5, each with one message in the state given.
fn two_left(name: &str, first: TransferState, second: TransferState) -> Session {
    left_with(name, false, &[first], |store, l| {
        let theirs = store.load_folder("a3", "INBOX").unwrap().messages.remove(0);
        let entry = TransferEntry { sha256: Some("b".repeat(64)), size: Some(100), state: second, ..TransferEntry::waiting(&theirs) };
        let other = TransferLot { lot: 5, source: "a3".into(), source_server: "local".into(), entries: vec![entry], ..l.clone() };
        store.add_transfer_lot(&other).unwrap();
    })
}

/// While nobody knows whether a message got to a folder, no other lot files anything there: its
/// copy could be taken for the one looked for.
#[test]
fn an_unanswered_deposit_holds_back_the_other_lots() {
    // Whichever of the two it is.
    for (first, second, theirs, other) in [(sending(), TransferState::Staged, 4, 5), (TransferState::Staged, sending(), 5, 4)] {
        let mut s = two_left(&format!("resume-held-{theirs}"), first, second);
        let jobs = s.take_jobs();
        assert_eq!(steps(&jobs), [format!("file {theirs}")]);
        net(&mut s, &jobs[0], 0, None, Some(Halt::Wait { why: "cut".into() }));
        assert!(steps(&s.take_jobs()).is_empty(), "{other} waits with it");
        s.apply(Event::Status { account: "a2".into(), status: SyncStatus::Online { at: 0 } });
        let jobs = s.take_jobs();
        assert_eq!(steps(&jobs), [format!("file {theirs}")]);
        // Found: the other's turn.
        let from = if theirs == 4 { "a1" } else { "a3" };
        let store = s.store.clone().unwrap();
        let key = store.update_transfer_lot(from, theirs, |l| {
            l.entries[0].state = filed();
            l.entries[0].key.clone()
        });
        let filed = vec![(key.unwrap().unwrap(), "7".to_string())];
        let event = transfer::Event::Filed {
            account: "a2".into(),
            from: from.into(),
            lot: theirs,
            filed,
            numbers: Vec::new(),
            kept: Vec::new(),
            more: false,
            halt: None,
        };
        s.apply(Event::Transfer { event });
        assert!(steps(&s.take_jobs()).contains(&format!("file {other}")));
        done(s);
    }
}

/// The connection stopped under a deposit, its answer not here yet: the others wait all the same.
#[test]
fn a_deposit_cut_by_the_connection_holds_back_the_other_lots() {
    let mut s = two_left("resume-stopped", TransferState::Staged, TransferState::Staged);
    assert_eq!(steps(&s.take_jobs()), ["file 4"]);
    let store = s.store.clone().unwrap();
    store.update_transfer_lot("a1", 4, |l| l.entries[0].state = sending()).unwrap();
    s.apply(Event::Status { account: "a2".into(), status: SyncStatus::Offline });
    s.apply(Event::Transfer { event: transfer::Job::Read { account: "a3".into(), lot: 5 }.waits("offline").unwrap() });
    assert!(steps(&s.take_jobs()).is_empty());
    s.apply(Event::Status { account: "a2".into(), status: SyncStatus::Online { at: 0 } });
    assert_eq!(steps(&s.take_jobs()), ["file 4"]);
    done(s);
}

/// Two unanswered at once (a carnet of another making): one, then the other, never neither.
#[test]
fn two_unanswered_deposits_are_seen_to_one_by_one() {
    let mut s = two_left("resume-both", sending(), sending());
    assert_eq!(steps(&s.take_jobs()), ["file 4"]);
    done(s);
}

/// Found in review: only the target's server was kept in the carnet. The source on another server
/// since, its messages' numbers are other messages' there: nothing is read nor deleted.
#[test]
fn a_changed_source_server_deletes_nothing() {
    let states = [TransferState::Waiting, TransferState::Staged, sending(), filed()];
    let mut s = left_with("resume-source", false, &states, |_, l| l.source_server = "imap old.example.org:993 me".into());
    assert_eq!(steps(&s.take_jobs()), ["settle 4 4"]);
    assert_eq!(s.list.len(), 4);
    let mut said = said(&s);
    said.sort_unstable();
    let stay = |why: &str| format!("2 messages stay where they were: {why}");
    assert_eq!(said, [stay(TRANSFER_MAYBE_TWICE), stay(TRANSFER_SOURCE_CHANGED)]);
    done(s);
    // A carnet from before the source's server was kept goes on.
    let mut s = left_with("resume-source-unsaid", false, &[TransferState::Waiting], |_, l| l.source_server.clear());
    assert_eq!(steps(&s.take_jobs()), ["read 4"]);
    done(s);
}

/// The same while the app runs: the account's settings changed between a deposit and its answer.
#[test]
fn a_source_moved_to_another_server_meanwhile_deletes_nothing() {
    let mut s = left("source-moved", false, &[TransferState::Staged, TransferState::Staged]);
    let jobs = s.take_jobs();
    assert_eq!(steps(&jobs), ["file 4"]);
    let mut config = s.account("a1").unwrap().config.clone();
    config.name = "Another name".into();
    s.update_account(config.clone(), None).unwrap();
    assert!(s.list.is_empty() && steps(&s.take_jobs()).is_empty(), "the same server: it goes on");
    config.imap.host = "imap.other.example".into();
    s.update_account(config, None).unwrap();
    assert_eq!(s.list.len(), 2, "back in the list");
    net(&mut s, &jobs[0], 1, None, None);
    let jobs = s.take_jobs();
    assert!(!steps(&jobs).iter().any(|j| j.starts_with("expunge")), "{jobs:?}");
    assert!(said(&s).iter().any(|t| t.ends_with(TRANSFER_SOURCE_CHANGED)), "{:?}", s.notices);
    done(s);
}
