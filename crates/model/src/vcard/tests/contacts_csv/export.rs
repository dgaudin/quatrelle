// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a card has finds a column when one is left, and a card with more is said not to be whole.

use super::outlook::first;
use super::*;

fn list(values: &[(&str, &str)]) -> Vec<Typed> {
    values.iter().map(|(value, kind)| Typed { value: (*value).into(), kind: (*kind).into() }).collect()
}

/// The value written under `column`.
fn written(card: &Card, column: &str) -> String {
    let text = csv::write(std::slice::from_ref(card));
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    let (names, values) = (lines.next().unwrap(), lines.next().unwrap());
    names.split(',').position(|name| name == column).and_then(|at| values.split(',').nth(at)).unwrap_or_default().to_string()
}

#[test]
fn every_value_finds_a_column() {
    let address =
        |kind: &str, city: &str| PostalAddress { kind: kind.into(), street: "3 rue du Four".into(), city: city.into(), ..Default::default() };
    let card = Card {
        name: "Sam".into(),
        emails: list(&[("a@x.example", ""), ("b@x.example", "work"), ("c@x.example", ""), ("d@x.example", ""), ("e@x.example", "")]),
        phones: list(&[("1", "other"), ("2", "work"), ("3", "work"), ("4", "work"), ("5", "main"), ("6", "work"), ("7", "home"), ("8", "fax")]),
        addresses: vec![address("", "Nantes"), address("work", "Rennes")],
        ..Default::default()
    };
    assert_eq!(["Business Phone", "Business Phone 2", "Company Main Phone"].map(|c| written(&card, c)), ["2", "3", "4"]);
    assert_eq!(["Other Phone", "Other Phone 2", "Primary Phone"].map(|c| written(&card, c)), ["1", "5", "6"], "the fourth business one too");
    assert_eq!(["Home Phone", "Business Fax", "Home Fax"].map(|c| written(&card, c)), ["7", "8", ""]);
    assert_eq!(
        ["E-mail 3 Address", "E-mail 4 Address", "E-mail 5 Address"].map(|c| written(&card, c)),
        ["c@x.example", "d@x.example", "e@x.example"]
    );
    assert_eq!(["Other City", "Business City"].map(|c| written(&card, c)), ["Nantes", "Rennes"]);
    assert!(csv::whole(&card));
    let back = first(&csv::write(std::slice::from_ref(&card)));
    assert_eq!((back.emails.len(), back.phones.len(), back.addresses.len()), (5, 8, 2));
    // Two addresses of one kind: the second takes the other's place when it's free.
    let two = Card { addresses: vec![address("home", "Nantes"), address("home", "Rezé")], ..card.clone() };
    assert_eq!((written(&two, "Home City"), written(&two, "Other City"), csv::whole(&two)), ("Nantes".into(), "Rezé".into(), true));
}

#[test]
fn a_card_with_more_than_the_columns_is_not_whole() {
    let card = || Card { name: "Sam".into(), ..Default::default() };
    let address = |kind: &str| PostalAddress { kind: kind.into(), city: "Nantes".into(), ..Default::default() };
    let many = |n: usize, kind: &str| (0..n).map(|i| Typed { value: format!("{i}@x.example"), kind: kind.into() }).collect::<Vec<_>>();
    assert!(csv::whole(&card()));
    // What no one put there by hand, and blank values, aren't counted.
    assert!(csv::whole(&Card {
        extra: vec!["X-ABLABEL:x".into()],
        ims: list(&[(" ", "")]),
        addresses: vec![address("work"), PostalAddress::default()],
        ..card()
    }));
    for (what, card) in [
        ("a sixth address", Card { emails: many(6, ""), ..card() }),
        ("a third page", Card { web_pages: many(3, ""), ..card() }),
        ("more numbers than there are columns", Card { phones: many(10, "work"), ..card() }),
        ("a second other address", Card { addresses: vec![address(""), address("work"), address("work")], ..card() }),
        ("an instant-messaging address", Card { ims: many(1, ""), ..card() }),
        ("a picture", Card { photo: Some(Photo { media: "image/png".into(), base64: "aGk=".into() }), ..card() }),
        ("a picture kept by the server", Card { photo_left_out: true, ..card() }),
        ("a file", Card { extra: vec!["X-QUATRELLE-ATTACH;X-FILENAME=\"a.txt\":data:text/plain;base64,aGk=".into()], ..card() }),
        ("a note past a cell's length", Card { note: "x".repeat(csv::MAX_FIELD_BYTES + 1), ..card() }),
    ] {
        assert!(!csv::whole(&card), "{what}");
    }
}

/// A category with a comma or a semicolon in it goes between quotes, and comes back whole; the
/// others are written as Outlook writes them, and one it wrote with quotes keeps them.
#[test]
fn a_category_with_a_separator_comes_back_whole() {
    let names = ["Clients, anciens", "Studio", "a; b", "\"VIP\"", "\"half", "12\" vinyl", "x ::: y", "say \"hi\", then"];
    let card = Card { given: "Zoé".into(), categories: names.map(String::from).to_vec(), ..Default::default() };
    let text = csv::write(std::slice::from_ref(&card));
    let back = csv::read(text.as_bytes()).unwrap().cards;
    assert_eq!(back.as_slice(), std::slice::from_ref(&card));
    assert_eq!(csv::write(&back), text);
    let plain = Card { categories: vec!["Amis".into(), "Studio".into()], ..card };
    assert!(csv::write(&[plain]).contains(",\"Amis, Studio\","));
    let read = |cell: &str| {
        let text = format!("First Name,Categories\r\nZoé,\"{}\"\r\n", cell.replace('"', "\"\""));
        csv::read(text.as_bytes()).unwrap().cards.remove(0).categories
    };
    assert_eq!(read("\"VIP\"; b"), ["\"VIP\"", "b"]);
    assert_eq!(read("\"VIP, b"), ["\"VIP", "b"]);
    assert_eq!(read("\"a, b\" c, d"), ["\"a", "b\" c", "d"]);
    assert_eq!(read("* myContacts ::: Clients, anciens ::: Amis"), ["* myContacts", "Clients, anciens", "Amis"], "Google's own separator");
}
