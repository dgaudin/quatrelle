// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a message handed over that nobody answers for doesn't stay out of the list for
//! ever, and a step on this computer that couldn't be done is asked for again.

use quatrelle_model::job::transfer::TRANSFER_MAYBE_TWICE;

use super::resume::{left, sending};
use super::*;

const DAY: i64 = 86_400;

fn may_be_twice(s: &Session) -> bool {
    s.notices.iter().any(|n| n.error && n.text == format!("1 messages stay where they were: {TRANSFER_MAYBE_TWICE}"))
}

fn offline(s: &mut Session) {
    let jobs = s.take_jobs();
    assert_eq!(steps(&jobs), ["file 4"]);
    net(s, &jobs[0], 0, None, Some(Halt::Wait { why: "offline".into() }));
}

/// Found in review: with a target never connected again, the original stayed hidden for ever.
#[test]
fn a_message_unanswered_for_a_day_comes_back() {
    let mut s = left("unanswered-day", false, &[sending(), TransferState::Staged]);
    offline(&mut s);
    s.clock.now += DAY - 60;
    s.tick();
    assert!(s.list.is_empty(), "not yet");
    s.clock.now += 120;
    s.tick();
    assert_eq!(s.list.len(), 1);
    assert!(steps(&s.take_jobs()).contains(&"settle 4 1".to_string()));
    s.apply(Event::Status { account: "a2".into(), status: SyncStatus::Online { at: 0 } });
    assert_eq!(steps(&s.take_jobs()), ["file 4"], "the other one still goes");
    done(s);
}

/// The day is counted across restarts.
#[test]
fn a_restart_doesnt_start_the_day_again() {
    let s = left("unanswered-restart", false, &[sending()]);
    let store = s.store.clone().unwrap();
    drop(s);
    let mut s = open(store);
    s.clock.now += DAY + 60;
    s.follow_transfers();
    s.tick();
    // Its account may be connected at this very start: a look goes first.
    assert_eq!(steps(&s.take_jobs()), ["file 4"]);
    net(
        &mut s,
        &Job::Transfer { job: transfer::Job::File { account: "a2".into(), from: "a1".into(), lot: 4, local: false } },
        0,
        None,
        Some(Halt::Wait { why: "offline".into() }),
    );
    s.tick();
    assert_eq!(s.list.len(), 1);
    assert!(may_be_twice(&s), "{:?}", s.notices);
    done(s);
}

/// Cancel all gives back what nobody can say went, unless its step is being done right now.
#[test]
fn cancel_all_gives_back_what_is_unanswered() {
    let mut s = left("unanswered-cancel", false, &[sending()]);
    offline(&mut s);
    s.run("work.cancelAll", &json!({})).unwrap();
    assert_eq!(s.list.len(), 1);
    assert!(may_be_twice(&s), "{:?}", s.notices);
    done(s);
}

/// A step into an account on this computer that couldn't be done (the disk busy or full): no
/// connection will ever come back for it, so it's asked for again a minute later.
#[test]
fn a_step_on_this_computer_that_waits_is_asked_again() {
    let mut s = three_accounts("unanswered-local", &["Plans"]);
    s.run("list.selectAll", &json!({})).unwrap();
    s.run("mail.copy", &json!({"account": "a3", "folder": "INBOX"})).unwrap();
    let jobs = s.take_jobs();
    let read = jobs.iter().find(|j| matches!(j, Job::Transfer { .. })).unwrap();
    net(&mut s, read, 1, None, None);
    let jobs = s.take_jobs();
    assert_eq!(steps(&jobs), ["file 1"]);
    net(&mut s, &jobs[0], 0, None, Some(Halt::Wait { why: "disk".into() }));
    s.tick();
    assert!(steps(&s.take_jobs()).is_empty());
    s.clock.now += 61;
    s.tick();
    assert_eq!(steps(&s.take_jobs()), ["file 1"]);
    done(s);
}
