// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Nothing a file holds is lost without a word: it's on the card, in its note with the name of
//! its column, or among the columns said to be left out.

use super::outlook::{first, numbers};
use super::*;

/// Every number an Outlook export can have is on the card, each under its own.
#[test]
fn every_number_has_its_place() {
    let columns = [
        ("Assistant's Phone", "Téléphone de l'assistant(e)", ""),
        ("Business Fax", "Télécopie (bureau)", "fax"),
        ("Business Phone", "Téléphone (bureau)", "work"),
        ("Business Phone 2", "Téléphone 2 (bureau)", "work"),
        ("Callback", "Rappel", ""),
        ("Car Phone", "Téléphone (voiture)", ""),
        ("Company Main Phone", "Téléphone société", "work"),
        ("Home Fax", "Télécopie (domicile)", "fax"),
        ("Home Phone", "Téléphone (domicile)", "home"),
        ("Home Phone 2", "Téléphone 2 (domicile)", "home"),
        ("ISDN", "RNIS", ""),
        ("Mobile Phone", "Tél. mobile", "cell"),
        ("Other Fax", "Télécopie (autre)", "fax"),
        ("Other Phone", "Téléphone (autre)", ""),
        ("Pager", "Récepteur de radiomessagerie", "pager"),
        ("Primary Phone", "Téléphone principal", ""),
        ("Radio Phone", "Radio téléphone", ""),
        ("TTY/TDD Phone", "Téléphone TDD/TTY", ""),
        ("Telex", "Télex", ""),
    ];
    let number = |i: usize| format!("02400000{i:02}");
    let values = (0..columns.len()).map(number).collect::<Vec<_>>().join(",");
    for french in [false, true] {
        let names = columns.map(|(en, fr, _)| if french { fr } else { en }).join(",");
        let read = csv::read(format!("First Name,{names}\r\nSam,{values}\r\n").as_bytes()).unwrap();
        let card = read.cards.first().unwrap();
        assert_eq!((card.phones.len(), card.note.as_str(), read.ignored.len()), (columns.len(), "", 0), "{card:?}, {:?}", read.ignored);
        for (i, (name, _, kind)) in columns.iter().enumerate() {
            assert!(numbers(card, kind).contains(&number(i).as_str()), "{name} is {kind:?}: {:?}", card.phones);
        }
    }
}

/// Two columns of one place: both numbers are kept, and a field that holds one value alone keeps
/// the first and says the other. An empty column never takes a value away.
#[test]
fn a_second_value_is_kept_or_said() {
    let card = first("First Name,Mobile Phone,Cell Phone,Name,Display Name,Company,Employer,Job Title,Position\r\nSam,1,2,Sam O,,A,B,Editor,\r\n");
    assert_eq!(numbers(&card, "cell"), ["1", "2"]);
    assert_eq!((card.name.as_str(), card.org.as_str(), card.title.as_str()), ("Sam O", "A", "Editor"));
    assert_eq!(card.note, "Employer: B");
    let card = first("First Name,Home City,Ville (domicile),Home Street,Rue (domicile)\r\nSam,Nantes,Rezé,3 rue du Four,3 rue du Four\r\n");
    assert_eq!(card.addresses.first().map(|a| (a.street.as_str(), a.city.as_str())), Some(("3 rue du Four", "Nantes")));
    assert_eq!(card.note, "Ville (domicile): Rezé");
}

/// What isn't an address (Exchange's own kind, a word) has the card refused when it's brought in:
/// it goes to the note, and the person comes in.
#[test]
fn an_address_nobody_can_write_to_goes_to_the_note() {
    let card = first("First Name,E-mail Address,E-mail 2 Address\r\nSam,/o=Studio/cn=Recipients/cn=sam, sam@studio.example \r\n");
    assert_eq!(card.emails.iter().map(|e| e.value.as_str()).collect::<Vec<_>>(), ["sam@studio.example"]);
    assert_eq!(card.note, "E-mail Address: /o=Studio/cn=Recipients/cn=sam");
}

/// Past what a card holds (50 numbers, 20 categories, 100 characters each), the rest is said.
#[test]
fn past_what_a_card_holds_the_rest_is_in_the_note() {
    let names: String = (1..=50).map(|n| format!(",Phone {n} - Value")).collect();
    let values: String = (1..=50).map(|n| format!(",{n}")).collect();
    let card = first(&format!("First Name{names},Mobile Phone\r\nSam{values},0600000001\r\n"));
    assert_eq!(card.phones.len(), 50);
    assert_eq!(card.note, "Mobile Phone: 0600000001");
    let categories = (1..=22).map(|n| format!("c{n}")).collect::<Vec<_>>().join(";");
    let card = first(&format!("First Name,Categories\r\nSam,{categories}\r\n"));
    assert_eq!((card.categories.len(), card.note.as_str()), (20, "Categories: c21, c22"));
}

/// A title longer than a card keeps (a file read askew) isn't cut: it's noted whole.
#[test]
fn a_long_part_of_a_name_is_noted_whole() {
    let long = "Dr, ".repeat(100);
    let card = first(&format!("First Name,Name Prefix,Name Suffix\r\nSam,\"{long}\",Jr.\r\n"));
    assert_eq!((card.name_extras(), card.note), (["", "", "Jr."].map(String::from), format!("Name Prefix: {}", long.trim_end())));
}

/// The columns left out are those that hold something: an Outlook export has thirty others, all
/// empty. A value past the last column's name is said by its place.
#[test]
fn only_columns_that_hold_something_are_said_to_be_left_out() {
    let read = csv::read(b"First Name,Account,Directory Server,,File As\r\nSam,,,,Sam\r\nIna,Chess,,x,\"Blanc, Ina\",y\r\n").unwrap();
    assert_eq!(read.ignored, ["Account", "#4", "File As", "#6"]);
    assert_eq!(read.cards.first().map(|c| c.given.as_str()), Some("Sam"));
    let filed = first("File As,Company\r\nStudio Lantern,Lantern\r\n");
    assert_eq!(filed.name, "Studio Lantern", "a contact that has no other name");
}

/// A name someone gave a number in Google (`Cabin`) isn't one of the kinds: it's in the note.
#[test]
fn a_label_of_ones_own_is_said() {
    let card = first("First Name,Phone 1 - Label,Phone 1 - Value,Phone 2 - Label,Phone 2 - Value\r\nSam,Cabin,0240000001,* Work,0240000002\r\n");
    assert_eq!(card.phones.len(), 2);
    assert_eq!(card.note, "Cabin: 0240000001");
}

/// A short row under long names: the names said again in the notes don't fill the memory.
#[test]
fn names_said_again_are_bounded() {
    let birthday = format!("Birthday{}", "!".repeat(100_000));
    let text = format!("First Name,{birthday}\r\n{}", "a,x\r\n".repeat(50_000));
    let read = csv::read(text.as_bytes()).unwrap();
    assert!(read.cards.iter().all(|c| c.note.len() < 200));
    let names = vec![format!("Birthday{}", "\u{2028}".repeat(90)); 200].join(",");
    let row = format!("a{}\r\n", ",x".repeat(200));
    let read = csv::read(format!("First Name,{names}\r\n{}", row.repeat(2_000)).as_bytes()).unwrap();
    let notes: usize = read.cards.iter().map(|c| c.note.len()).sum();
    assert!(notes <= csv::MAX_INPUT_BYTES * 2, "{notes} bytes of notes");
    assert_eq!(read.cards.len() + read.unread, 2_000, "every row is on one side or the other");
}
