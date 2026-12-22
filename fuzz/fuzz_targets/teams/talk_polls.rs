// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a Nextcloud server says of a poll: never a panic, within the model's bounds.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::pim::talk::{POLL_ANSWER, POLL_NAMES, POLL_OPTIONS_READ, POLL_QUESTION};
use quatrelle_net::nextcloud::poll_of;

fuzz_target!(|data: &[u8]| {
    let Ok(p) = poll_of(data) else { return };
    assert!(p.id > 0, "{}", p.id);
    assert!(p.question.chars().count() <= POLL_QUESTION);
    assert!(p.options.len() <= POLL_OPTIONS_READ && p.options.iter().all(|o| o.chars().count() <= POLL_ANSWER));
    assert!(p.details.len() <= POLL_NAMES);
});
