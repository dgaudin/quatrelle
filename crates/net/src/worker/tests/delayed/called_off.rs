// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message an Exchange server holds to send at its time, called off (`RopAbortSubmit`) before
//! it's taken out of its Outbox: the fake server, answering as Exchange, sends at its time one
//! that was only deleted. Refused, it's taken out all the same, and the user is told.

use super::*;
use crate::fakes::fake_ews::Grommunio;
use crate::worker::send::held::{BACK_NOW, MAY_STILL_GO, NOT_BACK_YET, NOT_CALLED_OFF};

/// `ecUnableToAbort`.
const UNABLE: u32 = 0x8004_0114;

struct Held {
    rig: Rig,
    store: Store,
    pool: Pool,
    w: Worker,
    at: i64,
}

/// The message 7 handed over, waiting on the server.
fn held(dialect: &str) -> Held {
    let rig = Rig::ews(|d| {
        if dialect == "grommunio" {
            d.grommunio = Grommunio { trash_move_fails: false, ..Grommunio::all() };
        }
    });
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let at = now() + HOUR;
    queue(&store, &rig.acc, 7, at);
    let mut w = connected(&rig, &store, &pool);
    w.flush_outbox();
    assert_eq!(rig.held(), [at], "{dialect}");
    said(&pool);
    Held { rig, store, pool, w, at }
}

impl Held {
    fn data(&self) -> std::sync::MutexGuard<'_, fake_ews::Data> {
        match &self.rig.fake {
            Fake::Ews(s) => s.data.lock().unwrap(),
            Fake::Graph(_) => panic!("an Exchange rig"),
        }
    }

    fn told(&self) -> Vec<String> {
        said(&self.pool).into_iter().filter_map(|e| if let Event::Notice { message, .. } = e { Some(message) } else { None }).collect()
    }

    /// Its time come, how many went.
    fn went(&mut self) -> usize {
        self.rig.clock(self.at + 1);
        assert!(self.w.relist());
        self.w.flush_outbox();
        self.rig.sent()
    }

    /// The server's MAPI answers nothing the next `times`: busy, or the connection cut (a request
    /// cut off is sent once more on a new one).
    fn stalls(&self, how: &str, times: usize) {
        let script = &mut self.data().mapi.script;
        match how {
            "busy" => script.status = Some((503, times)),
            "cut" => script.cut = 2 * times,
            // The session opens, then the server lets go of it: at once, or (the mailbox opened, the
            // message found) as it's asked not to send it.
            _ => {
                script.code = Some(("Execute", 10, false));
                script.code_after = if how == "session gone" { 0 } else { 2 };
            }
        }
    }

    /// It answers again.
    fn answers(&self) {
        let script = &mut self.data().mapi.script;
        (script.status, script.cut, script.code, script.code_after) = (None, 0, None, 0);
    }

    /// A minute later, what's to be asked again is.
    fn a_minute_later(&mut self) {
        self.w.mapi.a_minute_later();
        self.w.asks_again.at_once();
        self.w.soon.iter_mut().for_each(|(at, _)| *at = Instant::now());
        self.w.sync_soon_due();
    }

    fn there(&self) -> usize {
        self.rig.in_folder("outbox").len()
    }

    /// The user's change to the server's Outbox, made from Quatrelle's copy of it.
    fn change(&mut self, op: impl Fn(Vec<MessageKey>, &dyn Fn(FolderRole) -> String) -> Op) {
        self.ask_change(op);
        assert!(self.rig.in_folder("outbox").is_empty(), "left in the server's Outbox");
    }

    /// The same, wherever it leaves the message.
    fn ask_change(&mut self, op: impl Fn(Vec<MessageKey>, &dyn Fn(FolderRole) -> String) -> Op) {
        let folders = self.store.load_folders("a1").unwrap();
        let path = |role: FolderRole| folders.iter().find(|f| f.role == role).unwrap().path.clone();
        self.w.sync_one(&path(FolderRole::Outbox));
        let keys: Vec<MessageKey> = self.store.load_folder("a1", &path(FolderRole::Outbox)).unwrap().messages.iter().map(|m| m.key.clone()).collect();
        assert_eq!(keys.len(), 1);
        let op = op(keys, &path);
        self.store.apply_op("a1", &op).unwrap();
        self.store.add_op("a1", op).unwrap();
        self.w.replay();
    }
}

/// Deleted from Quatrelle's Outbox, or from the server's (deleted, for good, moved, the folder
/// emptied): called off, once, and it never goes. Nothing is said.
#[test]
fn called_off_it_never_goes() {
    for dialect in ["Exchange", "grommunio"] {
        for how in ["recalled", "deleted", "for good", "moved", "emptied"] {
            let mut h = held(dialect);
            match how {
                "recalled" => {
                    h.store.outbox_recall("a1", 7).unwrap();
                    h.w.flush_outbox();
                }
                "deleted" => h.change(|keys, path| Op::Move { keys, to: path(FolderRole::Trash) }),
                "for good" => h.change(|keys, _| Op::Expunge { keys, tidy: false }),
                "moved" => h.change(|keys, path| Op::Move { keys, to: path(FolderRole::Drafts) }),
                _ => h.change(|_, path| Op::EmptyFolder { path: path(FolderRole::Outbox) }),
            }
            let asked = {
                let d = h.data();
                (d.mapi.aborted.len(), d.mapi.wrongs.clone())
            };
            assert_eq!(asked, (1, Vec::new()), "{dialect}, {how}");
            assert_eq!(h.went(), 0, "{dialect}, {how}");
            assert_eq!(h.told(), Vec::<String>::new(), "{dialect}, {how}");
        }
    }
}

/// Refused (or nothing left of the server's MAPI to ask): taken out of there all the same, and
/// said, for it may go; asked for now, it isn't sent from here, or it would go twice.
#[test]
fn not_called_off_it_is_taken_out_and_said() {
    for script in ["refused", "gone"] {
        let refuse = |h: &Held| {
            let mut d = h.data();
            if script == "refused" { d.mapi.script.refused = Some((0x34, UNABLE)) } else { d.mapi.script.missing = true }
        };
        let mut h = held("Exchange");
        refuse(&h);
        h.store.outbox_recall("a1", 7).unwrap();
        h.w.flush_outbox();
        assert!(h.rig.in_folder("outbox").is_empty(), "{script}: left there");
        h.w.flush_outbox();
        assert_eq!(h.told(), [MAY_STILL_GO], "{script}");
        assert_eq!(h.went(), 1, "{script}: the fake sends what's only deleted");

        let mut h = held("Exchange");
        refuse(&h);
        h.change(|keys, path| Op::Move { keys, to: path(FolderRole::Trash) });
        assert_eq!(h.told(), [MAY_STILL_GO], "{script}");

        let mut h = held("Exchange");
        refuse(&h);
        h.store.outbox_ask_again("a1", 7, |i| i.not_before = 0).unwrap().unwrap();
        h.w.flush_outbox();
        let kept = h.store.outbox("a1");
        assert!(kept.len() == 1 && kept[0].error.as_deref().is_some_and(|e| e.contains(NOT_CALLED_OFF)), "{script}: {kept:?}");
        assert_eq!((h.rig.sent(), h.went()), (0, 1), "{script}: once");
    }
}

const HOW: [&str; 4] = ["busy", "cut", "session gone", "session gone as it's asked"];

/// What's said, as the tests compare it.
fn says(what: &[&str]) -> Vec<String> {
    what.iter().map(|s| s.to_string()).collect()
}

/// The server's MAPI not answering as a message is taken back: the message stays where it is, the
/// user is told, and it's called off a minute later, which is told too. It never goes.
#[test]
fn not_answered_it_is_asked_again() {
    for dialect in ["Exchange", "grommunio"] {
        for how in HOW {
            let mut h = held(dialect);
            h.stalls(how, 1);
            h.store.outbox_recall("a1", 7).unwrap();
            h.w.flush_outbox();
            assert_eq!((h.there(), h.told()), (1, says(&[NOT_BACK_YET])), "{dialect}, {how}");
            // Not at every look meanwhile, only once it's time.
            h.answers();
            let hits = h.data().mapi.hits;
            h.w.sync_soon_due();
            h.w.flush_outbox();
            assert_eq!((h.there(), h.data().mapi.hits), (1, hits), "{dialect}, {how}: asked at once");
            h.a_minute_later();
            assert_eq!((h.there(), h.data().mapi.aborted.len()), (0, 1), "{dialect}, {how}");
            assert_eq!((h.went(), h.told()), (0, says(&[BACK_NOW])), "{dialect}, {how}");
        }
    }
}

/// During a full sync, which reads what's to be read soon only once it's done: still not answered,
/// it's asked again a minute later, not between every two folders.
#[test]
fn a_full_sync_doesn_t_ask_without_end() {
    let mut h = held("Exchange");
    h.stalls("busy", 1000);
    h.store.outbox_recall("a1", 7).unwrap();
    h.w.flush_outbox();
    h.w.mapi.a_minute_later();
    h.w.asks_again.at_once();
    h.w.soon.iter_mut().for_each(|(at, _)| *at = Instant::now());
    let before = h.data().mapi.hits;
    h.w.ask_again_when_due();
    let hits = h.data().mapi.hits;
    assert!(hits > before && h.w.asks_again.is_waiting(), "asked again, then not for a while");
    h.w.ask_again_when_due();
    assert_eq!((h.there(), h.data().mapi.hits), (1, hits));
}

/// The third time in a row, it's taken out all the same and said, as when refused.
#[test]
fn never_answered_it_is_taken_out_at_the_third_try() {
    for how in HOW {
        let mut h = held("Exchange");
        h.stalls(how, 1000);
        h.store.outbox_recall("a1", 7).unwrap();
        h.w.flush_outbox();
        h.a_minute_later();
        assert_eq!((h.there(), h.told()), (1, says(&[NOT_BACK_YET])), "{how}");
        h.a_minute_later();
        assert_eq!((h.there(), h.told()), (0, says(&[MAY_STILL_GO])), "{how}");
        assert!(h.w.held_there.is_empty(), "{how}: asked for without end");
    }
}

/// About to go, it isn't left there for the server to be asked again; nor is one another program
/// gave the server, which says when it goes, or doesn't.
#[test]
fn about_to_go_it_is_taken_out_at_once() {
    let mut h = held("Exchange");
    h.stalls("busy", 1000);
    h.w.held_there[0].at = now() + 100;
    h.store.outbox_recall("a1", 7).unwrap();
    h.w.flush_outbox();
    assert_eq!((h.there(), h.told()), (0, says(&[MAY_STILL_GO])));

    for (goes, there) in [(Some(100), 0), (None, 0), (Some(HOUR), 1)] {
        let mut h = held("Exchange");
        h.stalls("busy", 1000);
        h.w.held_there.clear();
        {
            let given = &mut h.data().deferred.given;
            let id = given[0].0.clone();
            given.clear();
            given.extend(goes.map(|secs| (id, crate::exchange::delayed::utc(now() + secs))));
        }
        h.ask_change(|keys, path| Op::Move { keys, to: path(FolderRole::Trash) });
        assert_eq!((h.there(), h.told()), (there, says(&[if there == 0 { MAY_STILL_GO } else { NOT_BACK_YET }])), "{goes:?}");
    }
}

/// Asked for now meanwhile: it goes a minute later, once.
#[test]
fn not_answered_what_is_asked_for_now_goes_a_minute_later() {
    for how in HOW {
        let mut h = held("Exchange");
        h.stalls(how, 1);
        h.store.outbox_ask_again("a1", 7, |i| i.not_before = 0).unwrap().unwrap();
        h.w.flush_outbox();
        assert_eq!((h.there(), h.rig.sent(), h.store.outbox("a1").len()), (1, 0, 1), "{how}");
        h.answers();
        h.a_minute_later();
        assert_eq!((h.there(), h.rig.sent(), h.store.outbox("a1").len()), (0, 1, 0), "{how}");
        assert_eq!(h.went(), 1, "{how}: twice");
    }
}

/// A change that takes it out of the server's Outbox waits the same way; the third time in a row,
/// it's made.
#[test]
fn not_answered_a_change_waits() {
    for how in HOW {
        for answers in [true, false] {
            let mut h = held("Exchange");
            h.stalls(how, 1000);
            h.ask_change(|keys, path| Op::Move { keys, to: path(FolderRole::Trash) });
            assert_eq!((h.there(), h.told()), (1, says(&[NOT_BACK_YET])), "{how}");
            if answers {
                h.answers();
            }
            h.a_minute_later();
            if answers {
                assert_eq!((h.there(), h.data().mapi.aborted.len()), (0, 1), "{how}");
                assert_eq!((h.went(), h.told()), (0, says(&[BACK_NOW])), "{how}");
                continue;
            }
            assert_eq!((h.there(), h.told()), (1, Vec::new()), "{how}: said again");
            h.a_minute_later();
            assert_eq!((h.there(), h.told()), (0, says(&[MAY_STILL_GO])), "{how}");
            assert!(h.store.first_op("a1").unwrap().is_none(), "{how}: the change waits without end");
        }
    }
}

/// Undone meanwhile, nothing waits any more, and the next one that does is told.
#[test]
fn a_change_undone_meanwhile_is_forgotten() {
    let mut h = held("Exchange");
    h.stalls("busy", 1000);
    h.ask_change(|keys, path| Op::Move { keys, to: path(FolderRole::Trash) });
    let op = h.store.first_op("a1").unwrap().unwrap();
    h.store.remove_op("a1", &op).unwrap();
    h.a_minute_later();
    assert_eq!((h.there(), h.told()), (1, says(&[NOT_BACK_YET])));
    assert!(!h.w.asks_again.change && !h.w.asks_again.said);
}

/// Two messages at once: the server's silence is waited for once a round, and both are taken back
/// once it answers.
#[test]
fn two_messages_are_one_try() {
    // How many requests a try is, the sign-in's included.
    let mut one = held("Exchange");
    one.stalls("busy", 1000);
    let before = one.data().mapi.hits;
    one.store.outbox_recall("a1", 7).unwrap();
    one.w.flush_outbox();
    let a_try = one.data().mapi.hits - before;
    assert!(a_try > 0);

    let mut h = held("Exchange");
    queue(&h.store, &h.rig.acc, 8, h.at);
    h.w.flush_outbox();
    assert_eq!(h.there(), 2);
    said(&h.pool);
    h.stalls("busy", 1000);
    let before = h.data().mapi.hits;
    for id in [7, 8] {
        h.store.outbox_recall("a1", id).unwrap();
    }
    h.w.flush_outbox();
    assert_eq!((h.there(), h.told(), h.data().mapi.hits - before), (2, says(&[NOT_BACK_YET, NOT_BACK_YET]), a_try));
    h.a_minute_later();
    assert_eq!((h.there(), h.told(), h.data().mapi.hits - before), (2, Vec::new(), 2 * a_try));
    // Answered at the last try, for both.
    h.answers();
    h.a_minute_later();
    assert_eq!((h.there(), h.told()), (0, says(&[BACK_NOW, BACK_NOW])));
    assert_eq!(h.went(), 0);
}
