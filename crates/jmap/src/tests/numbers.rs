// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Numbers given once, whatever happens, and those an earlier version gave twice.

use super::*;

/// A number is given once: not again to another message once its own is forgotten, nor by a run
/// that starts from a numbering older than the lists (the power gone before it was written), nor
/// by the account's second connection with a numbering of its own; and none is when it can't be
/// noted first.
#[test]
fn a_number_is_given_once_whatever_happens() {
    let store = Store::failing();
    let mut st = State::load(&store, "a1").unwrap();
    let mut second = State::load(&store, "a1").unwrap();
    let mut seen = std::collections::HashSet::new();
    assert!(seen.insert(st.number("a").unwrap()));
    st.save(&store, "a1").unwrap();
    // Never written: the run is cut here.
    assert!(seen.insert(st.number("b").unwrap()));
    assert!(seen.insert(second.number("c").unwrap()), "the second connection's own");
    let mut again = State::load(&store, "a1").unwrap();
    assert_eq!(again.known("b"), None);
    assert!(seen.insert(again.number("d").unwrap()), "one given before the cut");
    again.prune(&std::collections::HashSet::new());
    assert!(seen.insert(again.number("e").unwrap()), "one of a message forgotten");
    // A block used up, and the next can't be noted: no number, and the disk back, a new one.
    store.fail(None, Some("numbers.json"));
    let refused = (0..=counter::BLOCK).find_map(|i| match again.number(&format!("m{i}")) {
        Ok(n) => {
            assert!(seen.insert(n));
            None
        }
        Err(e) => Some(e),
    });
    assert!(matches!(refused, Some(Error::Store(_))), "{refused:?}");
    store.fail(None, None);
    assert!(seen.insert(again.number("z").unwrap()));
}

/// A cache from before numbers were set aside: the first is past those its lists and its changes
/// waiting have, which its numbering may not know.
#[test]
fn the_first_number_set_aside_is_past_those_listed() {
    let store = Store::failing();
    let key = |uid| MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: VALIDITY, uid };
    let mut old = State::on_its_own();
    old.number("a").unwrap();
    old.save(&store, "a1").unwrap();
    let folder = quatrelle_model::Folder { account: "a1".into(), path: "INBOX".into(), selectable: true, ..Default::default() };
    store.save_folders("a1", &[folder]).unwrap();
    let messages = vec![Summary { key: key(7), message_id: "seven@example.org".into(), ..Default::default() }];
    store.save_folder("a1", "INBOX", &FolderState { validity: VALIDITY, messages, ..Default::default() }).unwrap();
    store.add_op("a1", Op::Expunge { keys: vec![key(9)], tidy: false }).unwrap();
    let mut st = State::load(&store, "a1").unwrap();
    assert_eq!(st.number("b").unwrap(), 10);
    // Those from before are asked about once; those given since never.
    assert_eq!(st.to_check(&[key(1), key(10)]), [(key(1), "a".to_string())]);
    assert!(st.lost_any(&store.load_folder("a1", "INBOX").unwrap().messages));
}

/// A cache an earlier version left with one number in two folders' lists, for two messages: it
/// stands for neither. One message in two folders (JMAP) has one number: it keeps it.
#[test]
fn a_number_listed_for_two_messages_stands_for_neither() {
    let store = Store::failing();
    let mut old = State::on_its_own();
    let (both, one) = (old.number("a").unwrap(), old.number("b").unwrap());
    old.save(&store, "a1").unwrap();
    let folder = |path: &str| quatrelle_model::Folder { account: "a1".into(), path: path.into(), selectable: true, ..Default::default() };
    store.save_folders("a1", &[folder("INBOX"), folder("Plans")]).unwrap();
    for (path, id) in [("INBOX", "x@example.org"), ("Plans", "y@example.org")] {
        let listed = |uid, id: &str| Summary {
            key: MessageKey { account: "a1".into(), folder: path.into(), validity: VALIDITY, uid },
            message_id: id.into(),
            ..Default::default()
        };
        let messages = vec![listed(both, id), listed(one, "same@example.org")];
        store.save_folder("a1", path, &FolderState { validity: VALIDITY, messages, ..Default::default() }).unwrap();
    }
    let st = State::load(&store, "a1").unwrap();
    assert_eq!((st.id(both), st.id(one).as_deref()), (None, Some("b")));
    assert!(st.lost_any(&store.load_folder("a1", "Plans").unwrap().messages), "listed again");
}

/// What it costs on a big mailbox: 50,000 messages in 120 folders, read by three connections,
/// set their numbers aside in some five writes of a few bytes, and the numbering is written once
/// (ids as long as Exchange's). With 500,000: 50 writes, 1,291 bytes in all.
#[test]
fn numbers_set_aside_cost_little_on_a_big_mailbox() {
    let store = Store::failing();
    let mut main = State::load(&store, "a1").unwrap();
    let numbering = main.numbering();
    let mut readers = [main.reserve(&numbering), main.reserve(&numbering), main.reserve(&numbering)];
    for m in 0..50_000usize {
        readers[(m * 120 / 50_000) % 3].number(&format!("{m:0>152}")).unwrap();
    }
    for r in readers {
        main.absorb(r);
    }
    main.save(&store, "a1").unwrap();
    assert_eq!(main.len(), 50_000);
    let written = store.written();
    println!("{written:?}");
    let (times, bytes) = written[counter::NUMBERS_DOC];
    assert!(times <= 6 && bytes < 300, "{times} writes, {bytes} bytes");
    assert_eq!(written["jmap.json"].0, 1);
}

/// A numbering that was never read (an account's own lost to a mistake) gives no number, and is
/// never written over the one there, whatever came into it.
#[test]
fn a_numbering_never_read_gives_nothing_and_is_not_kept() {
    let store = Store::failing();
    let mut kept = State::load(&store, "a1").unwrap();
    kept.number("a").unwrap();
    kept.save(&store, "a1").unwrap();
    let before = store.account_file("a1", "jmap.json").unwrap();
    let mut lost = State::default();
    assert!(matches!(lost.number("b"), Err(Error::Refused(_))));
    lost.set_number("c", 7);
    assert!(matches!(lost.number("b"), Err(Error::Refused(_))), "after one taken");
    lost.learn(vec![("d".into(), 8)]);
    let numbering = lost.numbering();
    assert!(lost.reserve(&numbering).number("e").is_err(), "a reader of it neither");
    lost.save(&store, "a1").unwrap();
    assert_eq!(store.account_file("a1", "jmap.json").unwrap(), before, "written over");
}

/// Each message the server confirms writes a kilobyte and no more, whatever the mailbox's size,
/// and is confirmed at the next start; an earlier version run in between, none is.
#[test]
fn a_message_confirmed_costs_a_kilobyte() {
    let store = Store::failing();
    let mut old = State::on_its_own();
    old.set_number("last", 550_000);
    let ids: Vec<(u32, String)> = (0..100).map(|i| (i * 5_501 + 1, format!("id{i}"))).collect();
    ids.iter().for_each(|(n, id)| old.set_number(id, *n));
    old.save(&store, "a1").unwrap();
    let folder = quatrelle_model::Folder { account: "a1".into(), path: "INBOX".into(), selectable: true, ..Default::default() };
    store.save_folders("a1", &[folder]).unwrap();
    let key = |uid| MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: VALIDITY, uid };
    let messages: Vec<Summary> = ids.iter().map(|(n, id)| Summary { key: key(*n), message_id: id.clone(), ..Default::default() }).collect();
    let marks: Vec<(String, u64)> = messages.iter().map(|m| (m.message_id.clone(), mark_of(m))).collect();
    store.save_folder("a1", "INBOX", &FolderState { validity: VALIDITY, uid_next: 549_600, messages, ..Default::default() }).unwrap();
    let mut st = State::load(&store, "a1").unwrap();
    let before: u64 = store.written().values().map(|(_, bytes)| bytes).sum();
    for ((n, _), (id, mark)) in ids.iter().zip(&marks) {
        let asked = st.to_check(&[key(*n)]);
        assert_eq!(asked.len(), 1);
        let found = st.checked(&store, "a1", &asked, &vec![(id.clone(), Some(*mark))]).unwrap();
        assert!(found.wrong.is_empty() && !found.unsaid);
        assert_eq!(st.sure_id(*n).as_ref(), Some(id));
    }
    let after: u64 = store.written().values().map(|(_, bytes)| bytes).sum();
    assert_eq!(after - before, 100 * 1024);
    st.save(&store, "a1").unwrap();
    let keys: Vec<MessageKey> = ids.iter().map(|(n, _)| key(*n)).collect();
    assert!(State::load(&store, "a1").unwrap().to_check(&keys).is_empty(), "asked again");
    let mut raw: Value = serde_json::from_slice(&store.account_file("a1", "jmap.json").unwrap().unwrap()).unwrap();
    raw.as_object_mut().unwrap().remove("counted").unwrap();
    raw["ids"]["another"] = 550_001.into();
    store.save_account_doc("a1", "jmap.json", &raw).unwrap();
    let again = State::load(&store, "a1").unwrap();
    assert_eq!(again.to_check(&keys).len(), 100, "what an earlier version wrote since is trusted");
}

/// The numbers run out: refused, never one twice.
#[test]
fn numbers_that_run_out_are_refused() {
    let mut st = State::on_its_own();
    st.set_number("last", u32::MAX);
    assert!(matches!(st.number("more"), Err(Error::Refused(_))));
}

/// A cache from before with a damaged folder list, or a damaged change waiting: its account is
/// read as ever (each is set aside by what replaces it), its numbers past those the numbering's
/// own folders list, and past any the damage hides. A list that can't be read now is an error.
#[test]
fn a_damaged_list_or_change_doesnt_hold_the_numbers_back() {
    let key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: VALIDITY, uid: 7 };
    for damaged in ["folders.json", "ops/1.json"] {
        let store = Store::failing();
        let mut old = State::on_its_own();
        old.number("a").unwrap();
        old.mailboxes.insert("INBOX".into(), "mb1".into());
        old.save(&store, "a1").unwrap();
        let messages = vec![Summary { key: key.clone(), ..Default::default() }];
        store.save_folder("a1", "INBOX", &FolderState { validity: VALIDITY, messages, ..Default::default() }).unwrap();
        store.write_account_files("a1", &[(damaged.to_string(), b"[{\"pa".to_vec())]).unwrap();
        store.fail(Some(damaged), None);
        assert!(State::load(&store, "a1").is_err(), "{damaged}: unread, taken for none");
        store.fail(None, None);
        let mut st = State::load(&store, "a1").unwrap();
        assert!(st.number("b").unwrap() > 10_000_000, "{damaged}");
        assert!(st.lost_any(&store.load_folder("a1", "INBOX").unwrap().messages), "{damaged}");
        assert_eq!(store.account_file("a1", damaged).unwrap().as_deref(), Some(&b"[{\"pa"[..]), "{damaged}: left where it is");
    }
}

/// The version before numbers were set aside, run since and cut before it wrote its numbering:
/// only the folders' lists say how far it went. None of those numbers is given again.
#[test]
fn numbers_an_earlier_version_only_listed_are_not_given_again() {
    let store = Store::failing();
    let mut st = State::load(&store, "a1").unwrap();
    st.number("a").unwrap();
    st.save(&store, "a1").unwrap();
    drop(st);
    let folder = quatrelle_model::Folder { account: "a1".into(), path: "INBOX".into(), selectable: true, ..Default::default() };
    store.save_folders("a1", &[folder]).unwrap();
    let last = counter::BLOCK + 500;
    let key = |uid| MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: VALIDITY, uid };
    let messages: Vec<Summary> =
        (2..=last).rev().map(|n| Summary { key: key(n), message_id: format!("{n}@example.org"), ..Default::default() }).collect();
    store.save_folder("a1", "INBOX", &FolderState { validity: VALIDITY, uid_next: last + 1, messages, ..Default::default() }).unwrap();
    let mut st = State::load(&store, "a1").unwrap();
    assert!(st.number("b").unwrap() > last);
}
