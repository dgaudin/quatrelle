// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The user's last word on a message being handed to the server (Delay Delivery): deleted, it
//! never goes; taken back to be changed, only the changed one does; asked for now, it goes now,
//! once. At every moment of the handing over, on Exchange, grommunio and Microsoft 365; and what
//! the server won't give back is said.

use super::*;
use crate::fakes::fake_ews::Grommunio;
use crate::worker::send::held::{BACK_NOW, HELD_THERE, MAY_STILL_GO, NOT_BACK_YET, WENT_ALREADY};

/// What the user does, as the window writes it (`engine`'s `session/outbox.rs`).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Does {
    Delete,
    Change,
    Now,
}
use Does::*;

fn act(store: &Store, does: Does) {
    match does {
        Delete | Change => store.outbox_recall("a1", 7).unwrap(),
        Now => {
            let now = |i: &mut OutboxItem| i.not_before = 0;
            let changed = store.outbox_change("a1", 7, |i| {
                now(i);
                true
            });
            if changed.unwrap().is_none() {
                assert!(store.outbox_ask_again("a1", 7, now).unwrap().is_some(), "it was handed over: it comes back");
            }
        }
    }
}

/// The message as the user changed it: another number, the same Message-ID at worst.
fn changed(store: &Store, acc: &AccountConfig, at: i64) {
    let raw = String::from_utf8(message(acc, 7)).unwrap().replace("Subject: Report 7", "Subject: Corrected");
    let item = OutboxItem {
        id: 8,
        from: acc.email.clone(),
        recipients: vec!["zoe@studio.example".into()],
        queued: now(),
        not_before: at,
        ..Default::default()
    };
    store.outbox_add("a1", &item, raw.as_bytes()).unwrap();
}

fn subjects_sent(rig: &Rig) -> Vec<String> {
    let raws = match &rig.fake {
        Fake::Ews(s) => s.data.lock().unwrap().sent.clone(),
        Fake::Graph(s) => s.data.lock().unwrap().sent.clone(),
    };
    raws.iter().map(|r| quatrelle_mime::parse(r).unwrap().subject).collect()
}

fn notices(pool: &Pool) -> Vec<String> {
    said(pool).into_iter().filter_map(|e| if let Event::Notice { message, .. } = e { Some(message) } else { None }).collect()
}

pub(super) fn exchange(dialect: &str) -> Rig {
    Rig::ews(|d| {
        if dialect == "grommunio" {
            d.grommunio = Grommunio::all();
        }
    })
}

/// The message handed over, `does` done at `moment`, then the round the window asks for with it.
/// `moment`: a request of the submission, or `None`, just after the worker was done with it.
fn check(what: &str, rig: &Rig, does: Does, moment: Option<&'static str>) {
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let at = now() + HOUR;
    queue(&store, &rig.acc, 7, at);
    let mut w = connected(rig, &store, &pool);
    let done = Arc::new(AtomicBool::new(false));
    if let Some(moment) = moment {
        let (store, done) = (store.clone(), done.clone());
        let act = Box::new(move || {
            act(&store, does);
            done.store(true, Ordering::SeqCst);
        });
        match &rig.fake {
            Fake::Ews(s) => s.data.lock().unwrap().mapi.on = Some((moment, act)),
            Fake::Graph(s) => s.data.lock().unwrap().deferred.on_send = Some(act),
        }
    }
    w.flush_outbox();
    assert_eq!(done.load(Ordering::SeqCst), moment.is_some(), "{what}: the moment never came");
    if moment.is_none() {
        act(&store, does);
    }
    if does == Change {
        changed(&store, &rig.acc, at);
    }
    w.flush_outbox();
    match does {
        Delete => assert!(rig.in_folder("outbox").is_empty(), "{what}: left on the server"),
        Change => {
            let there: Vec<String> = rig.in_folder("outbox").iter().map(|r| quatrelle_mime::parse(r).unwrap().subject).collect();
            assert_eq!((there, rig.sent()), (vec!["Corrected".to_string()], 0), "{what}");
        }
        Now => assert_eq!(subjects_sent(rig), ["Report 7"], "{what}: not sent now"),
    }
    assert!(store.outbox("a1").is_empty(), "{what}: left here: {:?}", store.outbox("a1"));
    rig.clock(at + 1);
    assert!(w.relist());
    w.flush_outbox();
    let expected: &[&str] = match does {
        Delete => &[],
        Change => &["Corrected"],
        Now => &["Report 7"],
    };
    assert_eq!(subjects_sent(rig), expected, "{what}");
    assert!(rig.in_folder("outbox").is_empty(), "{what}: left on the server");
    assert_eq!(notices(&pool), Vec::<String>::new(), "{what}");
}

/// Exchange and grommunio: before the message is made there, between that and its submission, as
/// it's submitted (slowly), as the session closes, and just after.
#[test]
fn the_last_word_wins_at_every_moment() {
    let moments = [Some("Execute FE"), Some("Execute 03"), Some("Execute 0A 0C 32 01"), Some("Disconnect"), None];
    for dialect in ["Exchange", "grommunio"] {
        for does in [Delete, Change, Now] {
            std::thread::scope(|threads| {
                for moment in moments {
                    threads.spawn(move || check(&format!("{dialect}, {does:?} at {moment:?}"), &exchange(dialect), does, moment));
                }
            });
        }
    }
}

/// Before it's made there, or submitted, nothing is.
#[test]
fn a_word_before_the_submission_submits_nothing() {
    for (moment, made) in [("Execute FE", 0), ("Execute 03", 1)] {
        let rig = exchange("Exchange");
        check(moment, &rig, Delete, Some(moment));
        let Fake::Ews(s) = &rig.fake else { panic!("an Exchange rig") };
        let d = s.data.lock().unwrap();
        assert_eq!((d.deferred.times.len(), d.mapi.submitted.len()), (made, 0), "{moment}");
    }
}

/// Microsoft 365: as it's asked to go, and just after.
#[test]
fn the_last_word_wins_on_microsoft_365() {
    for does in [Delete, Change, Now] {
        for moment in [Some("send"), None] {
            check(&format!("graph, {does:?} at {moment:?}"), &Rig::graph(|_| {}), does, moment);
        }
    }
}

/// Asked for now as the server refuses to keep it: what's written of that refusal doesn't put its
/// time back, and it goes now.
#[test]
fn now_goes_before_a_refusal() {
    for dialect in ["Exchange", "grommunio"] {
        let rig = exchange(dialect);
        ews(&rig).mapi.script.refused = Some((0x32, 0x8004_0102));
        check(dialect, &rig, Now, Some("Execute 0A 0C 32 01"));
    }
}

/// Handed over, then `does` done, the server scripted by `script` meanwhile.
fn after(does: Does, script: impl FnOnce(&Rig, i64)) -> (Rig, Store, Pool, Worker, i64) {
    let rig = exchange("Exchange");
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let at = now() + HOUR;
    queue(&store, &rig.acc, 7, at);
    let mut w = connected(&rig, &store, &pool);
    w.flush_outbox();
    assert_eq!(rig.held(), [at]);
    said(&pool);
    act(&store, does);
    script(&rig, at);
    w.flush_outbox();
    (rig, store, pool, w, at)
}

fn ews(rig: &Rig) -> std::sync::MutexGuard<'_, fake_ews::Data> {
    match &rig.fake {
        Fake::Ews(s) => s.data.lock().unwrap(),
        Fake::Graph(_) => panic!("an Exchange rig"),
    }
}

/// The server won't let go of what it holds, nor call it off.
fn keeps(rig: &Rig) {
    let mut d = ews(rig);
    d.mapi.script.refused = Some((0x34, 0x8004_0114));
    d.undeletable = d.deferred.held.iter().map(|(id, _)| id.clone()).collect();
}

/// The server refuses to let go of it: said, once, and never sent a second time from here.
#[test]
fn what_the_server_keeps_is_said() {
    let (_rig, _store, pool, mut w, _) = after(Delete, |rig, _| keeps(rig));
    w.flush_outbox();
    assert_eq!(notices(&pool), [MAY_STILL_GO]);
    let (rig, store, pool, mut w, at) = after(Now, |rig, _| keeps(rig));
    let kept = store.outbox("a1");
    assert!(kept.len() == 1 && kept[0].error.as_deref().is_some_and(|e| e.starts_with("unconfirmed:") && e.contains(HELD_THERE)), "{kept:?}");
    assert!(said(&pool).iter().any(|e| matches!(e, Event::SendFailed { id: 7, unconfirmed: true, .. })));
    rig.clock(at + 1);
    assert!(w.relist());
    w.flush_outbox();
    assert_eq!(rig.sent(), 1, "sent from here too");
    // Called off, though its copy stays: it goes from here, once.
    let (rig, store, _, mut w, at) = after(Now, |rig, _| {
        keeps(rig);
        ews(rig).mapi.script.refused = None;
    });
    assert!(rig.sent() == 1 && store.outbox("a1").is_empty());
    rig.clock(at + 1);
    assert!(w.relist());
    w.flush_outbox();
    assert_eq!(rig.sent(), 1, "sent from there too");
}

/// It went before the word came: said, and not sent again.
#[test]
fn one_sent_already_is_said() {
    let (rig, _, pool, _, _) = after(Delete, |rig, at| rig.clock(at + 1));
    assert_eq!((rig.sent(), notices(&pool)), (1, vec![WENT_ALREADY.to_string()]));
    let (rig, store, pool, _, _) = after(Now, |rig, at| rig.clock(at + 1));
    assert!(rig.sent() == 1 && store.outbox("a1").is_empty());
    assert!(said(&pool).iter().any(|e| matches!(e, Event::Sent { id: 7, .. })));
}

/// Offline as the word came, or Quatrelle closed: written down, said once, and done at the next
/// connection, which is said too.
#[test]
fn offline_it_is_taken_back_at_the_next_connection() {
    let rig = exchange("Exchange");
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let at = now() + HOUR;
    queue(&store, &rig.acc, 7, at);
    connected(&rig, &store, &pool).flush_outbox();
    said(&pool);
    act(&store, Delete);
    let mut away = worker(rig.offline(), rig.secret, &store, &pool);
    away.flush_outbox();
    away.flush_outbox();
    assert_eq!(notices(&pool), [NOT_BACK_YET]);
    assert_eq!(rig.held(), [at]);
    let mut w = connected(&rig, &store, &pool);
    w.flush_outbox();
    assert!(rig.in_folder("outbox").is_empty());
    assert_eq!(notices(&pool), [BACK_NOW]);
    assert!(w.held_there.is_empty());
}

/// Quatrelle stopped as the server took it, the user's word on disk: done at the next start.
#[test]
fn a_stop_forgets_no_word() {
    for does in [Delete, Now] {
        let rig = exchange("grommunio");
        let store = Store::failing();
        let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
        let at = now() + HOUR;
        queue(&store, &rig.acc, 7, at);
        let mut w = connected(&rig, &store, &pool);
        w.flush_outbox();
        // As it was written down before the server answered.
        w.held_there[0].taken = false;
        w.save_held();
        act(&store, does);
        drop(w);
        connected(&rig, &store, &pool).flush_outbox();
        assert!(rig.in_folder("outbox").is_empty(), "{does:?}");
        assert_eq!(rig.sent(), usize::from(does == Now), "{does:?}");
    }
}
