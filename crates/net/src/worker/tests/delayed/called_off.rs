// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message an Exchange server holds to send at its time, called off (`RopAbortSubmit`) before
//! it's taken out of its Outbox: the fake server, answering as Exchange, sends at its time one
//! that was only deleted. Refused, it's taken out all the same, and the user is told.

use super::*;
use crate::fakes::fake_ews::Grommunio;
use crate::worker::send::held::{MAY_STILL_GO, NOT_CALLED_OFF};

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

    /// The user's change to the server's Outbox, made from Quatrelle's copy of it.
    fn change(&mut self, op: impl Fn(Vec<MessageKey>, &dyn Fn(FolderRole) -> String) -> Op) {
        let folders = self.store.load_folders("a1").unwrap();
        let path = |role: FolderRole| folders.iter().find(|f| f.role == role).unwrap().path.clone();
        self.w.sync_one(&path(FolderRole::Outbox));
        let keys: Vec<MessageKey> = self.store.load_folder("a1", &path(FolderRole::Outbox)).unwrap().messages.iter().map(|m| m.key.clone()).collect();
        assert_eq!(keys.len(), 1);
        let op = op(keys, &path);
        self.store.apply_op("a1", &op).unwrap();
        self.store.add_op("a1", op).unwrap();
        self.w.replay();
        assert!(self.rig.in_folder("outbox").is_empty(), "left in the server's Outbox");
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
