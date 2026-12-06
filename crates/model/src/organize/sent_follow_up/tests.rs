// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The follow-ups of mail sent and of drafts, read back from the disk.

use super::*;
use proptest::prelude::*;

fn watch(id: &str, since: i64) -> ReplyWatch {
    ReplyWatch { account: "a1".into(), message_id: id.into(), follow_up: SentFollowUp::default(), flagged: false, since }
}

#[test]
fn what_cant_be_a_follow_up_is_left_out() {
    let day = days_from_civil(2026, 12, 7);
    let good = ReplyWatch { follow_up: SentFollowUp { due: Some(day), reminder: Some(day * 86_400 + 9 * 3600) }, ..watch("a@x.example", 1) };
    let read = vec![
        good.clone(),
        watch("", 1),
        watch("<b@x.example>", 1),
        watch("c @x.example", 1),
        watch("d\r@x.example", 1),
        watch(&"e".repeat(999), 1),
        ReplyWatch { account: String::new(), ..watch("f@x.example", 1) },
        ReplyWatch { account: "a\u{7}".into(), ..watch("g@x.example", 1) },
        watch("h@x.example", -1),
        ReplyWatch { follow_up: SentFollowUp { due: Some(i64::MAX), reminder: None }, ..watch("i@x.example", 1) },
        ReplyWatch { follow_up: SentFollowUp { due: None, reminder: Some(-5) }, ..watch("j@x.example", 1) },
        ReplyWatch { follow_up: SentFollowUp { due: Some(days_from_civil(1500, 1, 1)), reminder: None }, ..watch("k@x.example", 1) },
    ];
    assert_eq!(sound_watches(read), vec![good]);
    let drafts = vec![
        DraftFollowUp { message_id: "d@x.example".into(), follow_up: SentFollowUp { due: Some(day), reminder: None } },
        DraftFollowUp { message_id: "<d2@x.example>".into(), follow_up: SentFollowUp::default() },
        DraftFollowUp { message_id: "d3@x.example".into(), follow_up: SentFollowUp { due: None, reminder: Some(i64::MIN) } },
    ];
    assert_eq!(sound_drafts(drafts).len(), 1);
}

#[test]
fn the_newest_are_kept_each_once() {
    let mut read: Vec<ReplyWatch> = (0..WATCHES_MAX + 20).map(|i| watch(&format!("m{i}@x.example"), i as i64)).collect();
    read.push(watch("m3@x.example", 99_999));
    let kept = sound_watches(read);
    assert_eq!(kept.len(), WATCHES_MAX);
    assert_eq!(kept.last().map(|w| w.since), Some(99_999), "the last one read under an id is kept");
    assert_eq!(kept.iter().filter(|w| w.message_id == "m3@x.example").count(), 1);
    assert!(kept.iter().all(|w| w.message_id != "m0@x.example"), "the oldest go");
}

#[test]
fn a_watch_is_let_go_sixty_days_after_it_went_or_was_due() {
    let w = watch("a@x.example", 1_000_000);
    assert_eq!(w.let_go_at(), 1_000_000 + 60 * 86_400);
    let due = 1_000_000 / 86_400 + 30;
    let w = ReplyWatch { follow_up: SentFollowUp { due: Some(due), reminder: None }, ..w };
    assert_eq!(w.let_go_at(), due * 86_400 + 60 * 86_400);
}

#[test]
fn a_reply_names_only_its_nearest_references() {
    let refs: Vec<String> = (0..REFERENCES_READ + 50).map(|i| format!("r{i}@x.example")).collect();
    let ids: Vec<&str> = answered_ids("p@x.example", &refs).collect();
    assert_eq!(ids.len(), REFERENCES_READ + 1);
    assert_eq!(ids.first(), Some(&"p@x.example"));
    assert!(!ids.contains(&"r0@x.example") && ids.contains(&"r149@x.example"));
    assert_eq!(answered_ids("", &[]).count(), 0);
}

fn arb_follow_up() -> impl Strategy<Value = SentFollowUp> {
    let days = days_from_civil(1601, 1, 1)..=days_from_civil(9999, 12, 31);
    let times = 0..=days_from_civil(9999, 12, 31) * 86_400;
    (proptest::option::of(days), proptest::option::of(times)).prop_map(|(due, reminder)| SentFollowUp { due, reminder })
}

fn arb_id() -> impl Strategy<Value = String> {
    "[a-zA-Z0-9.$%_-]{1,40}@[a-z0-9.-]{1,30}"
}

proptest! {
    /// The watches kept are read back as they were written.
    #[test]
    fn reply_watches_survive_the_disk(
        list in proptest::collection::vec((arb_id(), arb_follow_up(), any::<bool>(), 0i64..4_000_000_000), 0..30)
    ) {
        let written = sound_watches(
            list.into_iter().map(|(id, f, flagged, since)| ReplyWatch { account: "a1".into(), message_id: id, follow_up: f, flagged, since }).collect(),
        );
        let json = serde_json::to_vec(&written).unwrap_or_default();
        let read: Vec<ReplyWatch> = serde_json::from_slice(&json).unwrap_or_default();
        prop_assert_eq!(sound_watches(read), written);
    }

    /// The drafts' follow-ups are read back as they were written.
    #[test]
    fn draft_follow_ups_survive_the_disk(list in proptest::collection::vec((arb_id(), arb_follow_up()), 0..30)) {
        let written = sound_drafts(list.into_iter().map(|(message_id, follow_up)| DraftFollowUp { message_id, follow_up }).collect());
        let json = serde_json::to_vec(&written).unwrap_or_default();
        let read: Vec<DraftFollowUp> = serde_json::from_slice(&json).unwrap_or_default();
        prop_assert_eq!(sound_drafts(read), written);
    }
}
