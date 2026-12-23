// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a Nextcloud server says of the messages it is to send later: never a panic, within the
//! model's bounds. Each has a number that can go into an address (1 to 20 digits), each once, a text
//! within what a message holds, and a time within the calendar, the soonest first; the line it
//! answers is one line.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::pim::talk::{LATERS_MAX, MAX_TEXT, later_id_ok};
use quatrelle_model::pim::teams::QUOTE_CHARS;
use quatrelle_net::nextcloud::laters_of;

fuzz_target!(|data: &[u8]| {
    let Ok(laters) = laters_of(data) else { return };
    assert!(laters.len() <= LATERS_MAX);
    for (i, l) in laters.iter().enumerate() {
        assert!(later_id_ok(&l.id), "{:?}", l.id);
        assert!(laters.iter().take(i).all(|m| m.id != l.id), "{:?} twice", l.id);
        assert!(l.text.chars().count() <= MAX_TEXT);
        assert!((0..=253_402_300_799).contains(&l.at), "{}", l.at);
        assert!(l.thread.is_none_or(|t| t > 0));
        assert!(l.answers.as_ref().is_none_or(|a| a.chars().count() <= QUOTE_CHARS && !a.chars().any(char::is_control)), "{:?}", l.answers);
    }
    assert!(laters.windows(2).all(|w| w[0].at <= w[1].at), "the soonest first");
});
