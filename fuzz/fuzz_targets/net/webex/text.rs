// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A Webex message (its sender writes it) in its three forms, HTML, Markdown and plain text, split at NUL
//! bytes, then the ids of the people it mentions: read into its text, within its cap; then written as
//! for sending, at most `LONGEST` bytes, and read back with the same words. Never a panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_mime::rich::webex::{WebexBody, webex_text, webex_write};
use quatrelle_model::pim::webex::MAX_WRITTEN;
use quatrelle_model::pim::webex::assumed::LONGEST;

fuzz_target!(|data: &[u8]| {
    let parts: Vec<String> = data.splitn(4, |b| *b == 0).map(|p| String::from_utf8_lossy(p).into_owned()).collect();
    let part = |n: usize| parts.get(n).map(String::as_str).filter(|p| !p.is_empty());
    let people: Vec<String> = part(3).into_iter().flat_map(|p| p.split('\n')).map(str::to_string).take(50).collect();
    for body in [
        WebexBody { html: part(0), markdown: part(1), text: part(2), people: &people, everyone: data.len() % 2 == 1 },
        WebexBody { text: part(0), ..WebexBody::default() },
    ] {
        let read = webex_text(&body);
        assert!(read.body.plain().len() <= MAX_WRITTEN, "{} bytes", read.body.plain().len());
        let Ok(out) = webex_write(&read.body, &read.mentions) else { continue };
        assert!(out.words.len() <= LONGEST, "{} bytes", out.words.len());
        if !out.markdown {
            let again = webex_text(&WebexBody { text: Some(&out.words), ..WebexBody::default() });
            assert_eq!(again.body.plain(), read.body.plain());
        }
    }
});
