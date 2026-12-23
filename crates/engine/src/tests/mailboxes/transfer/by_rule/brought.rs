// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a message on its way into an Inbox, and the same one come in there by itself
//! before anybody said which number the copy has. The copy is never announced nor taken by a
//! rule, the other always is, once: on an IMAP server (`a2`) or behind a web API (`a4`).

use quatrelle_model::job::transfer::{TRANSFER_GRAPH_LEFT, TRANSFER_MAYBE_TWICE, TRANSFER_UNCONFIRMED};

use super::*;

/// Both rules that would pass it round, the copy of Plans being filed in `to`: the session, the
/// message, and the step nobody has answered yet.
fn being_filed(name: &str, to: &str) -> (Session, Summary, Vec<Job>) {
    let mut s = ruled(name, &[rule("a1", "Plans", to, "INBOX"), rule(to, "Plans", "a1", "INBOX")]);
    let copy = Summary { date: NOW, ..plans(&s) };
    let read = run_now(&mut s);
    net(&mut s, &read[0], 20, None, None);
    let file: Vec<Job> = s.take_jobs().into_iter().filter(|j| !steps(std::slice::from_ref(j)).is_empty()).collect();
    assert_eq!(steps(&file), ["file 1"], "{to}");
    s.new_mail.clear();
    (s, copy, file)
}

/// The numbers of what was announced since, and of what a rule of `to` sent on.
fn taken(s: &mut Session, to: &str) -> (Vec<u32>, Vec<u32>) {
    let new = s.take_new_mail().iter().map(|m| m.key.uid).collect();
    let lots = s.store.as_ref().unwrap().transfer_lots(to).unwrap().0;
    (new, lots.iter().flat_map(|l| l.entries.iter().map(|e| e.key.uid)).collect())
}

#[test]
fn what_comes_in_before_the_answer_waits_for_it() {
    for to in ["a2", "a4"] {
        for order in [[6, 7], [7, 8]] {
            let (mut s, copy, file) = being_filed("brought-before-answer", to);
            for uid in order {
                arrives(&mut s, to, uid, &copy);
                assert_eq!(taken(&mut s, to), (vec![], vec![]), "{to}: {uid} may be the copy");
            }
            net(&mut s, &file[0], 20, None, None);
            let own = if order[0] == 7 { 8 } else { 6 };
            assert_eq!(taken(&mut s, to), (vec![own], vec![own]), "{to}: the answer says the other is the copy");
            done(s);
        }
    }
}

/// A copy not handed over yet can't be what comes in: nothing waits.
#[test]
fn what_comes_in_before_the_copy_is_handed_over_is_new_at_once() {
    for to in ["a2", "a4"] {
        let mut s = ruled("brought-not-handed-over", &[rule("a1", "Plans", to, "INBOX")]);
        let copy = Summary { date: NOW, ..plans(&s) };
        let jobs = run_now(&mut s);
        assert_eq!(steps(&jobs), ["read 1"]);
        arrives(&mut s, to, 6, &copy);
        assert_eq!(taken(&mut s, to).0, [6], "{to}");
        play(&mut s, jobs);
        arrives(&mut s, to, 7, &copy);
        assert!(taken(&mut s, to).0.is_empty(), "{to}: the copy");
        done(s);
    }
}

/// The copy refused, what came in meanwhile was nobody's.
#[test]
fn what_waited_for_a_copy_never_made_is_new() {
    for to in ["a2", "a4"] {
        let (mut s, copy, file) = being_filed("brought-refused", to);
        arrives(&mut s, to, 6, &copy);
        net(&mut s, &file[0], 0, Some((1, TRANSFER_TOO_BIG)), None);
        assert_eq!(taken(&mut s, to), (vec![6], vec![6]), "{to}");
        done(s);
    }
}

/// Given back as perhaps there all the same, whatever words say so: the only one that came in is taken
/// for the copy, and isn't sent back.
#[test]
fn what_may_be_the_copy_given_back_as_perhaps_there_is_announced_and_goes_no_further() {
    for why in [TRANSFER_MAYBE_TWICE, TRANSFER_GRAPH_LEFT, TRANSFER_UNCONFIRMED] {
        let (mut s, copy, file) = being_filed("brought-perhaps", "a4");
        arrives(&mut s, "a4", 7, &copy);
        net(&mut s, &file[0], 0, Some((1, why)), None);
        assert_eq!(taken(&mut s, "a4"), (vec![7], vec![]), "{why}");
        arrives(&mut s, "a4", 8, &copy);
        assert_eq!(taken(&mut s, "a4").0, [8], "{why}: nothing more is expected");
        done(s);
    }
}

/// A web API that would list the copy under another id than the one it answered: the copy isn't told
/// from other mail then, and no rule takes it on all the same, or both would pass it round for ever.
#[test]
fn a_copy_listed_under_another_id_is_never_passed_round() {
    for before in [true, false] {
        let (mut s, copy, file) = being_filed("brought-other-id", "a4");
        if before {
            arrives(&mut s, "a4", 9, &copy);
        }
        net(&mut s, &file[0], 20, None, None);
        if !before {
            arrives(&mut s, "a4", 9, &copy);
        }
        s.tick();
        assert_eq!(taken(&mut s, "a4"), (vec![], vec![]), "7 may still come in");
        s.clock.now += 599;
        s.tick();
        assert_eq!(taken(&mut s, "a4"), (vec![], vec![]));
        s.clock.now += 1;
        s.tick();
        assert_eq!(taken(&mut s, "a4"), (vec![9], vec![]), "announced, and it stops there");
        done(s);
    }
}

/// The same come in by itself between the answer and the copy waits for it, a few seconds, and is new.
#[test]
fn what_comes_in_before_the_number_is_seen_is_new_once_it_is() {
    let (mut s, copy, file) = being_filed("brought-before-seen", "a4");
    net(&mut s, &file[0], 20, None, None);
    arrives(&mut s, "a4", 6, &copy);
    s.tick();
    assert_eq!(taken(&mut s, "a4"), (vec![], vec![]));
    arrives(&mut s, "a4", 7, &copy);
    s.tick();
    assert_eq!(taken(&mut s, "a4"), (vec![6], vec![6]));
    done(s);
}

/// Quatrelle stopped between the two: what waited still does. Where the copy's number is not known
/// any more (a web API), both are announced and no rule takes either; the only one is the copy.
#[test]
fn what_waits_for_an_answer_still_does_after_a_restart() {
    for (to, uids, new, ruled) in [
        ("a2", vec![6, 7], vec![6], vec![6]),
        ("a4", vec![6, 7], vec![6, 7], vec![]),
        ("a2", vec![7], vec![], vec![]),
        ("a4", vec![7], vec![], vec![]),
    ] {
        let (mut s, copy, _) = being_filed("brought-restarted", to);
        for uid in &uids {
            arrives(&mut s, to, *uid, &copy);
        }
        let store = s.store.clone().unwrap();
        store
            .update_transfer_lot("a1", 1, |l| l.entries[0].state = TransferState::Filed { id: if to == "a2" { "7" } else { "AAMk7" }.into() })
            .unwrap();
        drop(s);
        let mut s = open(store);
        s.follow_transfers();
        s.tick();
        let mut said = taken(&mut s, to);
        said.0.sort_unstable();
        assert_eq!(said, (new, ruled), "{to} {uids:?}");
        done(s);
    }
}

/// The account it left removed meanwhile: nothing waits for its answer any more.
#[test]
fn what_waited_for_an_account_removed_is_new() {
    let (mut s, copy, _) = being_filed("brought-source-removed", "a2");
    arrives(&mut s, "a2", 6, &copy);
    s.run("account.remove", &json!({"account": "a1"})).unwrap();
    s.tick();
    assert_eq!(taken(&mut s, "a2").0, [6]);
    done(s);
}

/// Put back from Archives: the folder is read again before the answer comes.
#[test]
fn a_message_put_back_is_told_from_the_same_come_in_by_itself() {
    let mut s = ruled("brought-put-back", &[rule("a2", "Budget", "a1", "INBOX")]);
    let archives = s.archives_account().unwrap();
    let store = s.store.clone().unwrap();
    keep(&store, &archives, "INBOX", &["Budget"]);
    drop(s);
    let mut s = open(store.clone());
    let old = store.load_folder(&archives, "INBOX").unwrap().messages[0].clone();
    s.run("folder.open", &json!({"account": archives, "folder": "INBOX"})).unwrap();
    s.run("mail.move", &json!({"account": "a2", "folder": "INBOX", "keys": [old.key.to_id()]})).unwrap();
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::PutBack { .. })));
    s.new_mail.clear();
    let copy = Summary { date: NOW, ..old.clone() };
    arrives(&mut s, "a2", 6, &copy);
    arrives(&mut s, "a2", 7, &copy);
    assert_eq!(taken(&mut s, "a2"), (vec![], vec![]));
    s.apply(Event::PutBack { account: "a2".into(), back: vec![(old.key, Some(7))], kept: Vec::new() });
    assert_eq!(taken(&mut s, "a2"), (vec![6], vec![6]));
    done(s);
}
