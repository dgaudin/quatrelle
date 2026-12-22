// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a Nextcloud server says of its directory and of the people of a conversation: never a
//! panic, within the model's bounds, never anyone without an id or a number.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::pim::talk::{FOUND_MAX, MAX_NAME, MEMBERS_MAX, pick_ok};
use quatrelle_model::pim::teams::short_line;
use quatrelle_net::nextcloud::{found_of, members_begun, members_of};

fuzz_target!(|data: &[u8]| {
    if let Ok(found) = found_of(data) {
        assert!(found.len() <= FOUND_MAX);
        assert!(found.iter().all(pick_ok), "{found:?}");
        let twice = |i: usize| found.iter().take(i).any(|f| found.get(i).is_some_and(|p| f.is(p.source, &p.id)));
        assert!(!(0..found.len()).any(twice), "{found:?}");
    }
    for (people, _) in [members_of(data, "ana"), members_begun(data, "ana")].into_iter().flatten() {
        assert!(people.len() <= MEMBERS_MAX);
        assert!(people.iter().all(|p| p.attendee >= 1 && !p.id.is_empty()), "{people:?}");
        assert!(people.iter().all(|p| short_line(&p.name, MAX_NAME) == p.name), "{people:?}");
    }
});
