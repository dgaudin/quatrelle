// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Store tests: a folder's messages found by the Message-IDs they name, and what of the list is
//! read again when it changes.

use super::*;

fn named(uid: u32) -> Summary {
    Summary {
        key: MessageKey { account: "a".into(), folder: "Sent".into(), validity: 1, uid },
        message_id: format!("<m{uid}@x>"),
        subject: format!("Plan {uid}"),
        date: i64::from(uid),
        ..Default::default()
    }
}

fn state(messages: Vec<Summary>) -> FolderState {
    FolderState { validity: 1, uid_next: 1_000_000, messages, ..Default::default() }
}

fn find(ids: &ThreadIds, id: &str) -> Vec<u32> {
    let mut out = Vec::new();
    message_ids(id, "", &[]).into_iter().for_each(|n| ids.find(n, &mut out));
    out.sort_unstable();
    out
}

/// Pages read to bring `had` up to date, and what it is then.
fn read(s: &Store, had: ThreadIds) -> (ThreadIds, usize) {
    let mut left = 1_000;
    let (now, whole) = s.thread_ids("a", "Sent", had, &mut left).unwrap();
    assert!(whole);
    (now, 1_000 - left)
}

#[test]
fn messages_are_found_by_every_id_they_name() {
    let s = Store::memory();
    let mut reply = named(2);
    (reply.in_reply_to, reply.references) = ("m1@x".into(), vec!["<root@x>".into(), "<m1@x>".into()]);
    // Listed without its references (Microsoft 365): by its subject.
    let bare = Summary { subject: "RE: Lunch".into(), ..named(3) };
    s.save_folder("a", "Sent", &state(vec![named(1), reply, bare])).unwrap();
    let (ids, pages) = read(&s, ThreadIds::default());
    assert_eq!(pages, 1);
    assert_eq!(find(&ids, "<m1@x>"), [1, 2]);
    assert_eq!(find(&ids, "root@x"), [2]);
    assert!(find(&ids, "other@x").is_empty() && find(&ids, "").is_empty());
    let mut out = Vec::new();
    ids.find(subject_id("lunch").unwrap(), &mut out);
    assert_eq!(out, [3], "only a reply that names nothing is found by its subject");
    out.clear();
    ids.find(subject_id("Plan 2").unwrap(), &mut out);
    assert!(out.is_empty() && subject_id(" ").is_none());
}

#[test]
fn a_long_chain_keeps_its_first_and_last_references() {
    let refs: Vec<String> = (0..10_000).map(|i| format!("<r{i}@x>")).collect();
    let ids = message_ids("<z@x>", "", &refs);
    assert!(ids.len() <= 33, "{}", ids.len());
    for r in ["r0@x", "r9999@x", "z@x"] {
        assert!(message_ids(r, "", &[]).iter().all(|n| ids.contains(n)), "{r}");
    }
}

#[test]
fn only_the_pages_that_changed_are_read_again() {
    let s = Store::memory();
    let n = 3 * PAGE_MESSAGES as u32;
    s.save_folder("a", "Sent", &state((1..=n).map(named).collect())).unwrap();
    let (ids, pages) = read(&s, ThreadIds::default());
    assert_eq!((pages, find(&ids, "m5@x")), (3, vec![5]));
    let (ids, pages) = read(&s, ids);
    assert_eq!(pages, 0, "not written since");
    // A mark, kept beside the pages.
    let key = named(7).key;
    s.apply_op("a", &Op::SetFlag { keys: vec![key], flag: quatrelle_model::Flag::Seen, on: true, all: false }).unwrap();
    let (ids, pages) = read(&s, ids);
    assert_eq!(pages, 0, "marked");
    // One come: the last page alone.
    s.save_folder("a", "Sent", &state((1..=n + 1).map(named).collect())).unwrap();
    let (ids, pages) = read(&s, ids);
    assert_eq!((pages, find(&ids, &format!("m{}@x", n + 1))), (1, vec![n + 1]));
    // Gone with its account, or its folder.
    s.clear_folder("a", "Sent").unwrap();
    let (ids, _) = read(&s, ids);
    assert!(find(&ids, "m5@x").is_empty());
}

#[test]
fn a_big_list_is_read_a_few_pages_a_call() {
    let s = Store::memory();
    s.save_folder("a", "Sent", &state((1..=3 * PAGE_MESSAGES as u32).map(named).collect())).unwrap();
    let mut ids = ThreadIds::default();
    for call in 1..=3 {
        let mut left = 1;
        let (now, whole) = s.thread_ids("a", "Sent", ids, &mut left).unwrap();
        assert_eq!((left, whole), (0, call == 3), "call {call}");
        ids = now;
    }
    assert_eq!((find(&ids, "m1@x"), find(&ids, "m12000@x")), (vec![1], vec![12_000]));
}

/// 550,000 messages, each answering a chain of a hundred, stay under 50 MB: at most 88 bytes each.
#[test]
fn what_a_message_takes_is_bounded() {
    let s = Store::memory();
    let long =
        |uid: u32| Summary { in_reply_to: format!("<p{uid}@x>"), references: (0..100).map(|i| format!("<r{uid}.{i}@x>")).collect(), ..named(uid) };
    s.save_folder("a", "Sent", &state((1..=1_000).map(long).collect())).unwrap();
    let (ids, _) = read(&s, ThreadIds::default());
    assert!(ids.bytes() <= 88 * 1_000, "{} bytes", ids.bytes());
    assert_eq!((find(&ids, "r7.0@x"), find(&ids, "r7.99@x"), find(&ids, "p7@x"), find(&ids, "m7@x")), (vec![7], vec![7], vec![7], vec![7]));
}
