// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The named signatures' file (`signatures.json`) read as the hostile file it may be: the list
//! kept within its caps (each name once, on one line, each id once, each part to its length),
//! what's kept of each fit to be kept again as it is; and each one looked for in a text, never
//! past its end nor in the part that isn't the person's. The input is a text and the file's
//! bytes, split at the first line break.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_mime::rich::signatures::{self as sig, ReadSignatures};

fuzz_target!(|data: &[u8]| {
    let cut = data.iter().position(|b| *b == b'\n').unwrap_or(0);
    let (text, file) = data.split_at(cut);
    let text = String::from_utf8_lossy(text).replace('\\', "\n");
    let _ = sig::signature_name(&text);
    let Ok(ReadSignatures(list)) = serde_json::from_slice::<ReadSignatures>(file) else { return };
    assert!(list.len() <= sig::SIGNATURES_MAX);
    let chars = text.chars().count();
    for (i, s) in list.iter().enumerate() {
        assert!(!s.name.is_empty() && s.name.chars().count() <= sig::SIGNATURE_NAME_MAX, "{:?}", s.name);
        assert!(!s.name.chars().any(char::is_control), "{:?}", s.name);
        assert!(!s.text.trim().is_empty() && s.text.chars().count() <= sig::SIGNATURE_TEXT_MAX);
        assert_eq!(s.styles.chars.len(), s.text.chars().count());
        assert!(s.pictures.len() <= sig::SIGNATURE_PICTURES_MAX);
        assert!(s.pictures.iter().all(|p| p.mime.starts_with("image/") && p.data.len() <= sig::SIGNATURE_PICTURE_BYTES));
        for o in list.iter().take(i) {
            assert!(!sig::same_signature_name(&o.name, &s.name), "each name once");
            assert!(s.id.is_empty() || o.id != s.id, "each id once");
        }
        if !s.is_html() {
            assert!(s.clone().sound().is_some_and(|again| again.same_content(s)), "kept again as it is");
        }
        for end in [0, chars / 2, chars, usize::MAX] {
            if let Some(at) = sig::place(&text, &s.text, end) {
                assert!(at.start < at.end && at.end <= end.min(chars), "{at:?} in {end}");
            }
        }
    }
});
