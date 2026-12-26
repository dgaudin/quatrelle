// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a message says of its sending, read as hostile: the options a draft's copy keeps
//! (`X-Quatrelle-Options`: a time within range, voting buttons and a folder on one line, bounded),
//! written into a draft again and read back the same; its `Sensitivity` and `Expires`; and a
//! delivery report (RFC 3464) or a read receipt (RFC 8098), its ids and recipients bounded, each on one line. The input is a
//! message's bytes.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_mime::{MAX_IDS, MAX_REPORTED, delivery_report, draft_options, read_receipt, sent_says, with_draft_options, written_properties};
use quatrelle_model::{SentCopy, expiry};

const DRAFT: &[u8] = b"From: Me <me@x.example>\r\nSubject: Plans\r\n\r\nHi\r\n";

fuzz_target!(|data: &[u8]| {
    let kept = draft_options(data);
    assert_eq!(expiry(kept.send_after), kept.send_after);
    assert!(kept.voting.chars().count() <= 1_000 && !kept.voting.chars().any(char::is_control));
    if let SentCopy::Folder(path) = &kept.send.copy {
        assert!(!path.trim().is_empty() && path.chars().count() <= 1_000 && !path.chars().any(char::is_control));
    }
    assert_eq!(draft_options(&with_draft_options(DRAFT.to_vec(), &kept)), kept);
    let (_, expires) = written_properties(data);
    assert_eq!(expiry(expires), expires);
    let _ = sent_says(data);
    for r in [delivery_report(data), read_receipt(data)].into_iter().flatten() {
        assert!(r.ids.len() <= MAX_IDS && r.recipients.len() <= MAX_REPORTED);
        assert!(r.ids.iter().all(|id| !id.is_empty() && !id.chars().any(|c| c.is_control() || c.is_whitespace())), "{:?}", r.ids);
        assert!(r.recipients.iter().all(|r| !r.address.is_empty() && r.address.chars().count() <= 320 && !r.address.chars().any(char::is_control)));
    }
});
