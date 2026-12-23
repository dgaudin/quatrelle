// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Transfers from the gesture to the last original deleted, the session and the network layer
//! playing together: what one lot's lost answer does to another lot going to the same folder.

use super::*;
use quatrelle_engine::Session;
use quatrelle_model::dates::Clock;
use quatrelle_model::job::transfer::{Halt, TransferState};

/// The window's side of a run: its session, the pool, and the deposits it asked for and that the
/// test holds back.
pub(super) struct Played {
    pub(super) session: Session,
    pool: crate::worker::Pool,
    pub(super) held: Vec<Job>,
    pub(super) hold: bool,
}

impl Played {
    pub(super) fn open(store: &Store, peers: &[&Peer]) -> Played {
        // An account on this computer lists its folders itself.
        for p in peers.iter().filter(|p| p.kind == Kind::Local) {
            let folder = |path: &str, role| quatrelle_model::Folder { path: path.into(), role, selectable: true, ..Default::default() };
            store.save_folders(&p.id, &[folder("INBOX", FolderRole::Inbox), folder("Work", FolderRole::default())]).unwrap();
        }
        Played::of(online(store, peers), store)
    }

    /// The newest `window` messages of each folder kept here.
    pub(super) fn open_within(store: &Store, peers: &[&Peer], window: usize) -> Played {
        Played::of(online_within(store, peers, window), store)
    }

    fn of(pool: crate::worker::Pool, store: &Store) -> Played {
        let mut session = Session::open(Some(store.clone()), Clock::new(quatrelle_jmap::utc_date(CAME).unwrap(), 0));
        session.take_jobs();
        Played { session, pool, held: Vec::new(), hold: false }
    }

    /// Everything in the Inbox of `account` moved to Work of `a2`.
    fn move_all(&mut self, account: &str) {
        self.send_all(account, "mail.move");
    }

    pub(super) fn send_all(&mut self, account: &str, command: &str) {
        self.session.run("folder.open", &serde_json::json!({"account": account, "folder": "INBOX"})).unwrap();
        self.session.run("list.selectAll", &serde_json::json!({})).unwrap();
        self.session.run(command, &serde_json::json!({"account": "a2", "folder": "Work"})).unwrap();
    }

    /// What the session asks for handed to the pool, the deposits kept back while told to.
    fn hand_over(&mut self) {
        let mut jobs = std::mem::take(&mut self.held);
        jobs.extend(self.session.take_jobs());
        for job in jobs {
            if self.hold && matches!(&job, Job::Transfer { job: transfer::Job::File { .. } }) {
                self.held.push(job);
            } else {
                self.pool.submit(job);
            }
        }
    }

    /// Both sides at work until `done` says so of what just happened (none: nothing did).
    pub(super) fn until(&mut self, what: &str, mut done: impl FnMut(&mut Played, Option<&Event>) -> bool) {
        let end = Instant::now() + Duration::from_secs(40);
        while Instant::now() < end {
            self.hand_over();
            let event = self.pool.wait(Duration::from_millis(50));
            if let Some(e) = event.clone() {
                self.session.apply(e);
            }
            if done(self, event.as_ref()) {
                return;
            }
        }
        panic!("timed out waiting for {what}: {:?}", self.session.notices);
    }
}

fn lots(store: &Store) -> Vec<transfer::TransferLot> {
    ["a1", "a3"].iter().flat_map(|a| store.transfer_lots(a).unwrap().0).collect()
}

/// The next message filed in `p` is lost before its server has it, and the server gone with it.
fn lose_next(p: &Peer) {
    match &p.server {
        Server::Ews(s) => s.data.lock().unwrap().between.creates_lost = 1,
        Server::Graph(s) => s.data.lock().unwrap().files_lost = 1,
        _ => panic!("EWS or Graph"),
    }
}

fn back_up(p: &Peer) {
    match &p.server {
        Server::Ews(s) => s.data.lock().unwrap().between.down = false,
        Server::Graph(s) => s.data.lock().unwrap().down = false,
        _ => panic!("EWS or Graph"),
    }
}

/// The same message received at two addresses (one through a list), each moved to one folder:
/// the first is handed over, lost before the server has it, and nothing can be looked for. Once
/// the server is back, `restart` or not, both copies are there before both originals are gone.
fn two_lots_one_message_id(kind: Kind, restart: bool) {
    let what = format!("{kind:?}, restarted: {restart}");
    let store = store(&format!("transfer-two-lots-{kind:?}-{restart}"));
    let (one, three, to) = (Peer::new(Kind::Imap, "a1"), Peer::new(Kind::Imap, "a3"), Peer::new(kind, "a2"));
    one.deliver(&store, "INBOX", &mail("direct", "same"), false);
    three.deliver(&store, "INBOX", &mail("from the list", "same"), false);
    let peers = [&one, &three, &to];
    let mut p = Played::open(&store, &peers);
    p.hold = true;
    p.move_all("a1");
    p.move_all("a3");
    p.until("both set aside", |p, _| {
        let all = lots(&store);
        !p.held.is_empty() && all.len() == 2 && all.iter().all(|l| l.entries.iter().all(|e| e.state == TransferState::Staged))
    });
    assert_eq!(p.held.len(), 1, "{what}: one deposit at a time");
    lose_next(&to);
    let first = p.held.remove(0);
    p.pool.submit(first);
    let mut said = Vec::new();
    p.until("the first's answer lost", |_, e| {
        said.extend(e.cloned());
        matches!(e, Some(Event::Transfer { event: transfer::Event::Filed { halt: Some(Halt::Wait { .. }), .. } }))
    });
    // Whichever of the two was read first.
    let sending = lots(&store).iter().filter(|l| matches!(l.entries[0].state, TransferState::Sending { .. })).count();
    assert_eq!(sending, 1, "{what}: {said:?}");
    assert!(to.held(&store, "Work").is_empty(), "{what}: never got there");
    back_up(&to);
    if restart {
        drop(p);
        p = Played::open(&store, &peers);
        p.session.follow_transfers();
    }
    p.hold = false;
    p.until("both moved", |_, _| lots(&store).is_empty());
    eventually(&format!("{what}: both originals gone"), || one.held(&store, "INBOX").is_empty() && three.held(&store, "INBOX").is_empty());
    assert_eq!(subjects(&to.held(&store, "Work")), ["direct", "from the list"], "{what}: two originals, two copies");
    drop(p);
    let _ = std::fs::remove_dir_all(store.root());
}

#[test]
fn a_copy_from_another_lot_is_never_taken_for_the_one_lost_on_exchange() {
    two_lots_one_message_id(Kind::Ews, false);
    two_lots_one_message_id(Kind::Ews, true);
}

#[test]
fn a_copy_from_another_lot_is_never_taken_for_the_one_lost_on_graph() {
    two_lots_one_message_id(Kind::Graph, false);
    two_lots_one_message_id(Kind::Graph, true);
}
