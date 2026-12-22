// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a Nextcloud server says of its directory and of the people of a conversation: never a
//! panic, within the model's bounds, never anyone without an id or a number.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::pim::talk::{FOUND_MAX, MEMBERS_MAX, pick_ok};
use quatrelle_net::nextcloud::{found_of, members_of};

fuzz_target!(|data: &[u8]| {
    if let Ok(found) = found_of(data) {
        assert!(found.len() <= FOUND_MAX);
        assert!(found.iter().all(pick_ok), "{found:?}");
    }
    if let Ok((people, _)) = members_of(data, "ana") {
        assert!(people.len() <= MEMBERS_MAX);
        assert!(people.iter().all(|p| p.attendee >= 1 && !p.id.is_empty()), "{people:?}");
    }
});
