// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The Outbox's files, when they can't be changed.

use super::*;

/// A message waiting in the Outbox.
fn waiting(id: u64) -> OutboxItem {
    OutboxItem { id, from: "zoe@studio.example".into(), recipients: vec!["ana@contoso.example".into()], ..Default::default() }
}

/// The names of the files in the account's Outbox.
fn files(s: &Store) -> Vec<String> {
    s.files.list(&s.outbox_dir("a1")).into_iter().map(|(n, _)| n).collect()
}

/// A message taken out of the Outbox whose files can't be removed isn't listed again (it would be
/// sent again); what's left goes once it can. A new message of the id isn't hidden by the mark.
#[test]
fn an_outbox_message_taken_out_stays_out() {
    let s = Store::failing();
    let item = waiting(7);
    // Both files held: the mark keeps it out. One: the other going is enough. The mark says to
    // remove what's left.
    for held in ["outbox/7.json|outbox/7.eml", "outbox/7.json", "outbox/7.eml"] {
        s.outbox_add("a1", &item, b"x").unwrap();
        s.fail(None, Some(held));
        s.outbox_remove("a1", 7).unwrap();
        assert!(s.outbox("a1").is_empty(), "{held}: listed again");
        s.outbox_sweep("a1");
        assert!(s.outbox("a1").is_empty(), "{held}: listed again once swept");
        s.fail(None, None);
        assert!(files(&s).iter().any(|p| p.ends_with("7.gone")), "{held}: {:?}", files(&s));
        s.outbox_sweep("a1");
        assert!(files(&s).is_empty(), "{held}: {:?}", files(&s));
    }
    // Nothing can be written there: still in the Outbox, and said.
    s.outbox_add("a1", &item, b"x").unwrap();
    s.fail(None, Some("outbox/7.json|outbox/7.eml|outbox/7.gone"));
    assert!(s.outbox_remove("a1", 7).is_err());
    assert_eq!(s.outbox("a1"), vec![item.clone()]);
    // Marked, then queued again with the same id: listed.
    s.fail(None, Some("outbox/7.json|outbox/7.eml"));
    s.outbox_remove("a1", 7).unwrap();
    s.fail(None, None);
    s.outbox_add("a1", &item, b"y").unwrap();
    assert_eq!(s.outbox("a1"), vec![item]);
    assert_eq!(s.outbox_raw("a1", 7).unwrap(), b"y");
}

/// A removal that answers as if done and leaves the file (a data file that couldn't look whether
/// it was there): the mark, written first, keeps the message out, and stays as long as one of its
/// files does. With no mark either, the message is said to be still there; and a mark that stays
/// the same way would hide a message queued again with the id, which isn't queued then.
#[test]
fn a_removal_that_says_done_and_leaves_the_files_keeps_the_message_out() {
    let s = Store::failing();
    let item = waiting(7);
    s.outbox_add("a1", &item, b"x").unwrap();
    s.fail_quietly(Some("outbox/7.json|outbox/7.eml"));
    s.outbox_remove("a1", 7).unwrap();
    assert!(s.outbox("a1").is_empty(), "listed again: {:?}", files(&s));
    s.outbox_sweep("a1");
    assert!(s.outbox("a1").is_empty(), "listed again once swept: {:?}", files(&s));
    s.fail_quietly(None);
    s.outbox_sweep("a1");
    assert!(files(&s).is_empty(), "{:?}", files(&s));
    // No mark either.
    s.outbox_add("a1", &item, b"x").unwrap();
    s.fail_quietly(Some("outbox/7.json|outbox/7.eml"));
    s.fail(None, Some("outbox/7.gone"));
    assert!(s.outbox_remove("a1", 7).is_err(), "said to be taken out");
    assert_eq!(s.outbox("a1"), vec![item.clone()]);
    // Marked, the mark then held as the files were.
    s.fail(None, None);
    s.outbox_remove("a1", 7).unwrap();
    s.fail_quietly(Some("outbox/7.gone"));
    assert!(s.outbox_add("a1", &item, b"y").is_err(), "queued, and never listed");
    s.fail_quietly(None);
    s.outbox_add("a1", &item, b"y").unwrap();
    assert_eq!(s.outbox("a1"), vec![item]);
}

/// Every source written one by one is noted for the window, once, whichever clone of the store
/// wrote it; many written together (an import) aren't; past the cap, the oldest are let go and
/// counted.
#[test]
fn the_sources_written_are_noted_once_for_the_window() {
    let s = Store::memory();
    let other = s.clone();
    let key = |uid: u32| MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid };
    s.write_body(&key(1), b"one").unwrap();
    other.write_body(&key(2), b"two").unwrap();
    s.write_body(&key(1), b"one again").unwrap();
    assert_eq!(s.take_arrivals(), (vec![key(1), key(2)], 0), "oldest first, each once, from either clone");
    assert_eq!(other.take_arrivals(), (Vec::new(), 0), "taken once");
    s.write_bodies(&[(key(3), b"imported".to_vec())]).unwrap();
    assert!(s.take_arrivals().0.is_empty(), "an import isn't new mail");
    for uid in 0..u32::try_from(ARRIVALS_MAX).unwrap() + 2 {
        s.write_body(&key(uid), b"x").unwrap();
    }
    let (keys, dropped) = s.take_arrivals();
    assert_eq!((keys.len(), dropped), (ARRIVALS_MAX, 2));
    assert_eq!(keys.first(), Some(&key(2)), "the oldest were let go");
}

/// What waits in an account's Outbox moves to another's (an account moving to Microsoft Graph,
/// #403), each message once, whatever stops the move on the way: never listed in both (both
/// accounts would send it), never in neither (lost). A message taken out already doesn't come
/// back.
#[test]
fn the_outbox_moves_to_another_account_each_message_once() {
    let s = Store::failing();
    let ids = |a: &str| s.outbox(a).iter().map(|i| i.id).collect::<Vec<u64>>();
    for id in [7, 8, 9] {
        s.outbox_add("a1", &waiting(id), format!("m{id}").as_bytes()).unwrap();
    }
    // 8 sent already, its files left behind its mark.
    s.fail(None, Some("a1/outbox/8.json|a1/outbox/8.eml"));
    s.outbox_remove("a1", 8).unwrap();
    // 9 can't be taken out of a1's: it stays a1's alone.
    s.fail(None, Some("a1/outbox/9.json|a1/outbox/9.eml|a1/outbox/9.gone"));
    assert!(s.outbox_hand_over("a1", "a2").is_err());
    assert_eq!((ids("a1"), ids("a2")), (vec![9], vec![7]));
    // Taken out of a1's, then a2's list can't be written: listed nowhere, until the move is
    // made again, which lists it in a2's.
    s.fail(None, Some("a2/outbox/9.json"));
    assert!(s.outbox_hand_over("a1", "a2").is_err());
    assert_eq!((ids("a1"), ids("a2")), (vec![], vec![7]));
    s.fail(None, None);
    assert_eq!(s.outbox_hand_over("a1", "a2").unwrap(), 1);
    assert_eq!((ids("a1"), ids("a2")), (vec![], vec![7, 9]));
    assert_eq!(s.outbox_raw("a2", 9).unwrap(), b"m9");
    assert_eq!(s.outbox("a2").first(), Some(&waiting(7)));
    // Sent from a2 since: nothing comes back.
    s.outbox_remove("a2", 7).unwrap();
    assert_eq!(s.outbox_hand_over("a1", "a2").unwrap(), 0);
    assert_eq!(ids("a2"), [9]);
    assert_eq!(s.outbox_hand_over("a2", "a2").unwrap(), 0);
}

/// A body past the read cap is taken as absent, never read whole or in part: a cache file is
/// hostile like any other file, and a capped read must not allocate past its cap.
#[test]
fn a_body_past_its_read_cap_is_taken_as_absent() {
    let s = Store::memory();
    let key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 1 };
    s.write_body(&key, b"small").unwrap();
    assert_eq!(s.read_body_within(&key, 5), Some(b"small".to_vec()));
    assert_eq!(s.read_body_within(&key, 64), Some(b"small".to_vec()));
    assert_eq!(s.read_body_within(&key, 4), None, "past the cap: absent, not a partial read");
    let missing = MessageKey { uid: 2, ..key.clone() };
    assert_eq!(s.read_body_within(&missing, 64), None, "not kept: absent");
    assert_eq!(s.read_body(&key), Some(b"small".to_vec()), "the uncapped read still reads");
}

/// A message its server took leaves the Outbox at once, its files staying for the user's last
/// word until the window knows; the word that came first wins, whichever it is.
#[test]
fn a_message_handed_to_its_server_hears_the_last_word() {
    let s = Store::failing();
    let item = OutboxItem { not_before: 900, ..waiting(7) };
    let now = |i: &mut OutboxItem| i.not_before = 0;
    // Taken: out, its files kept through a sweep, then let go of.
    s.outbox_add("a1", &item, b"x").unwrap();
    assert_eq!(s.outbox_hand("a1", &item).unwrap(), Handed::Taken);
    s.outbox_sweep("a1");
    assert!(s.outbox("a1").is_empty() && s.outbox_item("a1", 7).is_none());
    assert_eq!(s.outbox_raw("a1", 7).as_deref(), Some(&b"x"[..]));
    // Nothing written for it brings it back.
    assert_eq!(s.outbox_change("a1", 7, |_| true).unwrap(), None);
    // Asked for now just then: it comes back.
    let back = s.outbox_ask_again("a1", 7, now).unwrap().unwrap();
    assert!(back.not_before == 0 && s.outbox("a1") == [back]);
    // Asked for now first: it isn't taken.
    assert_eq!(s.outbox_hand("a1", &item).unwrap(), Handed::Changed);
    // Deleted first: gone, to be taken back from there, and never back here.
    s.outbox_recall("a1", 7).unwrap();
    assert_eq!(s.outbox_hand("a1", &item).unwrap(), Handed::Gone);
    assert_eq!(s.outbox_recalls("a1"), [7]);
    assert_eq!(s.outbox_ask_again("a1", 7, now).unwrap(), None);
    s.outbox_recalled("a1", 7);
    assert!(files(&s).is_empty(), "{:?}", files(&s));
    // Sent, it doesn't come back either.
    s.outbox_add("a1", &item, b"x").unwrap();
    s.outbox_remove("a1", 7).unwrap();
    assert_eq!(s.outbox_ask_again("a1", 7, now).unwrap(), None);
    // The window never knew (Quatrelle stopped): cleared at the next start.
    s.outbox_add("a1", &item, b"x").unwrap();
    s.outbox_hand("a1", &item).unwrap();
    s.outbox_forget_handed("a1");
    assert!(files(&s).is_empty(), "{:?}", files(&s));
    // No mark can be written: it still leaves, and a deletion that can't be marked isn't made.
    s.outbox_add("a1", &item, b"x").unwrap();
    s.fail(None, Some("7.handed|7.recall"));
    assert!(s.outbox_recall("a1", 7).is_err() && s.outbox("a1") == [item.clone()]);
    assert_eq!(s.outbox_hand("a1", &item).unwrap(), Handed::Taken);
    assert!(s.outbox("a1").is_empty());
}
