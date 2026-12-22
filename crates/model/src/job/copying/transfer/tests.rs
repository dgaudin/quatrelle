// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
use proptest::prelude::*;

use super::*;
use crate::ServerConfig;

fn key(uid: u32) -> MessageKey {
    MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid }
}

fn entry(uid: u32) -> TransferEntry {
    TransferEntry {
        key: key(uid),
        marks: TransferMarks::default(),
        listed_id: None,
        message_id: None,
        size: None,
        sha256: None,
        state: TransferState::Waiting,
    }
}

fn lot(entries: Vec<TransferEntry>) -> TransferLot {
    TransferLot {
        lot: 7,
        source: "a1".into(),
        to_account: "a2".into(),
        to_folder: "INBOX".into(),
        target_server: "imap mail.example.org:993 me".into(),
        entries,
        ..Default::default()
    }
}

fn staged(uid: u32, size: u64) -> TransferEntry {
    TransferEntry { size: Some(size), sha256: Some("a".repeat(64)), state: TransferState::Staged, ..entry(uid) }
}

fn state() -> impl Strategy<Value = TransferState> {
    prop_oneof![
        Just(TransferState::Waiting),
        Just(TransferState::Staged),
        (prop::collection::vec("[ -~]{0,20}", 0..5), any::<Option<u32>>(), 0u8..=TRANSFER_TRIES)
            .prop_map(|(before, uid_next, tries)| TransferState::Sending { before, uid_next, tries }),
        "\\PC{0,30}".prop_map(|id| TransferState::Filed { id }),
        "\\PC{0,60}".prop_map(|why| TransferState::Kept { why }),
    ]
}

proptest! {
    #[test]
    fn a_lot_round_trips(
        states in prop::collection::vec((state(), any::<[bool; 5]>(), any::<Option<i64>>(), prop::option::of("[!-;=?-~]{1,40}"), any::<u64>()), 0..12),
        folder in "\\PC{1,30}",
        copy: bool,
    ) {
        let entries = states.into_iter().enumerate().map(|(i, (state, b, received, message_id, size))| TransferEntry {
            key: key(i as u32),
            listed_id: None,
            marks: TransferMarks { seen: b[0], flagged: b[1], answered: b[2], forwarded: b[3], draft: b[4], received, categories: vec![("work".into(), "Travail é".into())] },
            message_id,
            size: Some(size),
            sha256: Some(format!("{i:064x}")),
            state,
        }).collect();
        let l = TransferLot { to_folder: folder, copy, ..lot(entries) };
        prop_assert_eq!(TransferLot::from_json(&l.to_json()), Ok(l));
    }
}

#[test]
fn a_lot_too_big_or_too_long_is_refused() {
    let mut padded = lot(vec![entry(1)]).to_json();
    assert!(TransferLot::from_json(&padded).is_ok());
    padded.resize(TRANSFER_LOT_MAX_BYTES + 1, b' ');
    assert!(TransferLot::from_json(&padded).is_err());
    assert!(lot((0..500).map(entry).collect()).check().is_ok());
    assert!(lot((0..501).map(entry).collect()).check().is_err());
    let sending =
        |n: usize, tries| TransferEntry { state: TransferState::Sending { before: vec!["x".into(); n], uid_next: None, tries }, ..staged(1, 1) };
    assert!(lot(vec![sending(100, 3)]).check().is_ok());
    assert!(lot(vec![sending(101, 0)]).check().is_err());
    assert!(lot(vec![sending(1, 4)]).check().is_err());
}

#[test]
fn a_lot_nobody_wrote_is_refused() {
    let elsewhere = TransferEntry { key: MessageKey { account: "a9".into(), ..key(1) }, ..entry(1) };
    let no_print = TransferEntry { state: TransferState::Staged, ..entry(1) };
    let named = |sha: &str| TransferEntry { sha256: Some(sha.into()), ..staged(1, 1) };
    for bad in [vec![elsewhere], vec![entry(1), entry(1)], vec![no_print], vec![named("../../ops.json")], vec![named(&"A".repeat(64))]] {
        assert!(lot(bad.clone()).check().is_err(), "{bad:?}");
    }
    assert!(TransferLot { to_account: "a1".into(), ..lot(vec![]) }.check().is_err(), "the same account");
}

#[test]
fn a_reason_is_cut_to_what_a_lot_holds() {
    let mut e = entry(1);
    e.keep(&"é".repeat(400));
    assert!(matches!(&e.state, TransferState::Kept { why } if why.len() == 500));
    assert!(lot(vec![e]).check().is_ok());
}

#[test]
fn a_hostile_message_id_is_not_kept() {
    for bad in ["a\r\nb@x", "a\0b", "", "<>", " ", &"a".repeat(999)] {
        assert_eq!(plain_message_id(bad), None, "{bad:?}");
    }
    assert_eq!(plain_message_id("<a@example.org>"), Some("a@example.org"));
    assert_eq!(plain_message_id("a\"'\\@example.org"), Some("a\"'\\@example.org"), "escaped where it's searched, not refused");
}

#[test]
fn a_step_stops_at_twenty_or_sixteen_megabytes_and_takes_at_least_one() {
    let small = lot((0..25).map(|i| staged(i, 1000)).collect());
    assert_eq!(small.step(StepOf::Staged), (0..20).collect::<Vec<_>>());
    assert!(small.step(StepOf::Waiting).is_empty());
    let big = lot(vec![staged(1, 20 << 20), staged(2, 1)]);
    assert_eq!(big.step(StepOf::Staged), [0]);
    let medium = lot((0..5).map(|i| staged(i, 6 << 20)).collect());
    assert_eq!(medium.step(StepOf::Staged), [0, 1]);
    assert_eq!(lot(vec![staged(1, u64::MAX), staged(2, u64::MAX)]).step(StepOf::Staged), [0]);
}

#[test]
fn the_verdict_follows_the_difference() {
    let before = ["1".to_string()];
    let now = |ids: &[(&str, u64)]| ids.iter().map(|(i, n)| (i.to_string(), *n)).collect::<Vec<_>>();
    assert_eq!(sending_verdict(&before, &now(&[("1", 9)]), 9, 0), Verdict::Again);
    assert_eq!(sending_verdict(&before, &now(&[("1", 9)]), 9, 3), Verdict::Kept(TRANSFER_UNCONFIRMED));
    assert_eq!(sending_verdict(&before, &now(&[("1", 9), ("2", 9)]), 9, 3), Verdict::Filed("2".into()));
    assert_eq!(sending_verdict(&before, &now(&[("1", 9), ("2", 8)]), 9, 1), Verdict::Kept(TRANSFER_MAYBE_TWICE), "cut short");
    assert_eq!(sending_verdict(&before, &now(&[("2", 8)]), 0, 1), Verdict::Filed("2".into()), "a server that converts it");
    assert_eq!(sending_verdict(&before, &now(&[("2", 9), ("3", 9)]), 9, 1), Verdict::Kept(TRANSFER_MAYBE_TWICE));
    let full: Vec<String> = (0..100).map(|i| i.to_string()).collect();
    let same: Vec<(String, u64)> = full.iter().map(|i| (i.clone(), 9)).collect();
    assert_eq!(sending_verdict(&full, &same, 9, 0), Verdict::Kept(TRANSFER_MAYBE_TWICE), "the new one may be past the limit");
}

#[test]
fn target_server_says_no_secret() {
    let server = |host: &str| ServerConfig { host: host.into(), port: 993, ..Default::default() };
    let imap = AccountConfig { username: "me".into(), imap: server("mail.example.org"), ..Default::default() };
    assert_eq!(target_server(&imap), "imap mail.example.org:993 me");
    assert_ne!(target_server(&imap), target_server(&AccountConfig { imap: server("mail.example.com"), ..imap.clone() }));
    assert_ne!(target_server(&imap), target_server(&AccountConfig { username: "you".into(), ..imap.clone() }));
    assert_eq!(target_server(&AccountConfig::default()), "local");
    let ews = AccountConfig { ews: Some("https://me:hunter2@mail.example.org/EWS/Exchange.asmx?key=hunter2".into()), ..imap };
    let said = target_server(&ews);
    assert!(!said.contains("hunter2") && said.contains("mail.example.org/EWS"), "{said}");
}

#[test]
fn marks_keep_what_the_list_knows() {
    let mut m = Summary { key: key(1), date: 5, received: 9, size: 12, ..Default::default() };
    m.flags = crate::Flags::from_imap(["\\Seen", "\\Answered", "work"]);
    let e = TransferEntry::waiting(&m);
    assert!(e.marks.seen && e.marks.answered && !e.marks.flagged);
    assert_eq!((e.marks.received, e.size), (Some(9), Some(12)));
    assert_eq!(e.marks.categories, [("work".to_string(), String::new())]);
    m.received = 0;
    assert_eq!(TransferMarks::of(&m).received, Some(5));
}

#[test]
fn the_web_refuses_a_transfer_clearly() {
    let read = Job::Read { account: "a1".into(), lot: 3 };
    let Some(Event::Staged { account, lot: 3, staged, more: false, halt: Some(Halt::Refuse { why }), .. }) = read.refused(BROWSER_TRANSFER) else {
        panic!("not refused");
    };
    assert_eq!((account.as_str(), staged.len(), why.as_str()), ("a1", 0, BROWSER_TRANSFER));
    assert_eq!(Job::Settle { account: "a1".into(), lot: 3, keys: vec![] }.refused("x"), None);
}
