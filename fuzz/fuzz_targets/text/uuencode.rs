// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Files written into a message's text with uuencode: read from the text alone, and as a plain
//! text message's text (listed, their bytes taken out, the text shown without them, and counted
//! for search).
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_mime as mime;

fuzz_target!(|input: &[u8]| {
    let text = String::from_utf8_lossy(input);
    let _ = mime::uuencoded_files(&text);
    let mut raw = b"From: a@b.example\r\nSubject: x\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n".to_vec();
    raw.extend(input);
    if let Some(p) = mime::parse(&raw) {
        for i in 0..p.attachments.len().min(8) {
            let _ = mime::attachment_data(&raw, i);
        }
    }
    let _ = mime::search_text(&raw);
});
