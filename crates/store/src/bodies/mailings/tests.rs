// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A mail merge's messages in the Outbox: all of them, or none.

use super::*;

const OF: usize = 5;

fn message(id: u64, mailing: u64) -> (OutboxItem, Vec<u8>) {
    let batch = Some(Batch { id: mailing, ..Default::default() });
    let item = OutboxItem { id, from: "zoe@studio.example".into(), recipients: vec![format!("p{id}@studio.example")], batch, ..Default::default() };
    (item, format!("To: p{id}@studio.example\r\n\r\nHi\r\n").into_bytes())
}

/// The whole of merge 100 into the Outbox, as the engine does it.
fn enter(s: &Store) -> Result<bool> {
    s.outbox_mailing_begin("a1", &Mailing { id: 100, of: OF, messages: (1..=OF as u64).collect(), subject: "Hello".into(), ..Default::default() })?;
    for id in 1..=OF as u64 {
        s.outbox_mailing_add("a1", 100, &[message(id, 100)])?;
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
    s.outbox_mailing_add("a1", 100, &[message(1, 100), message(2, 100)]).unwrap();
    assert_eq!(ids(&s), [50], "ordinary mail alone");
    assert!(!s.outbox_mailing_release("a1", 100).unwrap(), "three are missing");
    assert_eq!(ids(&s), [50]);
    s.outbox_mailing_add("a1", 100, &[message(3, 100), message(4, 100), message(5, 100)]).unwrap();
    assert!(s.outbox_mailing_release("a1", 100).unwrap());
    assert_eq!(ids(&s), [1, 2, 3, 4, 5, 50]);
    assert!(s.outbox_tidy_mailings("a1").is_empty());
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
        let dropped = s.outbox_tidy_mailings("a1");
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
        s.outbox_mailing_add("a1", 100, &[message(1, 100), message(2, 100), message(3, 100)]).unwrap();
        s.cut_after(Some(writes));
        let _ = s.outbox_tidy_mailings("a1");
        s.cut_after(None);
        assert!(ids(&s).is_empty(), "after {writes} writes");
        s.outbox_tidy_mailings("a1");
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

/// Stopped: what may have gone, or is going, stays; the rest is out of the Outbox there and then,
/// its files too.
#[test]
fn a_merge_stopped_leaves_only_what_may_have_gone() {
    let s = Store::memory();
    assert!(enter(&s).unwrap());
    s.outbox_left("a1", 1, Left::Sent).unwrap();
    assert!(s.outbox_mailing_go("a1", 2).unwrap());
    assert_eq!(s.outbox_mailing_stop("a1", 100).unwrap(), (3, 0));
    assert_eq!((ids(&s), s.outbox_raw("a1", 3)), (vec![2], None));
    assert!(!s.outbox_mailing_go("a1", 3).unwrap(), "it isn't to go");
    assert_eq!(s.outbox_mailing_stop("a1", 100).unwrap(), (0, 0), "once");
    // The one going is put off: it's not to go again, and is out with the others.
    let put_off = |i: &mut OutboxItem| {
        i.error = Some("later".into());
        true
    };
    assert!(s.outbox_change("a1", 2, put_off).unwrap().is_some());
    assert!(ids(&s).is_empty() && s.outbox_item("a1", 2).is_none() && !s.outbox_mailing_go("a1", 2).unwrap());
    s.outbox_mailing_tidy("a1", 100).unwrap();
    assert_eq!(s.outbox_raw("a1", 2), None);
    assert_eq!(s.outbox_mailing("a1", 100).unwrap().left.into_iter().collect::<Vec<_>>(), [(1, Left::Sent)]);
}

/// Stopping cut short anywhere (the power goes): none of it, or all of it, is stopped, and what
/// is never goes, nor is listed; what files it left are cleared as Quatrelle starts again.
#[test]
fn a_stop_cut_short_anywhere_sends_nothing_more() {
    let mut stopped = 0;
    for writes in 0..40 {
        let s = Store::failing();
        assert!(enter(&s).unwrap());
        s.cut_after(Some(writes));
        let done = s.outbox_mailing_stop("a1", 100).is_ok();
        s.cut_after(None);
        assert_eq!(ids(&s).len(), if done { 0 } else { OF }, "after {writes} writes");
        assert_eq!((1..=OF as u64).filter(|id| s.outbox_item("a1", *id).is_some()).count(), ids(&s).len());
        if !done {
            continue;
        }
        stopped += 1;
        assert!((1..=OF as u64).all(|id| !s.outbox_mailing_go("a1", id).unwrap()), "after {writes} writes");
        assert!(s.outbox_tidy_mailings("a1").is_empty());
        s.outbox_sweep("a1");
        let left: Vec<String> = s.files.list(&s.outbox_dir("a1")).into_iter().map(|(n, _)| n).collect();
        assert_eq!(left, ["100.mailing"], "after {writes} writes");
        assert!(s.outbox_mailing_end("a1", 100));
    }
    assert!((1..40).contains(&stopped), "{stopped}");
}

/// Those its server has are asked back; what became of each is written down.
#[test]
fn a_merge_stopped_is_asked_back_from_its_server() {
    let s = Store::memory();
    assert!(enter(&s).unwrap());
    let item = |id| s.outbox_item("a1", id).unwrap();
    for id in 1..=3 {
        assert_eq!(s.outbox_hand("a1", &item(id)).unwrap(), Handed::Taken);
    }
    assert_eq!((ids(&s), s.outbox_mailings_left("a1", Left::Held)), (vec![4, 5], HashSet::from([1, 2, 3])));
    // Asked for now before the window knew: here again.
    assert!(s.outbox_ask_again("a1", 3, |i| i.not_before = 0).unwrap().is_some());
    assert_eq!((ids(&s), s.outbox_mailings_left("a1", Left::Held)), (vec![3, 4, 5], HashSet::from([1, 2])));
    assert_eq!(s.outbox_mailing_stop("a1", 100).unwrap(), (3, 2));
    assert_eq!(s.outbox_mailings_left("a1", Left::AskedBack), HashSet::from([1, 2]));
    assert!(s.outbox_mailing_note("a1", &[(1, None), (2, Some(Left::MayGo))]).unwrap());
    assert!(!s.outbox_mailing_note("a1", &[(70, None)]).unwrap(), "no merge's");
    assert_eq!(s.outbox_mailing("a1", 100).unwrap().left.into_iter().collect::<Vec<_>>(), [(2, Left::MayGo)]);
}

/// An account started again under another id takes its merges with it, not those still going in.
#[test]
fn a_merge_moves_with_its_accounts_outbox() {
    let s = Store::memory();
    assert!(enter(&s).unwrap());
    s.outbox_mailing_begin("a1", &Mailing { id: 200, of: 2, messages: vec![9, 10], ..Default::default() }).unwrap();
    s.outbox_mailing_add("a1", 200, &[message(9, 200)]).unwrap();
    assert_eq!(s.outbox_hand_over("a1", "a2").unwrap(), OF);
    assert_eq!(s.outbox("a2").len(), OF);
    assert_eq!(s.outbox_mailings("a2").iter().map(|m| (m.id, m.ready)).collect::<Vec<_>>(), [(100, true)]);
    assert_eq!(s.outbox_mailings("a1").iter().map(|m| m.id).collect::<Vec<_>>(), [200]);
}

/// One that was marked already (another program is sending it, it may have gone, it was refused)
/// isn't given out again.
#[test]
fn a_message_goes_out_once() {
    let s = Store::memory();
    assert!(enter(&s).unwrap());
    assert!(s.outbox_mailing_go("a1", 1).unwrap());
    assert!(!s.outbox_mailing_go("a1", 1).unwrap(), "it's being sent");
    for (id, error) in [(2, "unconfirmed: no answer"), (3, "refused: no such user")] {
        s.outbox_change("a1", id, |i| {
            i.error = Some(error.into());
            true
        })
        .unwrap();
        assert!(!s.outbox_mailing_go("a1", id).unwrap(), "{error}");
        assert_eq!(s.outbox_item("a1", id).unwrap().error.as_deref(), Some(error), "nothing written over it");
    }
}

/// What's written down of a merge gone, none of its messages goes: nothing says they're all there,
/// nor that it wasn't stopped.
#[test]
fn without_its_merge_no_message_goes() {
    let s = Store::memory();
    assert!(enter(&s).unwrap());
    s.files.remove_file(&s.mailing_path("a1", 100)).unwrap();
    assert!(!s.outbox_mailing_go("a1", 1).unwrap());
}

/// What's written down of a merge stays while any of its messages does.
#[test]
fn a_merge_isnt_forgotten_before_its_messages() {
    let s = Store::memory();
    assert!(enter(&s).unwrap());
    assert!(!s.outbox_mailing_end("a1", 100));
    assert!(s.outbox_mailing("a1", 100).is_some());
    (1..=OF as u64).for_each(|id| s.outbox_remove("a1", id).unwrap());
    assert!(s.outbox_mailing_end("a1", 100));
    assert!(s.outbox_mailing("a1", 100).is_none());
}

/// Cleared away by another program as it goes in: what comes after is refused, not put there to
/// be sent; and what was there goes whatever was written down of it.
#[test]
fn a_merge_cleared_as_it_goes_in_takes_no_more() {
    let s = Store::memory();
    s.outbox_mailing_begin("a1", &Mailing { id: 100, of: OF, messages: (1..=OF as u64).collect(), ..Default::default() }).unwrap();
    s.outbox_mailing_add("a1", 100, &[message(1, 100)]).unwrap();
    assert_eq!(s.outbox_tidy_mailings("a1").len(), 1);
    assert!(s.outbox_mailing_add("a1", 100, &[message(2, 100)]).is_err());
    assert!(ids(&s).is_empty());
    // Put there all the same (an earlier write), it goes with the merge: by its number.
    s.outbox_add("a1", &message(9, 100).0, b"x").unwrap();
    s.outbox_mailing_drop("a1", 100).unwrap();
    assert!(ids(&s).is_empty());
    // Nor does one that's all there take more.
    assert!(enter(&s).unwrap());
    assert!(s.outbox_mailing_add("a1", 100, &[message(9, 100)]).is_err());
    assert_eq!(ids(&s).len(), OF);
}
