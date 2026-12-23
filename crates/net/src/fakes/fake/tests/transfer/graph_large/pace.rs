// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A large message over a server that takes so much in a while, or a line that keeps failing: it
//! goes on where it was, a step at a time, and the account does the rest of its work meanwhile.

use super::*;
use crate::fakes::fake_graph::Pace;
use quatrelle_model::job::transfer::TRANSFER_GRAPH_BUSY;

const MS: fn(u64) -> Duration = Duration::from_millis;

fn sent(data: &Arc<Mutex<fake_graph::Data>>) -> usize {
    data.lock().unwrap().filing.ranges.iter().map(|(_, n)| n).sum()
}

/// A lot larger than what the mailbox takes at once (150 MB in five minutes for Microsoft 365):
/// all of it goes, nothing sent twice, and nothing asked before the time the server said.
#[test]
fn more_than_the_server_takes_at_once_goes_in_time() {
    for unsaid in [false, true] {
        let files: Vec<Vec<u8>> = (0..2).map(|i| bytes(12_000_000, i)).collect();
        let raws: Vec<Vec<u8>> = files.iter().enumerate().map(|(i, f)| with_files(&format!("m{i}"), std::slice::from_ref(f))).collect();
        let (mut r, data) = rig("pace", &raws);
        data.lock().unwrap().filing.pace = Some(Pace { unsaid, ..Pace::new(8_500_000, MS(2_500), MS(10)) });
        r.file_all();
        assert!(r.all_filed(), "{:?}", r.states());
        let mut there: Vec<_> = r.there().iter().map(|h| files_of(&h.raw).remove(0)).collect();
        there.sort();
        let mut given = files.clone();
        given.sort();
        assert!(there == given, "not the files sent");
        assert!(nothing_left(&r));
        assert_eq!(sent(&data), 24_000_000, "nothing twice");
        let d = data.lock().unwrap();
        let pace = d.filing.pace.as_ref().unwrap();
        assert!(pace.refused > 0 && pace.refused < 40, "{}", pace.refused);
        assert_eq!((pace.early, d.filing.opened), (0, 2));
        drop(d);
        r.end();
    }
}

/// While the server asks to wait, or takes a large message slowly, what else is asked of the
/// account is done.
#[test]
fn the_account_does_the_rest_meanwhile() {
    for slow in [false, true] {
        let files = [bytes(20_000_000, 1)];
        let to = Peer::new(Kind::Graph, "a2");
        to.deliver(&Store::memory(), "Inbox", &mail("other", "other"), false);
        let mut r = Rig::new("meanwhile", to, &[with_files("slow", &files)]);
        let data = server(&r.to);
        {
            let mut d = data.lock().unwrap();
            if slow {
                d.filing.range_takes = MS(400);
            } else {
                d.filing.pace = Some(Pace::new(12_000_000, MS(4_000), MS(10)));
            }
        }
        eventually("listed", || keys(&r.store, "a2", "INBOX").len() == 1);
        let key = keys(&r.store, "a2", "INBOX").remove(0);
        let read = Job::Apply { account: "a2".into(), op: Op::SetFlag { keys: vec![key], flag: quatrelle_model::Flag::Seen, on: true, all: false } };
        r.pool.submit(Job::Transfer { job: file(&r.to) });
        if slow {
            r.pool.submit(read.clone());
        }
        let step = |e: &Event| matches!(e, Event::Transfer { event: transfer::Event::Filed { more: true, halt: None, .. } });
        until(&r.pool, "a first step, and more to do", step);
        // The next step waits its time, or its turn.
        r.pool.submit(Job::Transfer { job: file(&r.to) });
        if !slow {
            r.pool.submit(read);
        }
        eventually("marked read on the server", || data.lock().unwrap().messages.iter().any(|m| m.read && m.raw.starts_with(b"From: Zoe Park")));
        assert!(r.there().is_empty(), "slow {slow}: only once the message was there");
        until(&r.pool, "the next step", |e| matches!(e, Event::Transfer { .. }));
        r.file_all();
        arrived(&r, "meanwhile", &files);
        assert_eq!(sent(&data), 20_000_000, "nothing twice");
        r.end();
    }
}

/// The line fails at every range, each kept or lost: one upload, to its end.
#[test]
fn a_line_that_fails_at_every_range_gets_there() {
    let files = [bytes(20_000_000, 1)];
    let (mut r, data) = rig("line", &[with_files("line", &files)]);
    data.lock().unwrap().filing.puts = [Put::CutKept, Put::CutLost].repeat(12).into();
    r.file_all();
    arrived(&r, "line", &files);
    assert_eq!(data.lock().unwrap().filing.opened, 1);
    r.end();
}

/// The line down for longer than a step waits: once the account is connected again, the upload
/// goes on from there.
#[test]
fn a_line_down_for_long_goes_on_after() {
    let files = [bytes(12_000_000, 1)];
    let (mut r, data) = rig("down", &[with_files("down", &files)]);
    data.lock().unwrap().filing.puts = [vec![Put::Taken], vec![Put::CutLost; 7]].concat().into();
    r.file_all();
    arrived(&r, "down", &files);
    let d = data.lock().unwrap();
    assert_eq!(d.filing.opened, 1);
    assert_eq!(d.filing.ranges.iter().filter(|(from, _)| *from == 0).count(), 1, "from its start again: {:?}", d.filing.ranges);
    drop(d);
    r.end();
}

/// A server that asks to wait for ever: the transfer ends, says so, and nothing is left.
#[test]
fn a_server_that_always_asks_to_wait_ends_it() {
    let (mut r, data) = rig("endless", &[with_files("endless", &[bytes(4_000_000, 1)]), mail("one", "one")]);
    let mut pace = Pace::new(100_000, MS(60_000), MS(10));
    pace.unsaid = true;
    data.lock().unwrap().filing.pace = Some(pace);
    let mut last = None;
    for _ in 0..60 {
        let transfer::Event::Filed { more, halt, .. } = r.file() else { panic!("filed") };
        last = halt;
        if !more {
            break;
        }
    }
    assert_eq!(last, Some(Halt::Refuse { why: TRANSFER_GRAPH_BUSY.into() }));
    assert_eq!(r.states(), [kept(TRANSFER_GRAPH_BUSY), kept(TRANSFER_GRAPH_BUSY)]);
    assert!(data.lock().unwrap().messages.is_empty(), "left behind");
    r.end();
}

/// Cancelled in the middle, or its account stopped: what was begun is taken away.
#[test]
fn what_was_begun_goes_when_nobody_wants_it() {
    for stopped in [false, true] {
        let (mut r, data) = rig("cancel", &[with_files("cancel", &[bytes(20_000_000, 1)])]);
        data.lock().unwrap().filing.range_takes = MS(400);
        let transfer::Event::Filed { more, halt, .. } = r.file() else { panic!("filed") };
        assert!(more && halt.is_none(), "{halt:?}");
        assert_eq!(data.lock().unwrap().messages.len(), 1, "begun");
        assert_eq!(r.states(), [TransferState::Staged], "nothing of it is in its folder, which is known");
        if stopped {
            r.pool.submit(Job::WorkOffline { on: true });
        } else {
            r.store.update_transfer_lot("a1", 1, |l| l.entries.iter_mut().for_each(|e| e.keep("cancelled"))).unwrap();
            r.file();
        }
        eventually("taken away", || data.lock().unwrap().messages.is_empty());
        r.end();
    }
}

/// The program gone in the middle of a message, with no time for anything: at the next start it
/// is made again, there once, and what was begun is taken away.
#[test]
fn begun_when_the_program_closed_is_there_once() {
    let files = [bytes(20_000_000, 1)];
    let (mut r, data) = rig("closed", &[with_files("closed", &files)]);
    data.lock().unwrap().filing.range_takes = MS(400);
    r.file();
    {
        // As it is on the disk while a step is on its way.
        data.lock().unwrap().down = true;
        let sending = TransferState::Sending { before: Vec::new(), uid_next: None, tries: 1 };
        r.store.update_transfer_lot("a1", 1, |l| l.entries.iter_mut().for_each(|e| e.state = sending.clone())).unwrap();
    }
    let store = r.store.clone();
    r.pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    assert_eq!(data.lock().unwrap().messages.len(), 1, "what was begun is there");
    {
        let mut d = data.lock().unwrap();
        (d.down, d.filing.range_takes) = (false, Duration::ZERO);
    }
    r.pool = online(&store, &[&r.to]);
    store.save_accounts(&[Peer::new(Kind::Local, "a1").account(), r.to.account()]).unwrap();
    r.file_all();
    arrived(&r, "closed", &files);
    r.end();
}

/// The server goes as the whole message is asked to go to its folder, moved or not: it's there
/// once, and never deleted for not having been told.
#[test]
fn a_move_whose_answer_is_lost_with_the_server_is_there_once() {
    let files = [bytes(4_000_000, 1)];
    for done in [false, true] {
        let (mut r, data) = rig("gone", &[with_files("gone", &files)]);
        data.lock().unwrap().filing.gone_at_move = Some(done);
        let transfer::Event::Filed { halt, .. } = r.file() else { panic!("filed") };
        assert!(matches!(halt, Some(Halt::Wait { .. })), "{halt:?}");
        assert_eq!(data.lock().unwrap().messages.len(), 1);
        data.lock().unwrap().down = false;
        until(&r.pool, "online again", |e| matches!(e, Event::Status { account, status: SyncStatus::Online { .. } } if account == "a2"));
        r.file_all();
        arrived(&r, &format!("moved: {done}"), &files);
        assert_eq!(sent(&data), 4_000_000, "nothing twice");
        r.end();
    }
}

/// What was begun deleted by the user, or by a rule that empties the folder: it is made again.
#[test]
fn one_deleted_in_the_middle_is_made_again() {
    let files = [bytes(20_000_000, 1)];
    let (mut r, data) = rig("emptied", &[with_files("emptied", &files)]);
    data.lock().unwrap().filing.range_takes = MS(400);
    r.file();
    {
        let mut d = data.lock().unwrap();
        assert_eq!(d.messages.len(), 1);
        d.messages.clear();
        d.filing.range_takes = Duration::ZERO;
    }
    r.file_all();
    arrived(&r, "emptied", &files);
    r.end();
}
