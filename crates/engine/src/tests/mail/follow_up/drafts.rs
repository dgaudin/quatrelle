// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a follow-up chosen while writing stays with the message (adapted from upstream
//! d2f0df6) when it's kept in Drafts and opened again, after a restart too, or taken back out of
//! the Outbox to be changed, and still goes with it when it's sent; nothing of it is written in
//! the message.

use quatrelle_model::organize::sent_follow_up::{DRAFT_FOLLOW_UPS, SentFollowUp};

use super::sent::account;
use super::*;

/// Its follow-up, as written: due tomorrow.
fn tomorrow(s: &Session) -> SentFollowUp {
    SentFollowUp { due: Some(quatrelle_model::dates::today(&s.clock) + 1), reminder: None }
}

/// Kept in Drafts with its follow-up, closed, then opened again from there after a restart: it
/// has its follow-up, which nothing in the draft says, and sent, it goes with it; the draft's is
/// let go. Saved again without one, it's opened without one.
#[test]
fn a_drafts_follow_up_comes_back_with_it() {
    let mut s = sample_session("follow-up-draft");
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "sam@example.org", "subject": "Budget", "body": "Figures?", "followUp": {"due": "tomorrow"}})).unwrap();
    s.run("compose.saveDraft", &json!({})).unwrap();
    assert_eq!(s.draft_follow_ups.len(), 1);
    s.compose = None;

    // Quatrelle opened again; the draft as Drafts has it.
    let mut s = Session::open(s.store.clone(), quatrelle_model::dates::Clock::new(NOW, 0));
    s.take_jobs();
    assert_eq!(s.draft_follow_ups.len(), 1, "read back");
    s.run("folder.open", &json!({"account": "sample", "folder": "Drafts"})).unwrap();
    let key = s.list.iter().find(|m| m.subject == "Budget").map(|m| m.key.clone()).expect("in Drafts");
    let raw = String::from_utf8_lossy(&s.store.as_ref().unwrap().read_body(&key).unwrap()).to_ascii_lowercase();
    assert!(!raw.contains("follow") && !raw.contains("x-quatrelle"), "nothing of it in the draft: {raw}");
    s.run("draft.edit", &json!({"key": key.to_id()})).unwrap();
    assert_eq!(s.compose.as_ref().and_then(|c| c.follow_up), Some(tomorrow(&s)), "opened with its follow-up");

    // Sent: watched, its copy flagged; the draft keeps none any more.
    s.run("compose.send", &json!({})).unwrap();
    assert_eq!(s.reply_watches.iter().map(|w| w.follow_up).collect::<Vec<_>>(), [tomorrow(&s)]);
    assert!(s.draft_follow_ups.is_empty(), "{:?}", s.draft_follow_ups);

    // A draft saved again without one opens without one.
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "sam@example.org", "subject": "Plans", "followUp": {"due": "tomorrow"}})).unwrap();
    s.run("compose.saveDraft", &json!({})).unwrap();
    assert_eq!(s.draft_follow_ups.len(), 1);
    s.run("compose.update", &json!({"followUp": false})).unwrap();
    s.run("compose.saveDraft", &json!({})).unwrap();
    assert!(s.draft_follow_ups.is_empty(), "{:?}", s.draft_follow_ups);

    // Discarded with one: it goes with the draft.
    s.run("compose.update", &json!({"followUp": {"due": "today"}})).unwrap();
    s.run("compose.saveDraft", &json!({})).unwrap();
    assert_eq!(s.draft_follow_ups.len(), 1);
    s.run("compose.discard", &json!({})).unwrap();
    assert!(s.draft_follow_ups.is_empty(), "{:?}", s.draft_follow_ups);
    done(s);
}

/// Waiting in the Outbox (Delay Delivery), taken back to be changed: it keeps its follow-up and
/// isn't watched under the Message-ID it would have gone with; sent again, it's watched under
/// the new one.
#[test]
fn a_follow_up_comes_back_out_of_the_outbox() {
    let (mut s, _) = account("follow-up-outbox");
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "sam@example.org", "subject": "Budget", "followUp": {"due": "tomorrow"}, "sendAfter": NOW + 3600}))
        .unwrap();
    s.run("compose.send", &json!({})).unwrap();
    assert!(s.compose.is_none());
    let first: Vec<String> = s.reply_watches.iter().map(|w| w.message_id.clone()).collect();
    assert_eq!(first.len(), 1, "watched as it waits");
    s.run("folder.outbox", &json!({})).unwrap();
    let queued = s.list.first().map(|m| m.key.clone()).unwrap();
    s.run("outbox.edit", &json!({"key": queued.to_id()})).unwrap();
    assert!(s.reply_watches.is_empty(), "it won't go under that Message-ID");
    assert_eq!(s.compose.as_ref().and_then(|c| c.follow_up), Some(tomorrow(&s)), "changed, it still has it");
    s.run("compose.send", &json!({})).unwrap();
    let again: Vec<String> = s.reply_watches.iter().map(|w| w.message_id.clone()).collect();
    assert_eq!(again.len(), 1);
    assert_ne!(again, first, "under the Message-ID it goes with now");
    done(s);
}

/// What's kept with drafts comes from the disk: what can't be one is left out as it's read.
#[test]
fn the_drafts_follow_ups_read_from_disk_are_sound() {
    let (s, _) = account("follow-up-draft-disk");
    let store = s.store.clone().unwrap();
    let read = json!([
        {"messageId": "ok@x.example", "followUp": {"due": 20_800}},
        {"messageId": "far@x.example", "followUp": {"due": i64::MAX}},
        {"messageId": " ", "followUp": {}},
        {"messageId": "<b@x.example>", "followUp": {}},
        {"followUp": {}},
    ]);
    std::fs::write(store.root().join(DRAFT_FOLLOW_UPS), read.to_string()).unwrap();
    let s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    // An entry without its id makes the whole list unreadable as one: set aside, read as none.
    assert!(s.draft_follow_ups.is_empty());
    let store = s.store.clone().unwrap();
    std::fs::write(store.root().join(DRAFT_FOLLOW_UPS), json!([read[0], read[1], read[2], read[3]]).to_string()).unwrap();
    let s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    assert_eq!(s.draft_follow_ups.iter().map(|d| d.message_id.as_str()).collect::<Vec<_>>(), ["ok@x.example"]);
    done(s);
}
