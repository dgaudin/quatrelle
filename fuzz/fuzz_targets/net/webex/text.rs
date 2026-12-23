// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A Webex message (its sender writes it) in its three forms, HTML, Markdown and plain text, split at NUL
//! bytes, then the ids of the people it mentions: read into its text, within its cap, with no picture
//! and no mention of anyone it doesn't say it mentions; then written as for sending, at most `LONGEST`
//! bytes, with no more mentions than were read, and read back with the same words. Never a panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_mime::rich::webex::{WebexBody, WebexText, webex_text, webex_write};
use quatrelle_model::pim::teams::MAX_BLOCKS;
use quatrelle_model::pim::webex::MAX_WRITTEN;
use quatrelle_model::pim::webex::assumed::{EVERYONE, LONGEST};

/// The words but the mentions', without white space nor what the readers use as marks of their own.
fn words(t: &WebexText) -> String {
    let own = |c: char| matches!(c, '\u{e000}'..='\u{e06f}' | '\u{f0000}'..='\u{f0fff}');
    let runs = t.body.blocks.iter().flat_map(|b| &b.runs).filter(|r| r.mention.is_none());
    runs.flat_map(|r| r.text.chars()).filter(|c| !c.is_whitespace() && !own(*c)).collect()
}

fuzz_target!(|data: &[u8]| {
    let parts: Vec<String> = data.splitn(4, |b| *b == 0).map(|p| String::from_utf8_lossy(p).into_owned()).collect();
    let part = |n: usize| parts.get(n).map(String::as_str).filter(|p| !p.is_empty());
    let people: Vec<String> = part(3).into_iter().flat_map(|p| p.split('\n')).map(str::to_string).take(50).collect();
    let everyone = data.len() % 2 == 1;
    for body in [
        WebexBody { html: part(0), markdown: part(1), text: part(2), people: &people, everyone },
        WebexBody { markdown: part(0), people: &people, everyone, ..WebexBody::default() },
        WebexBody { text: part(0), ..WebexBody::default() },
    ] {
        let read = webex_text(&body);
        let plain = read.body.plain();
        assert!(plain.len() <= MAX_WRITTEN, "{} bytes", plain.len());
        for m in &read.mentions {
            let who = m.user_id.as_deref().unwrap_or_default();
            assert!((everyone && who == EVERYONE) || people.iter().any(|p| p == who), "{who:?}");
        }
        for run in read.body.blocks.iter().flat_map(|b| &b.runs) {
            assert!(run.outside.is_none() && run.hosted.is_none() && run.attachment.is_none());
            assert!(run.mention.is_none_or(|id| read.mentions.iter().any(|m| m.id == id)));
        }
        let Ok(out) = webex_write(&read.body, &read.mentions) else { continue };
        assert!(out.words.len() <= LONGEST, "{} bytes", out.words.len());
        if !out.markdown {
            let again = webex_text(&WebexBody { text: Some(&out.words), ..WebexBody::default() });
            assert_eq!(again.body.plain(), plain);
            continue;
        }
        assert!(out.words.matches("<@").count() <= read.mentions.len(), "{}", out.words);
        let whose: Vec<String> = read.mentions.iter().filter_map(|m| m.user_id.clone()).collect();
        let again = webex_text(&WebexBody { markdown: Some(&out.words), people: &whose, everyone: true, ..WebexBody::default() });
        // A mention by an id Webex couldn't have given went as its words.
        let usable = whose.iter().all(|id| quatrelle_model::pim::webex::webex_id_ok(id));
        if usable && again.body.blocks.len() < MAX_BLOCKS {
            assert_eq!(words(&again), words(&read), "{}", out.words);
            assert_eq!(again.mentions.len(), read.mentions.len(), "{}", out.words);
        }
    }
});
