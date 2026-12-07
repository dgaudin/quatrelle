// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The subjects changed here (`edited-subjects.json`, an account's document) read as the hostile
//! file it may be: no further than its cap, at most the most kept, each message once and named
//! within bounds, each subject on one line without control characters and within its length;
//! written again under its cap and read back the same.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::organize::edited_subjects::{EDITED_BYTES, EDITED_MAX, MESSAGE_BYTES, SUBJECT_CHARS, fitting, read_edited, sound_edited};

fuzz_target!(|data: &[u8]| {
    let kept = read_edited(data);
    assert!(kept.len() <= EDITED_MAX);
    let mut seen = std::collections::HashSet::new();
    for e in &kept {
        assert!(e.sound(), "{e:?}");
        assert!(!e.message.trim().is_empty() && e.message.len() <= MESSAGE_BYTES, "{e:?}");
        for s in [&e.subject, &e.before] {
            assert!(s.chars().count() <= SUBJECT_CHARS, "{e:?}");
            assert!(!s.chars().any(|c| c.is_control() || c == '\u{2028}' || c == '\u{2029}'), "{e:?}");
        }
        assert!(seen.insert(e.message.clone()), "{} twice", e.message);
    }
    assert_eq!(sound_edited(kept.clone()), kept, "read again, the same");
    let written = fitting(kept);
    let bytes = serde_json::to_vec(&written).unwrap_or_default();
    assert!(u64::try_from(bytes.len()).unwrap_or(u64::MAX) <= EDITED_BYTES);
    assert_eq!(read_edited(&bytes), written, "written, then read back the same");
});
