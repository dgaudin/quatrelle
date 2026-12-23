// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Webex's answers about spaces, messages and people, as hostile JSON: what passes for an id is one step of
//! an address of its API and no more, and an address makes a link to the Webex application only when
//! nothing in it says more than who (`quatrelle_net::webex::fuzz_webex_answers`). Never a panic.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Err(broken) = quatrelle_net::webex::fuzz_webex_answers(data) {
        panic!("{broken}");
    }
});
