// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The source's half of a transfer: messages read a step at a time and set aside on this computer.

use super::*;
use quatrelle_model::job::transfer::{Halt, TRANSFER_MAX_BYTES, TRANSFER_TOO_BIG, TransferState};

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
