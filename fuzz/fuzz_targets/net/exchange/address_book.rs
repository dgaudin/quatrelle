// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The organisation's address book, what a server answers and what's on the disk read as hostile.
//! The input's first byte says what the rest is read as: NSPI's `Bind`, `QueryRows` and
//! `SeekEntries`, where Autodiscover says the address books are, the offline copy's list, its
//! file as it comes and unpacked (put in a block with the right checksum, which a fuzzer
//! wouldn't find), the copy kept here, and Exchange's people and cards. Never a panic, never a
//! name that turns the line round, and everything within its bounds.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::addr::directory::book::{Book, BookFile};
use quatrelle_model::addr::directory::{Colleague, MAX_REPORTS};
use quatrelle_net::mapi::{discover, nspi::table};
use quatrelle_net::{ews, oab};

const EWS: &str = "https://mail.example.com/EWS/Exchange.asmx";

fn plain(c: &Colleague) {
    for text in [&c.name, &c.address, &c.title, &c.department, &c.office, &c.phone, &c.mobile, &c.company] {
        assert!(!text.chars().any(|c| c.is_control() || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')), "{text:?}");
        assert!(text.chars().count() <= 1_000, "{} characters", text.chars().count());
    }
}

/// A copy opened: every line is someone, and what's searched is found within the most asked.
fn opened(file: BookFile, query: &str) {
    let book = Book::from(file);
    for i in 0..book.len().min(200) {
        plain(&book.get(i).expect("a line that says no one"));
    }
    assert!(book.get(book.len()).is_none());
    let (found, _) = book.find(query, 50);
    assert!(found.len() <= 50);
    found.iter().for_each(plain);
    let _ = book.by_address(query);
}

/// CRC-32 before its last inversion, as the offline copy has it.
fn sum(data: &[u8]) -> u32 {
    data.iter().fold(u32::MAX, |crc, b| (0..8).fold(crc ^ u32::from(*b), |c, _| if c & 1 == 1 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 }))
}

fuzz_target!(|data: &[u8]| {
    let Some((kind, rest)) = data.split_first() else { return };
    let text = String::from_utf8_lossy(rest);
    match kind % 10 {
        0 => assert!(table::bound(rest).is_err() || rest.starts_with(&[0; 4])),
        1 => {
            if let Ok((_, people)) = table::rows(rest) {
                assert!(people.len() <= rest.len(), "more people than bytes");
                people.iter().for_each(plain);
            }
        }
        2 => {
            let _ = table::sought(rest);
        }
        3 => {
            if let Ok(url) = discover::address_book(EWS, &text) {
                assert!(url.starts_with("https://mail.example.com/mapi/nspi/?MailboxId="), "asked elsewhere: {url}");
            }
            if let Some(url) = oab::address(EWS, &text) {
                assert!(url.starts_with("https://mail.example.com/OAB/") && !url.contains(".."), "asked elsewhere: {url}");
            }
        }
        4 => {
            if let Some(full) = oab::manifest(&text) {
                assert!(!full.file.contains(['/', '\\', '%', '?']) && full.size > 0, "{full:?}");
            }
        }
        5 => {
            if let Ok(file) = oab::read(rest) {
                opened(file, "a");
            }
        }
        6 => {
            let Ok(n) = u32::try_from(rest.len()) else { return };
            let head = [3, 1, n.max(1), n, 0, n, n, sum(rest)];
            let packed: Vec<u8> = head.into_iter().flat_map(u32::to_le_bytes).chain(rest.iter().copied()).collect();
            if let Ok(file) = oab::read(&packed) {
                opened(file, "a");
            }
        }
        7 => {
            let (query, text) = text.split_once('\n').unwrap_or(("", &text));
            opened(BookFile { seq: 1, taken: 0, text: text.to_string() }, query);
        }
        8 => {
            let (people, _) = ews::colleagues_of(&ews::parse(&text));
            people.iter().for_each(plain);
        }
        _ => {
            if let Some(card) = ews::card_of(&ews::parse(&text), "ana@example.com") {
                plain(&card.who);
                assert!(card.reports.len() <= MAX_REPORTS);
            }
        }
    }
});
