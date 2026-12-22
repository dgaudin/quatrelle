// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
use super::*;
use quatrelle_model::Summary;
use quatrelle_model::job::transfer::TransferLot;

fn mail(n: u32) -> Vec<u8> {
    format!("From: zoe@example.com\r\nMessage-ID: <{n}@example.com>\r\nSubject: {n}\r\n\r\nHello.\r\n").into_bytes()
}

fn key(uid: u32) -> MessageKey {
    MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid }
}

/// A lot of these messages from "a1", in memory.
fn lot(n: u32) -> Store {
    let store = Store::memory();
    let entries = (1..=n).map(|uid| TransferEntry::waiting(&Summary { key: key(uid), size: 100, ..Default::default() })).collect();
    let lot = TransferLot {
        lot: 1,
        source: "a1".into(),
        to_account: "a2".into(),
        to_folder: "Work".into(),
        target_server: "local".into(),
        entries,
        ..Default::default()
    };
    store.add_transfer_lot(&lot).unwrap();
    store
}

fn states(store: &Store) -> Vec<TransferState> {
    store.transfer_lot("a1", 1).unwrap().unwrap().entries.into_iter().map(|e| e.state).collect()
}

fn kept(why: &str) -> TransferState {
    TransferState::Kept { why: why.into() }
}

const ROOM: Around = Around { room: &|_| true, known: &known };

#[test]
fn a_full_disk_keeps_the_rest_of_the_lot() {
    let store = lot(4);
    // Room for the first two only; nothing is read after the third.
    let asked = std::cell::Cell::new(0);
    let room = |n: u64| {
        assert_eq!(n, 2 * u64::try_from(mail(1).len()).unwrap(), "here, and in the target");
        asked.set(asked.get() + 1);
        asked.get() <= 2
    };
    let mut reads = 0;
    let said = read_step(&store, "a1", 1, &Around { room: &room, known: &known }, &mut |k| {
        reads += 1;
        Ok(mail(k.key.uid))
    });
    assert_eq!(states(&store), [TransferState::Staged, TransferState::Staged, kept(TRANSFER_DISK_FULL), kept(TRANSFER_DISK_FULL)]);
    let why = TRANSFER_DISK_FULL.to_string();
    let Event::Staged { staged, kept, more, halt, .. } = said else { panic!("{said:?}") };
    assert_eq!((staged, kept), (vec![key(1), key(2)], vec![(key(3), why.clone()), (key(4), why.clone())]));
    assert_eq!((more, halt, reads), (false, Some(Halt::Refuse { why }), 3));
}

#[test]
fn a_hostile_message_id_is_staged_without_one() {
    let store = lot(4);
    let ids = ["one@example.com\u{1}", &"x".repeat(5000), "", "a\"b\\c@example.com"];
    read_step(&store, "a1", 1, &ROOM, &mut |k| {
        let id = ids[usize::try_from(k.key.uid).unwrap() - 1];
        Ok(format!("From: zoe@example.com\r\nMessage-ID: <{id}>\r\n\r\nHello.\r\n").into_bytes())
    });
    let entries = store.transfer_lot("a1", 1).unwrap().unwrap().entries;
    assert!(entries.iter().all(|e| e.state == TransferState::Staged), "{entries:?}");
    let found: Vec<Option<&str>> = entries.iter().map(|e| e.message_id.as_deref()).collect();
    assert_eq!(found, [None, None, None, Some("a\"b\\c@example.com")]);
}

#[test]
fn a_parser_panic_keeps_one_message_only() {
    let store = lot(3);
    let broken = |raw: &[u8]| {
        assert!(raw != mail(2), "a header nobody thought of");
        known(raw)
    };
    let said = read_step(&store, "a1", 1, &Around { room: &|_| true, known: &broken }, &mut |k| Ok(mail(k.key.uid)));
    assert_eq!(states(&store), [TransferState::Staged, kept(TRANSFER_NOT_MAIL), TransferState::Staged]);
    assert!(matches!(&said, Event::Staged { staged, more: false, halt: None, .. } if staged.len() == 2), "{said:?}");
}

#[test]
fn what_is_not_a_message_stays() {
    let store = lot(3);
    let raws: [&[u8]; 3] = [b"", b"just some words\r\n\r\n", b"From me: hello\r\n\r\n"];
    read_step(&store, "a1", 1, &ROOM, &mut |k| Ok(raws[usize::try_from(k.key.uid).unwrap() - 1].to_vec()));
    assert_eq!(states(&store), [kept(TRANSFER_NOT_MAIL), kept(TRANSFER_NOT_MAIL), kept(TRANSFER_NOT_MAIL)]);
}

#[test]
fn a_transfer_no_longer_here_is_refused_not_awaited() {
    let said = read_step(&Store::memory(), "a1", 1, &ROOM, &mut |_| panic!("nothing to read"));
    assert!(matches!(&said, Event::Staged { more: false, halt: Some(Halt::Refuse { why }), .. } if why == TRANSFER_LOST), "{said:?}");
}

/// Cancelled while it is being read: the state written stays, nothing is set aside.
#[test]
fn a_message_cancelled_while_it_is_read_is_not_set_aside() {
    let store = lot(1);
    let said = read_step(&store, "a1", 1, &ROOM, &mut |k| {
        store.update_transfer_lot("a1", 1, |l| l.entry_mut(&k.key).map(|e| e.keep("cancelled"))).unwrap();
        Ok(mail(k.key.uid))
    });
    assert_eq!(states(&store), [kept("cancelled")]);
    assert!(matches!(&said, Event::Staged { staged, more: false, halt: None, .. } if staged.is_empty()), "{said:?}");
}
