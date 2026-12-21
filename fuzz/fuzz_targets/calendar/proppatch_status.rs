// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! How a CalDAV server says a work time written went (a `PROPPATCH`'s multistatus), as hostile
//! XML: never a panic; done only when it gives a status and every one is 2xx, else the first that
//! isn't, a refusal (403, 405) first, or 207 when it gives none. And a multistatus made from the
//! input's codes reads as those codes say.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_net::dav::proppatch_status;

/// What the codes say, as the multistatus giving them should be read.
fn expected(codes: &[u16]) -> Result<(), u16> {
    if let Some(refused) = codes.iter().find(|c| matches!(c, 403 | 405)) {
        return Err(*refused);
    }
    match codes.iter().find(|c| !(200..300).contains(*c)) {
        Some(c) => Err(*c),
        None if codes.is_empty() => Err(207),
        None => Ok(()),
    }
}

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    match proppatch_status(&text) {
        Ok(()) => assert!(text.to_ascii_lowercase().contains("status"), "done with no status given"),
        Err(c) => assert!(c == 207 || !(200..300).contains(&c), "{c} isn't a failure"),
    }
    // The input's bytes as codes (100 to 599), each a propstat's or a response's own status.
    let codes: Vec<u16> = data.chunks(2).take(12).map(|c| 100 + u16::from_le_bytes([c[0], c.get(1).copied().unwrap_or(0)]) % 500).collect();
    let mut xml = String::from("<?xml version=\"1.0\"?><d:multistatus xmlns:d=\"DAV:\">");
    for (i, code) in codes.iter().enumerate() {
        let status = format!("<d:status>HTTP/1.1 {code} X</d:status>");
        if i % 3 == 2 {
            xml.push_str(&format!("<d:response><d:href>/inbox/</d:href>{status}</d:response>"));
        } else {
            xml.push_str(&format!("<d:response><d:href>/inbox/</d:href><d:propstat><d:prop/>{status}</d:propstat></d:response>"));
        }
    }
    xml.push_str("</d:multistatus>");
    assert_eq!(proppatch_status(&xml), expected(&codes), "{xml}");
});
