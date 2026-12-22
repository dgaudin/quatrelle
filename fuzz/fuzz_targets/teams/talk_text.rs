// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A Talk message's text and rich objects (strangers' words) read into a chat text: never a
//! panic, the text and the objects within their caps, links only to the web, one shared file for
//! each object, every mention a run of the text.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_mime::rich::talk::talk_text;
use quatrelle_model::pim::talk::{MAX_OBJECTS, MAX_TEXT, POLL_QUESTION, RichObject, poll_number};
use quatrelle_model::pim::teams::Attachment;

fuzz_target!(|data: &[u8]| {
    let all = String::from_utf8_lossy(data);
    // The first byte says how many objects and whether it is Markdown; the rest is cut in pieces
    // at the NUL bytes: the first is the message, the others make the objects' fields.
    let head = data.first().copied().unwrap_or(0);
    let markdown = head & 1 == 1;
    let mut pieces = all.split('\0');
    let message = pieces.next().unwrap_or("");
    let rest: Vec<&str> = pieces.collect();
    let kinds = ["user", "file", "call", "guest", "other", "talk-poll"];
    let objects: Vec<RichObject> = rest
        .chunks(3)
        .take(usize::from(head >> 1) % (MAX_OBJECTS + 8))
        .enumerate()
        .map(|(i, c)| RichObject {
            key: c.first().unwrap_or(&"k").to_string(),
            kind: kinds[i % kinds.len()].to_string(),
            id: c.get(1).unwrap_or(&"1").to_string(),
            name: c.get(2).unwrap_or(&"n").to_string(),
            path: c.get(1).map(|p| p.to_string()),
            link: c.get(2).map(|p| p.to_string()),
            ..RichObject::default()
        })
        .collect();
    let t = talk_text(message, &objects, markdown);
    // Names add to the text, but each is one short line: the text stays within a bound.
    assert!(t.body.blocks.len() <= MAX_TEXT + 1);
    let runs: Vec<_> = t.body.blocks.iter().flat_map(|b| b.runs.iter()).collect();
    for run in &runs {
        if let Some(link) = &run.link {
            // A scheme is read in any case (RFC 3986 § 3.1): `hTtps://` is as good as `https://`.
            let scheme = link.get(..8).unwrap_or(link).to_ascii_lowercase();
            assert!(scheme.starts_with("http://") || scheme.starts_with("https://"), "link {link:?}");
        }
        if let Some(m) = run.mention {
            assert!(t.mentions.iter().any(|x| x.id == m), "mention {m}");
        }
    }
    assert!(t.files.len() <= MAX_OBJECTS);
    for f in &t.files {
        match f {
            Attachment::Shared { link: Some(l), .. } => assert!(l.to_ascii_lowercase().starts_with("http"), "file link {l:?}"),
            // Its number goes into an address.
            Attachment::Poll { id, question } => {
                assert!(poll_number(id).is_some(), "poll {id:?}");
                assert!(question.chars().count() <= POLL_QUESTION);
            }
            _ => {}
        }
    }
});
