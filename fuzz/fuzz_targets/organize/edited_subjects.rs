// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The subjects changed here (`edited-subjects.json`, an account's document) read as the hostile
//! file it may be, the way the session reads it (the account's document within its cap, then
//! made sound): no further than its cap, at most the most kept, each message once and named
//! within bounds, each subject on one line without control characters and within its length;
//! written again under its cap and read back the same. The same bytes as the tries of subject
//! changes (`subject-tries.json`): a try is found only when sound, and noted then forgotten.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_jmap::{SUBJECT_TRIES, SubjectTry, forget_subject_try, note_subject_try, subject_try};
use quatrelle_model::MessageKey;
use quatrelle_model::organize::edited_subjects::{
    EDITED_BYTES, EDITED_MAX, EDITED_SUBJECTS, EditedSubject, MESSAGE_BYTES, SUBJECT_CHARS, fitting, read_edited, sound_edited,
};
use quatrelle_store::Store;

fuzz_target!(|data: &[u8]| {
    let store = Store::memory_from(vec![(format!("a1/{EDITED_SUBJECTS}"), data.to_vec()), (format!("a1/{SUBJECT_TRIES}"), data.to_vec())]);
    // As the session reads it.
    let kept = store.load_account_doc_within::<Vec<EditedSubject>>("a1", EDITED_SUBJECTS, EDITED_BYTES).map(sound_edited).unwrap_or_default();
    assert_eq!(read_edited(data), kept, "read the same both ways");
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

    // The tries of subject changes, from the same bytes.
    let key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 7 };
    if let Some(t) = subject_try(&store, &key, "Paid") {
        assert!(t.key == key && t.subject == "Paid" && !t.message_id.is_empty() && t.message_id.len() <= MESSAGE_BYTES, "{t:?}");
    }
    let noted = SubjectTry { key: key.clone(), subject: "Paid".into(), message_id: "m@studio.example".into(), since: 3, before: Vec::new() };
    note_subject_try(&store, noted.clone());
    assert_eq!(subject_try(&store, &key, "Paid"), Some(noted), "noted, then found");
    forget_subject_try(&store, &key, "Paid");
    assert_eq!(subject_try(&store, &key, "Paid"), None, "forgotten");
});
