// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A move between two mailboxes the server won't make (gap 4), its answers read as hostile XML:
//! the message read to be copied (`GetItem` with its source, read state, date of arrival and
//! Message-ID, its categories and marks) and the copies a folder has of it (`FindItem` by
//! `InternetMessageId`). Never a panic: a source is never empty, the date, the Message-ID, the
//! categories and the marks go back to the server only as plain text within their limits, the
//! copies listed stay within their cap, each with an id.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_net::ews;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let root = ews::parse(&text);
    for m in ews::messages(&root) {
        if let Ok(source) = ews::copy_source_read(m) {
            assert!(!source.raw.is_empty());
            if let Some(t) = &source.received {
                assert!(!t.is_empty() && t.len() <= 40 && t.chars().all(|c| c.is_ascii_digit() || "-:TZ.+".contains(c)), "{t:?}");
            }
            if let Some(mid) = &source.message_id {
                assert!(mid.len() <= 998 && !mid.chars().any(char::is_control), "{mid:?}");
                assert!(!mid.trim_matches(['<', '>']).trim().is_empty(), "{mid:?}");
            }
            assert!(source.categories.len() <= 100, "{} categories", source.categories.len());
            let plain = |t: &str| !t.trim().is_empty() && t.chars().count() <= 255 && !t.chars().any(char::is_control);
            assert!(source.categories.iter().all(|c| plain(c.as_str())), "{:?}", source.categories);
            assert!(source.marks.len() <= 11 && source.marks.iter().all(|(_, v)| plain(v.as_str())), "{:?}", source.marks);
        }
        let copies = ews::copies_listed(m);
        assert!(copies.len() <= ews::COPIES_LOOKED_AT, "{} copies", copies.len());
        assert!(copies.iter().all(|(id, _)| !id.is_empty()));
    }
});
