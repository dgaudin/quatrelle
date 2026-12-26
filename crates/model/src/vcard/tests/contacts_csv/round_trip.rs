// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Property test: every card in the CSV projection survives our writer and reader unchanged.

use super::*;
use proptest::prelude::*;

const NOTE_CHARS: &[char] = &['a', 'Z', '0', ' ', 'é', ',', ';', '"', '\\', '\'', '=', '+', '-', '@', '\t', '\r', '\n', '(', ')'];
const DATES: &[&str] = &["", "1980-04-03", "--02-29", "2000-02-29", "1999-12-31"];

/// Any text on one line, but for what Google puts between two values (` ::: `): it's read as two.
fn ascii() -> impl Strategy<Value = String> {
    "[ -~]{0,32}".prop_map(|text| text.replace(":::", "::"))
}

fn address_of_someone() -> impl Strategy<Value = String> {
    "[a-z0-9.+=_-]{1,12}@[a-z0-9]{1,8}\\.example"
}

fn category() -> impl Strategy<Value = String> {
    "[A-Za-z0-9 ,;:\"=-]{0,16}"
}

fn note() -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(NOTE_CHARS), 0..64).prop_map(|v| v.into_iter().collect::<String>().trim_end().to_string())
}

fn typed(values: Vec<String>, kind: &str) -> Vec<Typed> {
    values.into_iter().filter(|value| !value.trim().is_empty()).map(|value| Typed { value, kind: kind.into() }).collect()
}

fn address(kind: &'static str) -> impl Strategy<Value = PostalAddress> {
    (ascii(), ascii(), ascii(), ascii(), ascii()).prop_map(move |(street, city, region, postcode, country)| PostalAddress {
        kind: kind.into(),
        street,
        city,
        region,
        postcode,
        country,
    })
}

fn cards() -> impl Strategy<Value = Card> {
    (
        (ascii(), ascii(), ascii()),
        (ascii(), ascii(), ascii()),
        (ascii(), ascii(), ascii(), ascii()),
        (ascii(), ascii(), ascii(), ascii(), ascii()),
        prop::collection::vec(address_of_someone(), 0..6),
        (
            prop::collection::vec(ascii(), 0..3),
            prop::collection::vec(ascii(), 0..4),
            prop::collection::vec(ascii(), 0..3),
            prop::collection::vec(ascii(), 0..4),
            prop::collection::vec(ascii(), 0..2),
            prop::collection::vec(ascii(), 0..7),
        ),
        prop::collection::vec(ascii(), 0..2),
        (address("work"), address("home"), address("")),
        prop::collection::vec(category(), 0..4),
        prop::sample::select(DATES),
        prop::sample::select(DATES),
        note(),
    )
        .prop_map(
            |(
                (name, given, family),
                (additional, prefix, suffix),
                (org, department, title, profession),
                (office, manager, assistant, nickname, spouse),
                email_values,
                (home, work, cell, fax, pager, other),
                web_values,
                (work_address, home_address, other_address),
                categories,
                birthday,
                anniversary,
                note,
            )| {
                let emails = typed(email_values, "");
                let mut phones = typed(home, "home");
                phones.extend(typed(work, "work"));
                phones.extend(typed(cell, "cell"));
                phones.extend(typed(fax, "fax"));
                phones.extend(typed(pager, "pager"));
                phones.extend(typed(other, ""));
                let web_pages = typed(web_values, "");
                let named = !name.trim().is_empty()
                    || !given.trim().is_empty()
                    || !family.trim().is_empty()
                    || !additional.trim().is_empty()
                    || !nickname.trim().is_empty()
                    || !emails.is_empty()
                    || !phones.is_empty();
                let mut card = Card {
                    name: if named { name } else { "Generated contact".into() },
                    given,
                    family,
                    org,
                    department,
                    title,
                    profession,
                    office,
                    manager,
                    assistant,
                    nickname,
                    spouse,
                    note,
                    birthday: birthday.into(),
                    anniversary: anniversary.into(),
                    emails,
                    phones,
                    web_pages,
                    addresses: vec![work_address, home_address, other_address].into_iter().filter(|address| !address.is_empty()).collect(),
                    ..Default::default()
                };
                card.set_name_extras(&additional, &prefix, &suffix);
                card.categories = card_categories(categories.iter().map(String::as_str));
                card
            },
        )
}

proptest! {
    #[test]
    fn csv_write_read_round_trip(card in cards()) {
        let text = csv::write(std::slice::from_ref(&card));
        let got = csv::read(text.as_bytes()).unwrap();
        prop_assert_eq!(got.unread, 0);
        prop_assert!(got.ignored.is_empty(), "{:?}", got.ignored);
        prop_assert_eq!(csv::write(&got.cards), text);
        prop_assert_eq!(got.cards, vec![card]);
    }
}
