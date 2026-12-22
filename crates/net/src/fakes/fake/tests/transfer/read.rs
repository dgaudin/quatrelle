// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The source's half of a transfer: messages read a step at a time and set aside on this computer.

use super::*;
use quatrelle_model::job::transfer::{Halt, TRANSFER_MAX_BYTES, TRANSFER_NOT_LISTED, TRANSFER_SOURCE_CHANGED, TRANSFER_TOO_BIG, TransferState};

fn local() -> AccountConfig {
    AccountConfig { id: "a9".into(), name: "a9".into(), ..Default::default() }
}

fn read() -> transfer::Job {
    transfer::Job::Read { account: "a1".into(), lot: 1 }
}

fn count(store: &Store, f: impl Fn(&TransferState) -> bool) -> usize {
    store.transfer_lot("a1", 1).unwrap().unwrap().entries.iter().filter(|e| f(&e.state)).count()
}

fn staged(s: &TransferState) -> bool {
    *s == TransferState::Staged
}

fn waiting(s: &TransferState) -> bool {
    *s == TransferState::Waiting
}

/// Twenty-five messages: a step sets twenty aside, each a file named by its content; the next one
/// the rest.
#[test]
fn a_step_reads_twenty_and_sets_them_aside() {
    let store = store("transfer-read-steps");
    let p = Peer::new(Kind::Imap, "a1");
    for n in 0..25 {
        p.deliver(&store, "INBOX", &mail(&format!("m{n}"), &format!("m{n}")), false);
    }
    let mut pool = online(&store, &[&p]);
    lot_of(&store, "a1", &keys(&store, "a1", "INBOX"), &local(), "Work", false);
    let first = step(&mut pool, read());
    assert!(
        matches!(&first, transfer::Event::Staged { staged, kept, more: true, halt: None, .. } if staged.len() == 20 && kept.is_empty()),
        "{first:?}"
    );
    assert_eq!((count(&store, staged), count(&store, waiting), set_aside(&store, "a1")), (20, 5, 20));
    let second = step(&mut pool, read());
    assert!(matches!(&second, transfer::Event::Staged { staged, more: false, halt: None, .. } if staged.len() == 5), "{second:?}");
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// Whatever the server, what is set aside is the message as it has it, and reading it marks
/// nothing.
#[test]
fn each_source_is_set_aside_as_its_server_has_it() {
    for kind in SERVERS {
        let store = store(&format!("transfer-read-{kind:?}"));
        let p = Peer::new(kind, "a1");
        for s in ["one", "two", "three"] {
            p.deliver(&store, "INBOX", &mail(s, s), false);
        }
        let mut pool = online(&store, &[&p]);
        lot_of(&store, "a1", &keys(&store, "a1", "INBOX"), &local(), "Work", false);
        let first = step(&mut pool, read());
        assert!(matches!(&first, transfer::Event::Staged { staged, more: false, halt: None, .. } if staged.len() == 3), "{kind:?}: {first:?}");
        assert_eq!(set_aside(&store, "a1"), 3, "{kind:?}");
        for e in store.transfer_lot("a1", 1).unwrap().unwrap().entries {
            let raw = store.staged_source("a1", 1, &e.sha256.unwrap()).unwrap().unwrap();
            let subject = quatrelle_mime::parse(&raw).unwrap().subject;
            assert_eq!(raw, mail(&subject, &subject), "{kind:?}: as the server has it");
            assert_eq!(e.message_id, Some(format!("{subject}@studio.example")), "{kind:?}");
        }
        let there = p.held(&store, "INBOX");
        assert!(there.len() == 3 && there.iter().all(|m| !m.seen), "{kind:?}: reading marks nothing");
        drop(pool);
        let _ = std::fs::remove_dir_all(store.root());
    }
}

/// No connection: what the cache keeps is set aside, the rest waits for it.
#[test]
fn an_offline_source_reads_its_cache_and_waits_for_the_rest() {
    let store = store("transfer-read-offline");
    let p = Peer::new(Kind::Imap, "a1");
    for n in 0..30 {
        p.deliver(&store, "INBOX", &mail(&format!("m{n}"), &format!("m{n}")), false);
    }
    drop(online(&store, &[&p]));
    let all = keys(&store, "a1", "INBOX");
    lot_of(&store, "a1", &all, &local(), "Work", false);
    // The last ones: those missing before them don't hold them back.
    for (n, k) in all.iter().enumerate().skip(27) {
        store.write_body(k, &mail(&format!("m{n}"), &format!("m{n}"))).unwrap();
    }
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let said = step(&mut pool, read());
    assert!(
        matches!(&said, transfer::Event::Staged { staged, kept, more: true, halt: Some(Halt::Wait { .. }), .. } if *staged == all[27..] && kept.is_empty()),
        "{said:?}"
    );
    assert_eq!((count(&store, staged), count(&store, waiting)), (3, 27));
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// An account on this computer has nowhere else to look for a message its files don't have.
#[test]
fn a_local_source_without_its_file_stays() {
    let store = store("transfer-read-local");
    let p = Peer::new(Kind::Local, "a1");
    p.deliver(&store, "INBOX", &mail("one", "one"), false);
    p.deliver(&store, "INBOX", &mail("two", "two"), false);
    let mut pool = online(&store, &[&p]);
    let all = keys(&store, "a1", "INBOX");
    store.remove_body(&all[0]);
    lot_of(&store, "a1", &all, &local(), "Work", false);
    let said = step(&mut pool, read());
    assert!(
        matches!(&said, transfer::Event::Staged { staged, kept, more: false, halt: None, .. } if *staged == all[1..] && kept.len() == 1),
        "{said:?}"
    );
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// Said larger than 64 MB by the list: never asked for. Larger than it said: the answer is cut
/// short, that message stays, and the next one is still read.
#[test]
fn a_message_over_64_mb_is_kept_unread() {
    let store = store("transfer-read-huge");
    let p = Peer::new(Kind::Imap, "a1");
    for s in ["one", "two"] {
        p.deliver(&store, "INBOX", &mail(s, s), false);
    }
    let Server::Imap(st, _) = &p.server else { panic!("IMAP") };
    let mut pool = online(&store, &[&p]);
    let all = keys(&store, "a1", "INBOX");
    lot_of(&store, "a1", &all, &local(), "Work", false);
    store.update_transfer_lot("a1", 1, |l| l.entries[0].size = Some(TRANSFER_MAX_BYTES + 1)).unwrap();
    st.lock().unwrap().huge_on = Some("BODY.PEEK[]".into());
    let said = step(&mut pool, read());
    let transfer::Event::Staged { staged, kept, more, halt, .. } = said else { panic!("{said:?}") };
    assert!(staged.is_empty() && !more && halt.is_none(), "{kept:?} {halt:?}");
    assert_eq!(kept[0], (all[0].clone(), TRANSFER_TOO_BIG.to_string()));
    assert!(kept[1].0 == all[1] && kept[1].1.contains("too large"), "{kept:?}");
    assert_eq!(set_aside(&store, "a1"), 0);
    assert_eq!(p.held(&store, "INBOX").len(), 2, "the originals stay");
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// Deleted by another client meanwhile: it stays (wherever it is), with what the server says.
#[test]
fn a_gone_message_is_kept_with_the_servers_reason() {
    let store = store("transfer-read-gone");
    let p = Peer::new(Kind::Imap, "a1");
    for s in ["one", "two"] {
        p.deliver(&store, "INBOX", &mail(s, s), false);
    }
    let Server::Imap(st, _) = &p.server else { panic!("IMAP") };
    let mut pool = online(&store, &[&p]);
    let all = keys(&store, "a1", "INBOX");
    lot_of(&store, "a1", &all, &local(), "Work", false);
    st.lock().unwrap().mailbox("INBOX").unwrap().msgs.remove(0);
    let said = step(&mut pool, read());
    let transfer::Event::Staged { staged, kept, more: false, halt: None, .. } = said else { panic!("{said:?}") };
    assert_eq!(staged, all[1..]);
    assert!(kept.len() == 1 && kept[0].0 == all[0] && kept[0].1.contains("server"), "{kept:?}");
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// The kinds of accounts whose messages are numbered here.
const NUMBERED: [Kind; 3] = [Kind::Jmap, Kind::Ews, Kind::Graph];

/// Two messages of a numbered account listed and downloaded, then `meanwhile` with no connection;
/// numbered, as far as this version can tell, by an earlier one when `old`. Their keys, "Note 3"
/// first, once online again.
fn cached(name: &str, kind: Kind, old: bool, meanwhile: impl FnOnce(&Store, &[MessageKey])) -> (Store, Peer, crate::worker::Pool, Vec<MessageKey>) {
    let store = store(&format!("transfer-read-{name}-{kind:?}"));
    let p = Peer::new(kind, "a1");
    for n in ["3", "19"] {
        p.deliver(&store, "INBOX", &mail(&format!("Note {n}"), n), false);
    }
    drop(online(&store, &[&p]));
    let mut list = store.load_folder("a1", "INBOX").unwrap().messages;
    list.sort_by_key(|m| m.subject != "Note 3");
    let all: Vec<MessageKey> = list.into_iter().map(|m| m.key).collect();
    for (k, n) in all.iter().zip(["3", "19"]) {
        store.write_body(k, &mail(&format!("Note {n}"), n)).unwrap();
    }
    meanwhile(&store, &all);
    if old {
        store.remove_account_doc("a1", "numbers.json").unwrap();
    }
    let pool = online(&store, &[&p]);
    (store, p, pool, all)
}

/// The Message-ID of the one message set aside.
fn set_aside_id(store: &Store) -> Option<String> {
    let e = store.transfer_lot("a1", 1).unwrap().unwrap().entries.remove(0);
    let raw = store.staged_source("a1", 1, &e.sha256?).unwrap()?;
    Some(quatrelle_mime::parse(&raw).unwrap().message_id)
}

/// Downloaded under a number an earlier version gave again: "Note 3" is listed, the source kept
/// under its number is Note 19's. What goes is what the list says, read from its server.
#[test]
fn a_source_kept_for_another_message_never_goes_in_its_place() {
    for kind in NUMBERED {
        let wrong = |store: &Store, all: &[MessageKey]| store.write_body(&all[0], &mail("Note 19", "19")).unwrap();
        let (store, _p, mut pool, all) = cached("wrong-body", kind, true, wrong);
        lot_of(&store, "a1", &all[..1], &local(), "Work", false);
        let said = step(&mut pool, read());
        assert!(matches!(&said, transfer::Event::Staged { staged, .. } if staged.len() == 1), "{kind:?}: {said:?}");
        assert_eq!(set_aside_id(&store).as_deref(), Some("3@studio.example"), "{kind:?}");
        drop(pool);
        // With no connection, it waits for one.
        store.write_body(&all[0], &mail("Note 19", "19")).unwrap();
        store.update_transfer_lot("a1", 1, |l| l.entries.clear()).unwrap();
        lot_of(&store, "a1", &all[..1], &local(), "Work", false);
        let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
        let said = step(&mut pool, read());
        assert!(matches!(&said, transfer::Event::Staged { staged, halt: Some(Halt::Wait { .. }), .. } if staged.is_empty()), "{kind:?}: {said:?}");
        drop(pool);
        let _ = std::fs::remove_dir_all(store.root());
    }
}

/// The number itself is another message's on the server: the source kept is the one listed, but
/// its original would never be deleted. It stays, before a copy is made.
#[test]
fn a_number_given_again_is_checked_though_its_source_is_here() {
    for kind in NUMBERED {
        let swapped = |store: &Store, all: &[MessageKey]| {
            let mut list = store.load_folder("a1", "INBOX").unwrap();
            for m in &mut list.messages {
                m.key = if m.key == all[0] { all[1].clone() } else { all[0].clone() };
            }
            store.save_folder("a1", "INBOX", &list).unwrap();
            store.write_body(&all[1], &mail("Note 3", "3")).unwrap();
            store.write_body(&all[0], &mail("Note 19", "19")).unwrap();
        };
        let (store, _p, mut pool, all) = cached("wrong-number", kind, true, swapped);
        lot_of(&store, "a1", &all[1..], &local(), "Work", false);
        let said = step(&mut pool, read());
        assert!(matches!(&said, transfer::Event::Staged { staged, kept, .. } if staged.is_empty() && kept.len() == 1), "{kind:?}: {said:?}");
        drop(pool);
        let _ = std::fs::remove_dir_all(store.root());
    }
}

/// How many requests a server answered.
fn asked(p: &Peer) -> usize {
    match &p.server {
        Server::Jmap(s) => s.data.lock().unwrap().calls.len(),
        Server::Ews(s) => s.data.lock().unwrap().calls.len(),
        Server::Graph(s) => s.data.lock().unwrap().calls.len(),
        _ => panic!("numbered"),
    }
}

/// [`asked`], once the first sync has asked all it had to: the same for a second (at most a
/// minute; a busy machine's last requests came after a set wait).
fn settled(p: &Peer) -> usize {
    let started = std::time::Instant::now();
    let (mut n, mut since) = (asked(p), std::time::Instant::now());
    while since.elapsed() < Duration::from_secs(1) && started.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(50));
        let now = asked(p);
        if now != n {
            (n, since) = (now, std::time::Instant::now());
        }
    }
    n
}

/// Numbered by this version, or checked already: what is kept here is used, and nothing is asked.
/// The Inbox may be read again by itself meanwhile, at any time on a busy machine: a read that
/// asked something would ask it every time, so one time of five with nothing asked is enough.
#[test]
fn a_source_kept_by_this_version_asks_the_server_nothing() {
    for kind in NUMBERED {
        let nothing_asked = (0..5).any(|_| {
            let (store, p, mut pool, all) = cached("right", kind, false, |_, _| {});
            let before = settled(&p);
            lot_of(&store, "a1", &all, &local(), "Work", false);
            let said = step(&mut pool, read());
            assert!(matches!(&said, transfer::Event::Staged { staged, .. } if staged.len() == 2), "{kind:?}: {said:?}");
            let after = asked(&p);
            drop(pool);
            let _ = std::fs::remove_dir_all(store.root());
            after == before
        });
        assert!(nothing_asked, "{kind:?}");
    }
}

/// The server answers with another message than the one listed: it isn't taken for it.
#[test]
fn another_message_read_from_the_server_stays() {
    for kind in NUMBERED {
        let (store, p, mut pool, all) = cached("server", kind, false, |store, all| store.remove_body(&all[0]));
        lot_of(&store, "a1", &all[..1], &local(), "Work", false);
        let other = mail("Note 40", "40");
        match &p.server {
            Server::Jmap(s) => {
                let mut d = s.data.lock().unwrap();
                d.blobs.values_mut().filter(|raw| **raw == mail("Note 3", "3")).for_each(|raw| *raw = other.clone());
            }
            Server::Ews(s) => s.data.lock().unwrap().items.iter_mut().filter(|i| i.raw == mail("Note 3", "3")).for_each(|i| i.raw = other.clone()),
            Server::Graph(s) => {
                s.data.lock().unwrap().messages.iter_mut().filter(|m| m.raw == mail("Note 3", "3")).for_each(|m| m.raw = other.clone())
            }
            _ => panic!("numbered"),
        }
        let said = step(&mut pool, read());
        assert!(
            matches!(&said, transfer::Event::Staged { staged, kept, .. } if staged.is_empty() && kept[0].1 == TRANSFER_NOT_LISTED),
            "{kind:?}: {said:?}"
        );
        drop(pool);
        let _ = std::fs::remove_dir_all(store.root());
    }
}

/// The account is on another server than when its messages were listed: none is read there, nor
/// from the cache while it's offline.
#[test]
fn a_changed_source_server_reads_nothing() {
    for there in [true, false] {
        let store = store(&format!("transfer-read-source-{there}"));
        let p = Peer::new(Kind::Imap, "a1");
        p.deliver(&store, "INBOX", &mail("Plans", "p1"), false);
        let mut pool = online(&store, &[&p]);
        lot_of(&store, "a1", &keys(&store, "a1", "INBOX"), &local(), "Work", false);
        store.update_transfer_lot("a1", 1, |l| l.source_server = "imap old.example.org:993 me".into()).unwrap();
        if !there {
            store.write_body(&keys(&store, "a1", "INBOX")[0], &mail("Plans", "p1")).unwrap();
            drop(pool);
            pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
        }
        let said = step(&mut pool, read());
        let why = TRANSFER_SOURCE_CHANGED.to_string();
        assert!(
            matches!(&said, transfer::Event::Staged { staged, halt: Some(Halt::Refuse { why: w }), .. } if staged.is_empty() && *w == why),
            "{said:?}"
        );
        assert_eq!(count(&store, |s| *s == TransferState::Kept { why: why.clone() }), 1);
        drop(pool);
        let _ = std::fs::remove_dir_all(store.root());
    }
}
