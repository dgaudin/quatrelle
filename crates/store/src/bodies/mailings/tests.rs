// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A mail merge's messages in the Outbox: all of them, or none.

use super::*;

const OF: usize = 5;

fn message(id: u64, mailing: u64) -> (OutboxItem, Vec<u8>) {
    let batch = Some(Batch { id: mailing, of: OF });
    let item = OutboxItem { id, from: "zoe@studio.example".into(), recipients: vec![format!("p{id}@studio.example")], batch, ..Default::default() };
    (item, format!("To: p{id}@studio.example\r\n\r\nHi\r\n").into_bytes())
}

/// The whole of merge 100 into the Outbox, as the engine does it.
fn enter(s: &Store) -> Result<bool> {
    s.outbox_mailing_begin("a1", &Mailing { id: 100, of: OF, messages: (1..=OF as u64).collect(), subject: "Hello".into(), ..Default::default() })?;
    for id in 1..=OF as u64 {
        s.outbox_mailing_add("a1", &[message(id, 100)])?;
    }
    s.outbox_mailing_release("a1", 100)
}

fn ids(s: &Store) -> Vec<u64> {
    s.outbox("a1").iter().map(|i| i.id).collect()
}

#[test]
fn a_merge_is_listed_once_it_is_all_there() {
    let s = Store::memory();
    s.outbox_add("a1", &OutboxItem { id: 50, ..Default::default() }, b"x").unwrap();
    s.outbox_mailing_begin("a1", &Mailing { id: 100, of: OF, messages: (1..=OF as u64).collect(), ready: true, ..Default::default() }).unwrap();
    s.outbox_mailing_add("a1", &[message(1, 100), message(2, 100)]).unwrap();
    assert_eq!(ids(&s), [50], "ordinary mail alone");
    assert!(!s.outbox_mailing_release("a1", 100).unwrap(), "three are missing");
    assert_eq!(ids(&s), [50]);
    s.outbox_mailing_add("a1", &[message(3, 100), message(4, 100), message(5, 100)]).unwrap();
    assert!(s.outbox_mailing_release("a1", 100).unwrap());
    assert_eq!(ids(&s), [1, 2, 3, 4, 5, 50]);
    assert!(s.outbox_drop_unready("a1").is_empty());
    assert_eq!(ids(&s).len(), 6);
}

/// The power goes after any write of it: none of them is listed, or all are; the next start
/// clears what's left of one cut short, and lists nothing of it.
#[test]
fn a_merge_cut_short_anywhere_goes_whole() {
    let mut whole = 0;
    for writes in 0..40 {
        let s = Store::failing();
        s.cut_after(Some(writes));
        let entered = enter(&s).unwrap_or(false);
        s.cut_after(None);
        let listed = ids(&s).len();
        assert_eq!(listed, if entered { OF } else { 0 }, "after {writes} writes");
        let dropped = s.outbox_drop_unready("a1");
        assert_eq!(ids(&s).len(), listed, "after {writes} writes, started again");
        if entered {
            whole += 1;
            assert!(dropped.is_empty());
        } else {
            let left: Vec<String> = s.files.list(&s.outbox_dir("a1")).into_iter().map(|(n, _)| n).collect();
            assert!(left.is_empty(), "after {writes} writes: {left:?}");
        }
    }
    assert!((1..40).contains(&whole), "{whole}");
}

/// Clearing one cut short is cut short too: never listed all the same.
#[test]
fn a_clearing_cut_short_lists_nothing() {
    for writes in 0..30 {
        let s = Store::failing();
        s.outbox_mailing_begin("a1", &Mailing { id: 100, of: OF, messages: (1..=OF as u64).collect(), ..Default::default() }).unwrap();
        s.outbox_mailing_add("a1", &[message(1, 100), message(2, 100), message(3, 100)]).unwrap();
        s.cut_after(Some(writes));
        let _ = s.outbox_drop_unready("a1");
        s.cut_after(None);
        assert!(ids(&s).is_empty(), "after {writes} writes");
        s.outbox_drop_unready("a1");
        assert!(ids(&s).is_empty() && s.outbox_mailings("a1").is_empty(), "after {writes} writes");
    }
}

/// A merge's file that can't be read for now hides its messages; a damaged one doesn't (they'd
/// never go, unsaid), nor does one that names no merge a message can be read as.
#[test]
fn a_file_that_cant_be_read() {
    let s = Store::failing();
    assert!(enter(&s).unwrap());
    s.fail(Some("outbox/100.mailing"), None);
    assert!(ids(&s).is_empty());
    s.fail(None, None);
    s.files.write(&s.mailing_path("a1", 100), b"{").unwrap();
    assert_eq!(ids(&s).len(), OF);
    let (item, _) = message(7, 100);
    let mut json = serde_json::to_value(&item).unwrap();
    json["batch"] = serde_json::json!("nonsense");
    let read: OutboxItem = serde_json::from_value(json).unwrap();
    assert_eq!(read, OutboxItem { batch: None, ..item });
}

/// Ordinary mail's bookkeeping is written as before.
#[test]
fn ordinary_mail_is_kept_as_it_was() {
    let json = serde_json::to_string(&OutboxItem { id: 7, ..Default::default() }).unwrap();
    assert!(!json.contains("batch"), "{json}");
}

/// Stopped: what may have gone, or is going, stays; the rest is never listed again, whatever
/// stops before it's cleared away.
#[test]
fn a_merge_stopped_leaves_only_what_may_have_gone() {
    let s = Store::memory();
    assert!(enter(&s).unwrap());
    s.outbox_remove("a1", 1).unwrap();
    assert!(s.outbox_mailing_go("a1", 2).unwrap());
    let maybe = |i: &OutboxItem| i.error.as_deref().is_some_and(|e| e.starts_with("unconfirmed"));
    assert_eq!(s.outbox_mailing_stop("a1", 100, maybe).unwrap(), 3);
    assert_eq!(ids(&s), [2]);
    assert!(!s.outbox_mailing_go("a1", 3).unwrap(), "it isn't to go");
    assert_eq!(s.outbox_mailing_stop("a1", 100, maybe).unwrap(), 0, "once");
    assert_eq!(s.outbox_mailing("a1", 100).unwrap().taken_out, 3);
    s.outbox_clear_stopped("a1", false);
    assert_eq!((ids(&s), s.outbox_raw("a1", 3)), (vec![2], None));
    // The one going didn't go after all.
    s.outbox_mailing_not_gone("a1", 2).unwrap();
    assert_eq!((ids(&s), s.outbox_mailing("a1", 100).unwrap().taken_out), (vec![], 4));
    assert!(s.outbox_recalls("a1").is_empty());
}

/// On an account whose server may have some of them, they're to be taken back from there.
#[test]
fn a_merge_stopped_is_taken_back_from_its_server() {
    let s = Store::memory();
    assert!(enter(&s).unwrap());
    s.outbox_mailing_stop("a1", 100, |i| i.id == 5).unwrap();
    s.outbox_clear_stopped("a1", true);
    assert_eq!((ids(&s), s.outbox_recalls("a1")), (vec![5], vec![1, 2, 3, 4]));
}

/// An account started again under another id takes its merges with it, not those still going in.
#[test]
fn a_merge_moves_with_its_accounts_outbox() {
    let s = Store::memory();
    assert!(enter(&s).unwrap());
    s.outbox_mailing_begin("a1", &Mailing { id: 200, of: 2, messages: vec![9, 10], ..Default::default() }).unwrap();
    s.outbox_mailing_add("a1", &[message(9, 200)]).unwrap();
    assert_eq!(s.outbox_hand_over("a1", "a2").unwrap(), OF);
    assert_eq!(s.outbox("a2").len(), OF);
    assert_eq!(s.outbox_mailings("a2").iter().map(|m| (m.id, m.ready)).collect::<Vec<_>>(), [(100, true)]);
    assert_eq!(s.outbox_mailings("a1").iter().map(|m| m.id).collect::<Vec<_>>(), [200]);
}
