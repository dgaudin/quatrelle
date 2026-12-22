// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Numbers an earlier version gave: what the server doesn't say of them, what's confirmed and kept
//! so, the sources downloaded under them, and that version run again in between.

use super::*;

impl Rig {
    /// The server says nothing sure of any message for now: it leaves them out of its answers
    /// (`how` 0), or is busy. `false`: it answers again.
    fn says_nothing(&self, how: usize, on: bool) {
        match &self.fake {
            Fake::Ews(s) => {
                let mut d = s.data.lock().unwrap();
                let code = ["", "ErrorServerBusy", "ErrorInternalServerError"][how];
                d.unsaid = if on { d.items.iter().map(|i| (i.id.clone(), code)).collect() } else { Vec::new() };
            }
            Fake::Graph(s) => {
                let mut d = s.data.lock().unwrap();
                d.unsaid = if on { d.messages.iter().map(|m| (m.id.clone(), [0, 429, 503][how])).collect() } else { Vec::new() };
            }
            Fake::Jmap(s) => {
                let mut d = s.data.lock().unwrap();
                d.unsaid = if on { d.emails.iter().map(|e| e.id.clone()).collect() } else { Vec::new() };
            }
        }
    }
}

/// A server that can't say, for now, what a message numbered before is (busy, or an answer that
/// leaves it out): nothing is done with it, the change waits and is tried again. Once it says, the
/// change to another message than the one shown is refused, the change to the right one made. One
/// it says is gone holds nothing up.
#[test]
fn a_message_the_server_says_nothing_of_is_left_alone_and_tried_again() {
    for (kind, hows) in [("ews", 3), ("graph", 3), ("jmap", 1)] {
        for how in 0..hows {
            let mut rig = Rig::new(kind);
            rig.deliver(4);
            rig.full_sync(&mut rig.start(0));
            rig.damage("Note 1", "Note 2");
            let mut w = rig.start(0);
            // The right one first: when one is found wrong, those around it are confirmed too.
            for (note, made) in [("Note 3", true), ("Note 1", false)] {
                let before = rig.places();
                let what = format!("{kind}, {how}, {note}");
                rig.says_nothing(how, true);
                rig.change(Op::Move { keys: vec![rig.listed(note).key], to: "Plans".into() });
                rig.pool.poll();
                w.replay();
                assert_eq!(rig.places(), before, "{what}: moved, whatever message it is");
                assert_eq!(rig.store.load_ops("a1").unwrap().len(), 1, "{what}: no longer waiting");
                let said = rig.pool.poll();
                assert!(!said.iter().any(|e| matches!(e, Event::OpFailed { .. })), "{what}: taken for refused: {said:?}");
                rig.says_nothing(how, false);
                if w.conn.is_none() {
                    w.connect().unwrap();
                }
                w.replay();
                assert_eq!(rig.store.load_ops("a1").unwrap().len(), 0, "{what}: still waiting");
                assert_eq!(rig.places()[note], if made { "Plans" } else { "Inbox" }, "{what}");
                assert_eq!(rig.places()["Note 2"], "Inbox", "{what}");
            }
            // Gone from the server, and it says so: nothing to wait for.
            let key = rig.listed("Note 4").key;
            match &rig.fake {
                Fake::Ews(s) => s.data.lock().unwrap().items.retain(|i| subject_of(&i.raw) != "Note 4"),
                Fake::Graph(s) => s.data.lock().unwrap().messages.retain(|m| subject_of(&m.raw) != "Note 4"),
                Fake::Jmap(s) => {
                    let id = w.jstate.id(key.uid).unwrap();
                    s.data.lock().unwrap().emails.retain(|e| e.id != id);
                }
            }
            rig.change(Op::Expunge { keys: vec![key], tidy: false });
            w.replay();
            assert_eq!(rig.store.load_ops("a1").unwrap().len(), 0, "{kind}, {how}: a message gone holds the changes up");
        }
    }
}

impl Rig {
    /// The numbering written by the version before numbers were set aside, run again since: it
    /// keeps the fields it knows. Two of the Inbox's numbers stand for each other's message.
    fn earlier_version_ran(&self, a: &str, b: &str) {
        let set_aside = self.store.account_file("a1", "numbers.json").unwrap().unwrap();
        self.damage(a, b);
        self.store.write_account_files("a1", &[("numbers.json".into(), set_aside)]).unwrap();
        let raw = self.store.account_file("a1", "jmap.json").unwrap().unwrap();
        let mut kept: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        kept.as_object_mut().unwrap().remove("counted");
        self.store.write_account_files("a1", &[("jmap.json".into(), serde_json::to_vec(&kept).unwrap())]).unwrap();
    }

    /// What the account does while nothing is asked, till there's nothing left to do.
    fn idle(&self, w: &mut Worker) {
        w.opts.full = true;
        w.ahead = std::iter::once("INBOX").chain(OTHERS).map(str::to_string).collect();
        for _ in 0..500 {
            if !w.recheck_step() {
                if w.ahead.is_empty() {
                    return;
                }
                w.ahead_step();
            }
        }
        panic!("never done");
    }

    /// The messages listed with no source here.
    fn without_source(&self, w: &Worker) -> usize {
        let of = |f: &Folder| self.store.load_folder("a1", &f.path).unwrap().messages.iter().filter(|m| !self.store.has_body(&m.key)).count();
        w.folders.iter().map(of).sum()
    }
}

/// Once the server said a message numbered before is the one listed, it isn't asked again, at
/// the next starts either: a change to it is made while the server says nothing of any message.
#[test]
fn a_message_confirmed_once_is_not_asked_again_at_the_next_start() {
    for kind in ["ews", "graph", "jmap"] {
        let mut rig = Rig::new(kind);
        rig.deliver(4);
        rig.full_sync(&mut rig.start(0));
        rig.damage("Note 1", "Note 2");
        let key = rig.listed("Note 3").key;
        let seen = |seen| Op::SetFlag { keys: vec![key.clone()], flag: quatrelle_model::Flag::Seen, on: seen, all: false };
        let mut w = rig.start(0);
        rig.change(seen(true));
        w.replay();
        assert_eq!(rig.store.load_ops("a1").unwrap().len(), 0, "{kind}");
        drop(w);
        let mut w = rig.start(0);
        rig.says_nothing(0, true);
        rig.change(seen(false));
        w.replay();
        assert_eq!(rig.store.load_ops("a1").unwrap().len(), 0, "{kind}: asked again");
        // One never confirmed still is.
        rig.change(Op::Expunge { keys: vec![rig.listed("Note 1").key], tidy: false });
        w.replay();
        assert_eq!(rig.store.load_ops("a1").unwrap().len(), 1, "{kind}: not asked");
        assert!(rig.places().contains_key("Note 2"), "{kind}: another message deleted");
    }
}

/// The source of another message never comes under a number given before, neither with the
/// folder's sync nor as mail is downloaded whole; and one kept so already is replaced.
#[test]
fn another_messages_source_never_comes_ahead_under_an_old_number() {
    for kind in ["ews", "graph", "jmap"] {
        for kept in [false, true] {
            let what = format!("{kind}, sources there already: {kept}");
            let mut rig = Rig::new(kind);
            rig.deliver(4);
            let mut w = rig.start(0);
            rig.full_sync(&mut w);
            rig.idle(&mut w);
            assert_eq!(rig.without_source(&w), 0, "{what}");
            drop(w);
            let (three, four) = (rig.listed("Note 3").key, rig.listed("Note 4").key);
            if kept {
                rig.store.write_body(&three, &mail(4)).unwrap();
                rig.store.write_body(&four, &mail(3)).unwrap();
            } else {
                rig.store.remove_body(&three);
                rig.store.remove_body(&four);
            }
            rig.damage("Note 3", "Note 4");
            rig.deliver(1);
            let mut w = rig.start(0);
            w.relist();
            w.sync_one("INBOX");
            if !kept {
                assert_eq!(rig.wrong_sources(&w), Vec::<String>::new(), "{what}: with the folder's sync");
            }
            rig.idle(&mut w);
            assert_eq!(rig.wrong_sources(&w), Vec::<String>::new(), "{what}: downloaded ahead");
            rig.full_sync(&mut w);
            rig.idle(&mut w);
            assert_eq!(rig.wrong(&w), (Vec::new(), rig.sent as usize), "{what}: repaired");
            assert_eq!(rig.without_source(&w), 0, "{what}: all there in the end");
        }
    }
}

/// The version before numbers were set aside, run again after this one: what it numbered is
/// checked as what it had numbered before.
#[test]
fn numbers_given_by_an_earlier_version_run_again_are_checked() {
    for kind in ["ews", "graph", "jmap"] {
        let mut rig = Rig::new(kind);
        rig.deliver(2);
        rig.full_sync(&mut rig.start(0));
        rig.full_sync(&mut rig.start(0));
        let before = rig.places();
        rig.earlier_version_ran("Note 1", "Note 2");
        let mut w = rig.start(0);
        rig.change(Op::Expunge { keys: vec![rig.listed("Note 1").key], tidy: false });
        w.replay();
        assert_eq!(rig.places(), before, "{kind}: another message deleted");
        rig.full_sync(&mut w);
        assert_eq!(rig.wrong(&w), (Vec::new(), rig.sent as usize), "{kind}: repaired");
    }
}

/// A bug met in a search of the server costs the search only: the account's numbering stays as
/// it was, and mail that comes after is numbered past it.
#[test]
fn a_panic_in_a_search_leaves_the_numbering_as_it_was() {
    let mut rig = Rig::new("ews");
    rig.deliver(3);
    let mut w = rig.start(0);
    rig.full_sync(&mut w);
    let known = w.jstate.len();
    let search = std::panic::AssertUnwindSafe(|| w.search(fake_ews::PANICS.into(), Some("INBOX".into())));
    assert!(std::panic::catch_unwind(search).is_err(), "it does panic");
    w.after_panic(&mut Default::default());
    assert_eq!(w.jstate.len(), known);
    rig.deliver(2);
    w.connect().unwrap();
    rig.full_sync(&mut w);
    assert_eq!(rig.wrong(&w), (Vec::new(), rig.sent as usize));
}
