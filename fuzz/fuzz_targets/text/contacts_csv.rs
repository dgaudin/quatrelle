// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A hostile contacts CSV, and the cards it yields written and read again.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::vcard;

fuzz_target!(|data: &[u8]| {
    if let Some(read) = vcard::csv::read(data) {
        let cards = read.cards.iter().take(16).cloned().collect::<Vec<_>>();
        let written = vcard::csv::write(&cards);
        let _ = vcard::csv::read(written.as_bytes());
    }
});
