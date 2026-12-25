// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A big address book written: a card at a time, and refused past the longest file.

use quatrelle_model::dates::Clock;
use quatrelle_model::vcard::Typed;

use super::*;

/// What is written, thrown away: how much, and the most at once.
#[derive(Default)]
struct Drain {
    all: usize,
    once: usize,
}

impl Write for Drain {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.all += bytes.len();
        self.once = self.once.max(bytes.len());
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Twenty thousand contacts with their pictures: never more than one card at once, and an error
/// rather than a file longer than is read back.
#[test]
fn a_big_address_book_is_written_a_card_at_a_time() {
    let mut s = Session::open(None, Clock::new(1_790_000_000, 0));
    let picture = vec![7u8; 4_000];
    for n in 0..20_000 {
        let mut card = Card {
            uid: format!("u{n}"),
            name: format!("Bulk {n}"),
            emails: vec![Typed { value: format!("b{n}@example.com"), kind: String::new() }],
            ..Default::default()
        };
        card.set_photo(Some(("png", &picture)));
        s.pim_mut("a").cards.push(StoredCard { book: LOCAL.into(), card, ..Default::default() });
    }
    let started = std::time::Instant::now();
    let mut drain = Drain::default();
    let said = s.write_contacts_vcf("", None, None, &mut drain).unwrap();
    println!("ÉCRIT {} Mo en {:?}, {} octets au plus à la fois", drain.all >> 20, started.elapsed(), drain.once);
    assert_eq!((said.contacts, said.bytes as usize), (20_000, drain.all));
    assert!(drain.all > 100 << 20 && drain.once < 10_000, "{} in all, {} at once", drain.all, drain.once);
    assert!(started.elapsed() < std::time::Duration::from_secs(60), "took {:?}", started.elapsed());

    let mut drain = Drain::default();
    let bounded = Bounded { file: &mut drain, written: 0, most: 1 << 20 };
    let refused = s.write_vcf_within("", (None, None), bounded).unwrap_err().to_string();
    assert!(refused.ends_with(TOO_LONG) && TOO_LONG.contains("256 MB") && MAX_CONTACTS_FILE == 256 << 20, "{refused}");
    assert!(drain.all <= 1 << 20);
    // One address book at a time, or a search, is less.
    assert_eq!(s.write_contacts_vcf("Bulk 1999", None, None, &mut Drain::default()).unwrap().contacts, 11);
}
