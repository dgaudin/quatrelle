// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A hostile contacts CSV, and the cards it yields written and read again: the file says the same
//! once more of every card it can hold whole, and gives no spreadsheet a formula, wherever that
//! one cuts it.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::vcard;

fuzz_target!(|data: &[u8]| {
    let Some(read) = vcard::csv::read_on(data, Some((2026, 12, 25))) else { return };
    let cards = read.cards.iter().filter(|card| vcard::csv::whole(card)).take(16).cloned().collect::<Vec<_>>();
    let written = vcard::csv::write(&cards);
    let again = vcard::csv::read(written.as_bytes()).expect("our own columns are known");
    assert_eq!((again.cards.len(), again.unread), (cards.len(), 0), "nobody is lost");
    assert!(again.ignored.is_empty(), "nor any column: {:?}", again.ignored);
    assert_eq!(vcard::csv::write(&again.cards), written);
    for cell in written.trim_start_matches('\u{feff}').split([';', '\t', '\r', '\n']) {
        let cell = cell.trim_start_matches(['"', ' ']).trim_end_matches('"');
        assert!(!cell.starts_with(['=', '@']), "{cell:?}");
        assert!(!(cell.starts_with(['+', '-']) && cell.contains(['=', '|', '[', '"', '\\'])), "{cell:?}");
    }
});
