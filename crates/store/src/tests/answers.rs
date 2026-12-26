// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Store tests: a folder's messages found by the one they answer, and what of the list is read
//! again when it changes.

use std::cell::Cell;

use super::*;

fn state(messages: Vec<Summary>) -> FolderState {
    FolderState { validity: 1, uid_next: 1_000_000, messages, ..Default::default() }
}

fn message(uid: u32, reply: &str, references: &[&str]) -> Summary {
    Summary {
        key: MessageKey { account: "a".into(), folder: "In".into(), validity: 1, uid },
        in_reply_to: reply.into(),
        references: references.iter().map(|r| r.to_string()).collect(),
        date: i64::from(uid),
        ..Default::default()
    }
}

/// The id it says it answers, else its last reference; never an earlier one.
#[test]
fn a_message_answers_one_other() {
    let s = Store::memory();
    let list =
        vec![message(1, "<a@x>", &["root@x", "a@x"]), message(2, "b@x", &["a@x", "b@x"]), message(3, "", &["b@x", "<a@x>"]), message(4, "", &[])];
    s.save_folder("a", "In", &state(list)).unwrap();
    let mut had = Answers::default();
    assert!(s.answers("a", "In", &mut had, || false).unwrap());
    let of = |id: &str| {
        let mut out = had.naming(id);
        out.sort_unstable();
        out
    };
    assert_eq!((of("a@x"), of("<b@x>"), of("root@x")), (vec![1, 3], vec![2], vec![]));
    assert_eq!(had.maybe().count(), 0);
}

/// Reports by what they are or look like, and what doesn't say what it answers.
#[test]
fn what_may_be_a_report_is_kept_aside() {
    let s = Store::memory();
    let with = |uid, set: &dyn Fn(&mut Summary)| {
        let mut m = message(uid, "", &[]);
        set(&mut m);
        m
    };
    let list = vec![
        with(1, &|m| m.kind = quatrelle_model::MessageKind::ReadReceipt),
        with(2, &|m| (m.bulk, m.from.email) = (true, "MAILER-DAEMON@mx.example".into())),
        with(3, &|m| (m.bulk, m.subject) = (true, "Weekly news".into())),
        with(4, &|m| m.vote = "Yes".into()),
        with(5, &|m| m.subject = format!("Yes: {}É", "x".repeat(500))),
        with(6, &|m| m.subject = "Lunch".into()),
    ];
    s.save_folder("a", "In", &state(list)).unwrap();
    let mut had = Answers::default();
    s.answers("a", "In", &mut had, || false).unwrap();
    let mut kept: Vec<(u32, bool, usize)> = had.maybe().map(|m| (m.uid, m.system, m.subject.chars().count())).collect();
    kept.sort_unstable();
    assert_eq!(kept, [(1, false, 0), (2, true, 0), (4, false, 0), (5, false, 160)]);
}

/// A big list: only the pages that changed are read again, one stopped goes on where it was, and
/// rows are read from their pages alone.
#[test]
fn only_what_changed_is_read_again() {
    let s = Store::memory();
    let n = u32::try_from(PAGE_MESSAGES).unwrap() * 3 + 10;
    let mut list: Vec<Summary> = (1..=n).map(|u| message(u, &format!("m{u}@x"), &[])).collect();
    s.save_folder("a", "In", &state(list.clone())).unwrap();
    let pages = Cell::new(0);
    let counted = |most: usize| {
        pages.set(0);
        let pages = &pages;
        move || {
            pages.set(pages.get() + 1);
            pages.get() > most
        }
    };
    let mut had = Answers::default();
    // (Asked once before the head, then before each page.)
    assert!(!s.answers("a", "In", &mut had, counted(3)).unwrap(), "stopped after two pages");
    assert_eq!((had.naming("m1@x"), had.naming(&format!("m{n}@x"))), (vec![1], vec![]));
    assert!(s.answers("a", "In", &mut had, counted(100)).unwrap());
    assert_eq!((pages.get(), had.naming(&format!("m{n}@x"))), (3, vec![n]), "the two left");
    list.push(message(n + 1, "m1@x", &[]));
    s.save_folder("a", "In", &state(list)).unwrap();
    assert!(s.answers("a", "In", &mut had, counted(100)).unwrap());
    assert_eq!((pages.get(), had.naming("m1@x").len()), (2, 2), "the last page alone");
    assert!(s.answers("a", "In", &mut had, counted(0)).unwrap(), "nothing written since");
    assert!(had.bytes() < 200_000, "{}", had.bytes());
    let mut rows: Vec<u32> = s.rows("a", "In", vec![n + 1, 1, 1, 5_000_000], counted(100)).unwrap().iter().map(|m| m.key.uid).collect();
    rows.sort_unstable();
    assert_eq!((rows, pages.get()), (vec![1, n + 1], 2));
}
