// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The Teams settings kept on this computer (`TeamsLocal-<8 hex>.quatrelle`), read back as a
//! hostile file: its identity, conversations' records under their keys or another's, past their
//! bounds; changed, read back again, forgotten and deleted. Never a panic, and what's read back
//! within its bounds.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Err(broken) = quatrelle_net::teams::fuzz_teams_local(data) {
        panic!("{broken}");
    }
});
