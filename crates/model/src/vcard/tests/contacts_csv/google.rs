// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Google Contacts' exports: several values in one cell, its own groups, its columns' two forms.

use super::outlook::{address, first, numbers};
use super::*;

/// Google puts several values of one kind in one cell, ` ::: ` between them.
#[test]
fn several_values_in_a_cell_are_as_many() {
    let card = first(
        "Name,E-mail 1 - Label,E-mail 1 - Value,Phone 1 - Label,Phone 1 - Value,Phone 2 - Label,Phone 2 - Value,Website 1 - Value,Labels\r\n\
Sam,* Work,sam@a.example ::: sam@b.example,Mobile,0600000001 ::: 0600000002 ::: 0600000001,Home ::: Work,0240000003 ::: 0240000004,\
https://a.example ::: https://b.example,* myContacts ::: * starred ::: Amis ::: Studio\r\n",
    );
    let emails: Vec<_> = card.emails.iter().map(|e| (e.value.as_str(), e.kind.as_str())).collect();
    assert_eq!(emails, [("sam@a.example", "work"), ("sam@b.example", "work")]);
    assert_eq!(numbers(&card, "cell"), ["0600000001", "0600000002"], "one written twice is one");
    assert_eq!((numbers(&card, "home"), numbers(&card, "work")), (vec!["0240000003"], vec!["0240000004"]), "a label for each");
    assert_eq!(card.web_pages.len(), 2);
    assert_eq!(card.categories, ["Amis", "Studio"], "Google's own groups say nothing of the person");
    assert!(card.note.is_empty(), "{}", card.note);
    // Outlook's columns, as Google writes them for it, hold them too.
    let card = first("First Name,E-mail Address,Business Phone,Categories\r\nSam,sam@a.example ::: sam@b.example,1 ::: 2,* mine\r\n");
    assert_eq!((card.emails.len(), numbers(&card, "work")), (2, vec!["1", "2"]));
    assert_eq!(card.categories, ["* mine"], "a category of one's own, elsewhere than in Google's groups");
}

/// Two addresses in the cells of one: each is made of the parts at its place.
#[test]
fn several_addresses_in_a_cell_are_as_many() {
    let card = first(
        "First Name,Address 1 - Label,Address 1 - Formatted,Address 1 - Street,Address 1 - City,Address 1 - PO Box,Address 1 - Region,\
Address 1 - Postal Code,Address 1 - Country,Address 1 - Extended Address\r\n\
Sam,Home,\"3 rue du Four\n44000 Nantes ::: 8 quai Vert\nRezé\",3 rue du Four ::: 8 quai Vert,Nantes ::: Rezé,,,44000 ::: ,France ::: France,\r\n",
    );
    let lines: Vec<String> = card.addresses.iter().map(PostalAddress::one_line).collect();
    assert_eq!(lines, ["3 rue du Four, 44000 Nantes, France", "8 quai Vert, Rezé, France"], "and the whole of it isn't written twice");
    assert_eq!((address(&card, "home").city.as_str(), card.note.as_str()), ("Nantes", ""));
    let card = first("First Name,Address 1 - Type,Address 1 - Formatted\r\nSam,Work,\"3 rue du Four\r\n44000 Nantes\"\r\n");
    assert_eq!(address(&card, "work").street, "3 rue du Four\n44000 Nantes", "a file with nothing else");
}

/// The columns of its present exports (`Organization Title`), and of the older ones.
#[test]
fn both_forms_of_the_columns_are_known() {
    let now = "First Name,Name Prefix,File As,Organization Name,Organization Title,Organization Department,Phone 1 - Label,Phone 1 - Value,\
Address 1 - Label,Address 1 - City\r\nSam,Dr.,,Studio ::: Lantern,Editor,Image,Work Fax,0240000001,Other,Nantes\r\n";
    let before = "Given Name,Name Prefix,File As,Organization 1 - Name,Organization 1 - Title,Organization 1 - Department,Phone 1 - Type,\
Phone 1 - Value,Address 1 - Type,Address 1 - City\r\nSam,Dr.,,Studio ::: Lantern,Editor,Image,Work Fax,0240000001,Other,Nantes\r\n";
    for text in [now, before] {
        let read = csv::read(text.as_bytes()).unwrap();
        let card = read.cards.first().unwrap();
        assert_eq!((card.org.as_str(), card.title.as_str(), card.department.as_str()), ("Studio", "Editor", "Image"));
        assert!(card.note.ends_with("Name: Lantern"), "a second company is in the note: {}", card.note);
        assert_eq!((numbers(card, "fax"), card.addresses.len(), read.ignored.len()), (vec!["0240000001"], 1, 0), "{:?}", read.ignored);
    }
}

/// A cell of a million values: fifty numbers, the rest in one line of the note, in no time.
#[test]
fn a_cell_of_many_values_is_bounded() {
    let started = std::time::Instant::now();
    let row = "1 ::: ".repeat(150_000);
    let many = (0..60).map(|n| n.to_string()).collect::<Vec<_>>().join(" ::: ");
    let text =
        format!("First Name,Phone 1 - Value,Phone 2 - Value,Labels,Address 1 - City\r\nSam,{row},{many},{row},{}\r\n", "x ::: ".repeat(150_000));
    let card = first(&text);
    assert_eq!((card.phones.len(), card.addresses.len()), (50, 20));
    assert!(card.note.starts_with("Phone 2 - Value: 49, 50, "), "{:.60}", card.note);
    assert!(started.elapsed() < std::time::Duration::from_secs(20), "took {:?}", started.elapsed());
}

/// A long label beside a cell of many values: it's read for the values kept, not for each one;
/// and what someone made up for one is said on one line.
#[test]
fn a_label_is_read_for_the_values_kept() {
    let label = "a ::: ".repeat(600);
    let mut text = String::from("First Name,Phone 1 - Label,Phone 1 - Value,Address 1 - Label,Address 1 - City\r\n");
    for _ in 0..7 {
        text.push_str(&format!("Sam,{label},{},{label},{}\r\n", "1 ::: ".repeat(170_000), "x ::: ".repeat(170_000)));
    }
    let started = std::time::Instant::now();
    let read = csv::read(text.as_bytes()).unwrap();
    assert_eq!(read.cards.len(), 7);
    assert!(started.elapsed() < std::time::Duration::from_secs(5), "took {:?}", started.elapsed());
    let card = first("First Name,Phone 1 - Label,Phone 1 - Value\r\nSam,\"Ca\u{202e}bin\nNotes\",0240000001\r\n");
    assert_eq!(card.note, "CabinNotes: 0240000001");
}
