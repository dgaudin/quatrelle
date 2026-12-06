// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The follow-ups of mail sent (`reply-watches.json`) and of drafts (`draft-follow-ups.json`)
//! read as the hostile files they may be: never more than their cap, each Message-ID once, as
//! one is kept (no brackets, whitespace or control characters, bounded), days and reminders
//! within range; and the ids a message names as the ones it answers, bounded. The input is the
//! file's bytes; its text is also read as a message's `References`.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::organize::sent_follow_up::{
    DraftFollowUp, REFERENCES_READ, ReplyWatch, WATCHES_MAX, answered_ids, sound_drafts, sound_id, sound_watches,
};

fuzz_target!(|data: &[u8]| {
    if let Ok(read) = serde_json::from_slice::<Vec<ReplyWatch>>(data) {
        let kept = sound_watches(read);
        assert!(kept.len() <= WATCHES_MAX);
        let mut seen = std::collections::HashSet::new();
        for w in &kept {
            assert!(w.sound() && sound_id(&w.message_id), "{w:?}");
            assert!(!w.message_id.chars().any(|c| c.is_control() || c.is_whitespace()), "{w:?}");
            assert!(seen.insert(w.message_id.clone()), "{} twice", w.message_id);
            let _ = w.let_go_at();
        }
        assert_eq!(sound_watches(kept.clone()), kept, "read again, the same");
    }
    if let Ok(read) = serde_json::from_slice::<Vec<DraftFollowUp>>(data) {
        let kept = sound_drafts(read);
        assert!(kept.len() <= WATCHES_MAX);
        assert!(kept.iter().all(|d| d.sound() && sound_id(&d.message_id)));
    }
    let text = String::from_utf8_lossy(data);
    let refs: Vec<String> = text.split_whitespace().take(10_000).map(str::to_string).collect();
    let first = refs.first().map(String::as_str).unwrap_or_default();
    assert!(answered_ids(first, &refs).count() <= REFERENCES_READ + 1);
});
