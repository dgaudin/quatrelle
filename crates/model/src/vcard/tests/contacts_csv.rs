// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Contacts CSV: friendly exports, hostile bytes, and the limits between them.

use super::*;

mod dates;
mod export;
mod formulas;
mod google;
mod kept;
mod outlook;
mod outlook_real;
mod round_trip;
mod shapes;

#[test]
fn rfc4180_quotes_line_breaks_and_unread_rows() {
    let input = "First Name,Last Name,E-mail Address,Notes,Mystery\r\n\
\"Zoë\",\"Park, Jr.\",\"zoe@example.com\",\"first\r\nsecond \"\"quoted\"\"\",x\r\n\
,,,A note alone,\r\n";
    let got = csv::read(input.as_bytes()).unwrap();
    assert_eq!(got.cards.len(), 1);
    let card = got.cards.first().unwrap();
    assert_eq!((card.given.as_str(), card.family.as_str()), ("Zoë", "Park, Jr."));
    assert_eq!(card.emails.first().map(|e| e.value.as_str()), Some("zoe@example.com"));
    assert_eq!(card.note, "first\r\nsecond \"quoted\"");
    assert_eq!(got.unread, 1, "a note alone is no contact");
    assert_eq!(got.ignored, ["Mystery"]);
}

#[test]
fn outlook_french_google_and_thunderbird_headers() {
    let french = "Prénom;Nom;Société;Adresse de messagerie;Tél. mobile;Inconnu\n\
Élodie;Durand;Studio;elodie@example.com;+33 1 23 45 67 89;x\n";
    let got = csv::read(french.as_bytes()).unwrap();
    let card = got.cards.first().unwrap();
    assert_eq!((card.given.as_str(), card.family.as_str(), card.org.as_str()), ("Élodie", "Durand", "Studio"));
    assert_eq!(card.phones.first().map(|p| (p.value.as_str(), p.kind.as_str())), Some(("+33 1 23 45 67 89", "cell")));
    assert_eq!(got.ignored, ["Inconnu"]);

    // Google labels can follow their values; labels and organization names are not discarded.
    let google = "Given Name,Family Name,E-mail 1 - Value,E-mail 1 - Label,Phone 1 - Value,Phone 1 - Label,Organization Name,Labels\n\
Google,Person,google@example.com,* Work,+33 6 12 34 56 78,* Mobile,Studio,\"Friends, Family\"\n";
    let got = csv::read(google.as_bytes()).unwrap();
    let card = got.cards.first().unwrap();
    assert_eq!(card.emails.first().map(|e| e.kind.as_str()), Some("work"));
    assert_eq!(card.phones.first().map(|p| p.kind.as_str()), Some("cell"));
    assert_eq!(card.org, "Studio");
    assert_eq!(card.categories, ["Friends", "Family"]);

    let thunderbird = "Display Name\tPrimary Email\tSecondary Email\tWork Phone\tMobile Number\n\
Tab Person\ttab@example.com\tsecond@example.com\t+1 555 0100\t+33 6 12 34 56 78\n";
    let got = csv::read(thunderbird.as_bytes()).unwrap();
    let card = got.cards.first().unwrap();
    assert_eq!(card.name, "Tab Person");
    assert_eq!(card.emails.len(), 2);
    assert_eq!(card.phones.iter().map(|p| p.kind.as_str()).collect::<Vec<_>>(), ["work", "cell"]);
}

fn marked_utf16(text: &str, little_endian: bool) -> Vec<u8> {
    let mut bytes = if little_endian { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
    for unit in text.encode_utf16() {
        let encoded = if little_endian { unit.to_le_bytes() } else { unit.to_be_bytes() };
        bytes.extend_from_slice(&encoded);
    }
    bytes
}

#[test]
fn utf8_marks_utf16_and_windows_1252() {
    let text = "First Name,E-mail Address\r\nZoé 😀,zoe@example.com\r\n";
    let mut marked = vec![0xef, 0xbb, 0xbf];
    marked.extend_from_slice(text.as_bytes());
    for bytes in [marked, marked_utf16(text, true), marked_utf16(text, false)] {
        let got = csv::read(&bytes).unwrap();
        assert_eq!(got.cards.first().map(|c| c.given.as_str()), Some("Zoé 😀"));
    }
    let mut odd = marked_utf16("First Name\nZoe", true);
    odd.push(0);
    assert_eq!(csv::read(&odd).unwrap().cards.first().map(|c| c.given.as_str()), Some("Zoe\u{fffd}"));

    let mut western = b"First Name,E-mail Address,Company\r\nAndr".to_vec();
    western.push(0xe9);
    western.extend_from_slice(b",andre@example.com,");
    western.push(0x80);
    western.extend_from_slice(b" Studio\r\n");
    let got = csv::read(&western).unwrap();
    let card = got.cards.first().unwrap();
    assert_eq!((card.given.as_str(), card.org.as_str()), ("André", "€ Studio"));
}

fn full_card() -> Card {
    let mut card = Card {
        name: "Dr. Zoë Marie Park Jr.".into(),
        given: "Zoë".into(),
        family: "Park".into(),
        org: "Studio Lantern".into(),
        department: "Story".into(),
        title: "Director".into(),
        profession: "Writer".into(),
        office: "Room 4".into(),
        manager: "Riley Kim".into(),
        assistant: "Sam Lee".into(),
        nickname: "Z".into(),
        spouse: "Ann Park".into(),
        note: "first\r\nsecond, \"quoted\"".into(),
        birthday: "1980-04-03".into(),
        anniversary: "--06-02".into(),
        categories: vec!["Clients".into(), "Friends".into()],
        ..Default::default()
    };
    card.set_name_extras("Marie", "Dr.", "Jr.");
    card.emails = ["zoe@example.com", "zoe@studio.example", "zoe@home.example"]
        .into_iter()
        .map(|value| Typed { value: value.into(), kind: String::new() })
        .collect();
    card.phones = [
        ("+33 1 00 00 00 01", "home"),
        ("+33 1 00 00 00 02", "home"),
        ("+33 1 00 00 00 03", "work"),
        ("+33 1 00 00 00 04", "work"),
        ("+33 1 00 00 00 12", "work"),
        ("+33 6 00 00 00 05", "cell"),
        ("+33 6 00 00 00 06", "cell"),
        ("+33 1 00 00 00 07", "fax"),
        ("+33 1 00 00 00 08", "fax"),
        ("+33 1 00 00 00 09", "pager"),
        ("+33 1 00 00 00 10", ""),
        ("+33 1 00 00 00 11", ""),
    ]
    .into_iter()
    .map(|(value, kind)| Typed { value: value.into(), kind: kind.into() })
    .collect();
    card.web_pages =
        ["https://zoe.example", "https://studio.example"].into_iter().map(|value| Typed { value: value.into(), kind: String::new() }).collect();
    card.addresses = ["work", "home", ""]
        .into_iter()
        .map(|kind| PostalAddress {
            kind: kind.into(),
            street: "1 Main St\nSuite 3".into(),
            city: "Paris".into(),
            region: "IDF".into(),
            postcode: "75001".into(),
            country: "France".into(),
        })
        .collect();
    card
}

#[test]
fn outlook_utf8_crlf_write_reads_back_the_same_card() {
    let card = full_card();
    let text = csv::write(std::slice::from_ref(&card));
    assert!(text.starts_with("\u{feff}First Name,Middle Name,Last Name,Display Name"));
    assert!(text.as_bytes().starts_with(&[0xef, 0xbb, 0xbf]));
    assert!(text.contains("Business Postal Code") && text.contains("E-mail 2 Address"));
    assert!(text.ends_with("\r\n"));
    let got = csv::read(text.as_bytes()).unwrap();
    assert_eq!(got.unread, 0);
    assert!(got.ignored.is_empty(), "every written header is recognized: {:?}", got.ignored);
    assert_eq!(got.cards, vec![card]);
}

#[test]
fn spreadsheet_formulas_are_marked_and_unmarked() {
    for prefix in ['=', '+', '-', '@', '\t', '\r'] {
        let card = Card {
            name: "Safe Name".into(),
            note: format!("{prefix}2+2"),
            phones: vec![Typed { value: "+33 1 23 45 67 89".into(), kind: "cell".into() }],
            ..Default::default()
        };
        let text = csv::write(std::slice::from_ref(&card));
        assert!(text.contains(&format!("'{prefix}")), "no mark for {prefix:?}: {text:?}");
        assert!(text.contains(",+33 1 23 45 67 89,"), "a number is no formula");
        let got = csv::read(text.as_bytes()).unwrap();
        let back = got.cards.first().unwrap();
        assert_eq!(back.note, card.note, "round trip for {prefix:?}");
        assert_eq!(back.phones.first().map(|p| p.value.as_str()), Some("+33 1 23 45 67 89"));
    }
    let hostile = Card { name: "=HYPERLINK(\"https://invalid.example\")".into(), ..Default::default() };
    let text = csv::write(std::slice::from_ref(&hostile));
    assert!(text.contains("'=HYPERLINK"));
    assert_eq!(csv::read(text.as_bytes()).unwrap().cards, vec![hostile]);
}

#[test]
fn ambiguous_and_invalid_dates_go_to_the_note_with_their_column() {
    let input = "First Name,Birthday,Anniversary,Notes\r\n\
Zoe,03/04/1980,1980-04-03,Existing\r\n\
Clear,13/04/1980,04/13/1980,\r\n\
Bad,1980-02-30,,\r\n";
    let got = csv::read(input.as_bytes()).unwrap();
    assert_eq!(got.cards.len(), 3);
    assert!(got.cards.first().unwrap().birthday.is_empty());
    let note = &got.cards.first().unwrap().note;
    assert!(note.contains("Birthday: 03/04/1980") && note.contains("Existing"), "{note}");
    let clear = got.cards.get(1).unwrap();
    assert_eq!((clear.birthday.as_str(), clear.anniversary.as_str()), ("1980-04-13", "1980-04-13"));
    let bad = got.cards.get(2).unwrap();
    assert!(bad.birthday.is_empty() && bad.note.contains("Birthday: 1980-02-30"));
}

#[test]
fn no_name_email_or_phone_is_not_a_contact() {
    let got = csv::read(b"Company,Notes\r\nStudio,None\r\n,\r\n").unwrap();
    assert!(got.cards.is_empty());
    assert_eq!(got.unread, 1, "a line that holds nothing isn't one that can't be read");
    assert!(csv::read(b"Foo,Bar\n1,2\n").is_none());
    assert!(csv::read(b"").is_none());
    let phone = csv::read(b"Mobile Number\n+33 6 12 34 56 78\n").unwrap();
    assert_eq!(phone.cards.len(), 1);
    // A company with an address is a contact by its own name, as in Outlook; a title is no name.
    let company = csv::read(b"Company,Business City,Title,Job Title\r\nGarage Martin,Nantes,,\r\n,Nantes,,\r\n,,Dr.,\r\n").unwrap();
    assert_eq!(company.cards.iter().map(Card::display).collect::<Vec<_>>(), ["Garage Martin"]);
    assert_eq!(company.unread, 2);
}

#[test]
fn names_have_no_controls_or_directional_overrides() {
    let card = Card { name: "A\u{202e}B\u{7}C\u{2066}\n".into(), given: "\u{200f}Zoë\u{0}".into(), ..Default::default() };
    let text = csv::write(std::slice::from_ref(&card));
    assert!(!text.contains(['\u{202e}', '\u{2066}', '\u{200f}', '\u{7}', '\u{0}']));
    let got = csv::read(text.as_bytes()).unwrap();
    let back = got.cards.first().unwrap();
    assert_eq!((back.name.as_str(), back.given.as_str()), ("ABC", "Zoë"));

    let hostile = "Display Name\n\"A\u{202e}B\u{7}C\nD\"\n";
    let got = csv::read(hostile.as_bytes()).unwrap();
    assert_eq!(got.cards.first().map(|c| c.name.as_str()), Some("ABCD"));
}

#[test]
fn an_enormous_file_is_capped() {
    let bytes = vec![b'x'; csv::MAX_INPUT_BYTES + 1];
    let started = std::time::Instant::now();
    assert!(csv::read(&bytes).is_none());
    assert!(started.elapsed() < std::time::Duration::from_secs(30), "took {:?}", started.elapsed());
}

#[test]
fn a_hundred_megabyte_line_is_capped() {
    let bytes = vec![b'x'; 100_000_000];
    let started = std::time::Instant::now();
    assert!(csv::read(&bytes).is_none());
    assert!(started.elapsed() < std::time::Duration::from_secs(30), "took {:?}", started.elapsed());
}

#[test]
fn a_hundred_thousand_columns_are_capped() {
    let mut input = String::from("First Name,E-mail Address");
    let mut row = String::from("Zoe,zoe@example.com");
    for index in 0..100_000 {
        input.push_str(&format!(",c{index}"));
        row.push_str(",x");
    }
    input.push_str("\r\n");
    input.push_str(&row);
    let got = csv::read(input.as_bytes()).unwrap();
    assert_eq!(got.cards.len(), 1);
    assert_eq!(got.ignored.len(), csv::MAX_COLUMNS - 2);
}

#[test]
fn a_long_unknown_header_does_not_hide_recognized_columns() {
    let mut input = String::from("First Name,");
    input.push_str(&"x".repeat(csv::MAX_FIELD_BYTES + 1));
    input.push_str(",E-mail Address\r\nZoe,x,zoe@example.com\r\n");
    let got = csv::read(input.as_bytes()).unwrap();
    assert_eq!(got.cards.len(), 1);
    assert_eq!(got.cards.first().map(|c| c.given.as_str()), Some("Zoe"));
}

#[test]
fn an_unclosed_quote_is_unread_not_fatal() {
    let got = csv::read(b"First Name,E-mail Address\r\n\"Zoe,zoe@example.com").unwrap();
    assert!(got.cards.is_empty());
    assert_eq!(got.unread, 1);
    assert!(csv::read(b"\"First Name,E-mail Address").is_none());
}
