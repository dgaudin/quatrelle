// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Transfers cut on the way: a connection lost, Quatrelle closed and opened again, a mailbox full.
//! No message is lost, none is there twice.

use super::*;
use quatrelle_model::job::transfer::{Halt, TRANSFER_QUOTA, TransferState};

fn ten(store: &Store, p: &Peer) -> Vec<String> {
    let mut names: Vec<String> = (0..10).map(|n| format!("m{n}")).collect();
    for s in &names {
        p.deliver(store, "INBOX", &mail(s, s), false);
    }
    names.sort();
    names
}

fn states(store: &Store) -> Vec<TransferState> {
    store.transfer_lot("a1", 1).unwrap().map(|l| l.entries.into_iter().map(|e| e.state).collect()).unwrap_or_default()
}

/// How many times an IMAP server was asked for a message's source.
fn asked(p: &Peer) -> usize {
    let Server::Imap(st, _) = &p.server else { panic!("IMAP") };
    st.lock().unwrap().log.iter().filter(|l| l.to_ascii_uppercase().contains("BODY.PEEK[]")).count()
}

/// The fourth of ten is filed and its answer never comes; Quatrelle is closed there and opened
/// again: ten messages in the target, none in the source.
#[test]
fn a_cut_at_the_fourth_of_ten_resumes_without_loss_or_double() {
    for kind in SERVERS {
        let store = store(&format!("transfer-cut-{kind:?}"));
        let (from, to) = (Peer::new(Kind::Imap, "a1"), Peer::new(kind, "a2"));
        let names = ten(&store, &from);
        let mut pool = online(&store, &[&from, &to]);
        lot_of(&store, "a1", &keys(&store, "a1", "INBOX"), &to.account(), "Work", false);
        step(&mut pool, transfer::Job::Read { account: "a1".into(), lot: 1 });
        to.cut_after_skipping(3);
        // A step has two seconds here: a computer kept busy may take several to come to the cut.
        let mut sooner = 0;
        let said = loop {
            match step(&mut pool, file(&to)) {
                transfer::Event::Filed { filed, kept, more: true, halt: None, .. } if kept.is_empty() => sooner += filed.len(),
                other => break other,
            }
        };
        match said {
            transfer::Event::Filed { filed, halt: Some(Halt::Wait { .. }), .. } => {
                assert_eq!(sooner + filed.len(), 3, "{kind:?}");
                assert_eq!(to.held(&store, "Work").len(), 4, "{kind:?}: the fourth is there, untold");
                assert!(matches!(states(&store)[3], TransferState::Sending { .. }), "{kind:?}");
            }
            // Over HTTP the folder can be looked in at once, on another connection.
            transfer::Event::Filed { filed, kept, halt: None, .. } if kind != Kind::Imap => {
                assert_eq!((sooner + filed.len(), kept.len(), to.held(&store, "Work").len()), (10, 0, 10), "{kind:?}");
            }
            other => panic!("{kind:?}: {other:?}"),
        }
        drop(pool);
        assert_eq!(from.held(&store, "INBOX").len(), 10, "{kind:?}: nothing leaves before it's checked");

        let mut pool = online(&store, &[&from, &to]);
        let done = drive(&mut pool, &store, &to, false);
        assert!(done.kept.is_empty(), "{kind:?}: {:?}", done.kept);
        assert_eq!(subjects(&to.held(&store, "Work")), names, "{kind:?}");
        eventually("the source emptied", || from.held(&store, "INBOX").is_empty());
        assert!(states(&store).is_empty() && set_aside(&store, "a1") == 0, "{kind:?}");
        drop(pool);
        let _ = std::fs::remove_dir_all(store.root());
    }
}

/// Closed once the messages are set aside: the source isn't asked for them again.
#[test]
fn a_restart_after_staged_reads_nothing_again() {
    let store = store("transfer-restart-staged");
    let (from, to) = (Peer::new(Kind::Imap, "a1"), Peer::new(Kind::Imap, "a2"));
    let names = ten(&store, &from);
    let mut pool = online(&store, &[&from, &to]);
    lot_of(&store, "a1", &keys(&store, "a1", "INBOX"), &to.account(), "Work", true);
    step(&mut pool, transfer::Job::Read { account: "a1".into(), lot: 1 });
    drop(pool);
    let before = asked(&from);
    assert!(before > 0);
    let mut pool = online(&store, &[&from, &to]);
    let done = drive(&mut pool, &store, &to, true);
    assert_eq!((done.filed, done.kept.len()), (10, 0));
    assert_eq!(asked(&from), before, "read once");
    assert_eq!(subjects(&to.held(&store, "Work")), names);
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// Closed with one message on its way, not there: only that one and those after it are filed.
#[test]
fn a_restart_after_sending_redeposits_only_what_is_missing() {
    let store = store("transfer-restart-sending");
    let (from, to) = (Peer::new(Kind::Imap, "a1"), Peer::new(Kind::Imap, "a2"));
    let names = ten(&store, &from);
    let mut pool = online(&store, &[&from, &to]);
    let all = keys(&store, "a1", "INBOX");
    lot_of(&store, "a1", &all, &to.account(), "Work", true);
    step(&mut pool, transfer::Job::Read { account: "a1".into(), lot: 1 });
    drop(pool);
    // Four filed and written so, the fifth said on its way and stopped before it left.
    for n in 0..4 {
        to.deliver(&store, "Work", &mail(&format!("m{n}"), &format!("m{n}")), false);
    }
    store
        .update_transfer_lot("a1", 1, |l| {
            for (n, e) in l.entries.iter_mut().enumerate().take(5) {
                e.state = match n {
                    0..4 => TransferState::Filed { id: (n + 1).to_string() },
                    _ => TransferState::Sending { before: Vec::new(), uid_next: Some(5), tries: 1 },
                };
            }
        })
        .unwrap();
    let Server::Imap(st, _) = &to.server else { panic!("IMAP") };
    let mut pool = online(&store, &[&from, &to]);
    let done = drive(&mut pool, &store, &to, true);
    assert!(done.kept.is_empty(), "{:?}", done.kept);
    assert_eq!(st.lock().unwrap().appends, 6, "the fifth and the five after it");
    assert_eq!(subjects(&to.held(&store, "Work")), names);
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// The target's mailbox full after two: those two leave the source, the eight others stay there.
#[test]
fn nothing_is_expunged_that_is_not_filed() {
    for kind in SERVERS {
        let store = store(&format!("transfer-full-{kind:?}"));
        let (from, to) = (Peer::new(Kind::Imap, "a1"), Peer::new(kind, "a2"));
        let names = ten(&store, &from);
        let mut pool = online(&store, &[&from, &to]);
        lot_of(&store, "a1", &keys(&store, "a1", "INBOX"), &to.account(), "Work", false);
        to.full_after(2);
        let done = drive(&mut pool, &store, &to, false);
        assert_eq!((done.filed, done.kept.len()), (2, 8), "{kind:?}");
        assert!(done.kept.iter().all(|(_, why)| why == TRANSFER_QUOTA), "{kind:?}: {:?}", done.kept);
        eventually("the two gone", || from.held(&store, "INBOX").len() == 8);
        let (there, here) = (to.held(&store, "Work"), from.held(&store, "INBOX"));
        let mut all = [subjects(&there), subjects(&here)].concat();
        all.sort();
        assert_eq!((there.len(), all), (2, names), "{kind:?}: each is in one place");
        drop(pool);
        let _ = std::fs::remove_dir_all(store.root());
    }
}
