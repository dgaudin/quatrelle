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

/// The first line of what Google Contacts exports for Outlook, as it writes it.
const FOR_OUTLOOK: &str = concat!(
    "First Name,Middle Name,Last Name,Title,Suffix,Web Page,Birthday,Anniversary,Notes,E-mail Address,",
    "E-mail 2 Address,E-mail 3 Address,Primary Phone,Home Phone,Home Phone 2,Mobile Phone,Pager,Home Fax,",
    "Home Address,Home Street,Home Street 2,Home Street 3,Home Address PO Box,Home City,Home State,",
    "Home Postal Code,Home Country,Spouse,Children,Manager's Name,Assistant's Name,Referred By,Company Main Phone,",
    "Business Phone,Business Phone 2,Business Fax,Assistant's Phone,Company,Job Title,Department,Business Address,",
    "Business Street,Business Street 2,Business Street 3,Business Address PO Box,Business City,Business State,",
    "Business Postal Code,Business Country,Other Phone,Other Fax,Other Address,Other Street,Other Street 2,",
    "Other Street 3,Other Address PO Box,Other City,Other State,Other Postal Code,Other Country,Callback,Car Phone,",
    "ISDN,Radio Phone,TTY/TDD Phone,Telex,Categories",
);

/// And of its own CSV, for an address book of names and addresses: it leaves out the columns
/// nobody has.
const ITS_OWN: &str = concat!(
    "First Name,Middle Name,Last Name,Phonetic First Name,Phonetic Middle Name,Phonetic Last Name,Name Prefix,",
    "Name Suffix,Nickname,File As,Organization Name,Organization Title,Organization Department,Birthday,Notes,",
    "Photo,Labels,E-mail 1 - Label,E-mail 1 - Value",
);

/// A file under Google's own first line: a line for each of `people`, by the columns' names.
fn exported(columns: &str, people: &[&[(&str, &str)]]) -> String {
    let line = |values: &[(&str, &str)]| {
        assert!(values.iter().all(|(name, _)| columns.split(',').any(|column| column == *name)));
        let cell = |column: &str| values.iter().find(|(name, _)| *name == column).map(|(_, value)| format!("\"{value}\"")).unwrap_or_default();
        columns.split(',').map(cell).collect::<Vec<_>>().join(",")
    };
    let lines: String = people.iter().map(|values| format!("{}\r\n", line(values))).collect();
    format!("{columns}\r\n{lines}")
}

/// Its own form as it really is: a label that is a star and a space, for none, beside every
/// address, and its group of everyone alone among the labels.
#[test]
fn a_star_alone_is_no_label() {
    let text = exported(
        ITS_OWN,
        &[
            &[
                ("First Name", "Ana"),
                ("Last Name", "Lima"),
                ("Labels", "* myContacts"),
                ("E-mail 1 - Label", "* "),
                ("E-mail 1 - Value", "ana@example.com"),
            ],
            &[("Labels", "* myContacts"), ("E-mail 1 - Label", "* "), ("E-mail 1 - Value", "ben@example.com")],
            &[("First Name", "Cleo"), ("Labels", "* Other Contacts"), ("E-mail 1 - Label", "* "), ("E-mail 1 - Value", "cleo@example.com")],
        ],
    );
    let read = csv::read(text.as_bytes()).unwrap();
    assert_eq!((read.cards.len(), read.unread, read.ignored.len()), (3, 0, 0), "{:?}", read.ignored);
    for card in &read.cards {
        assert_eq!((card.emails.first().map(|e| e.kind.as_str()), card.note.as_str(), card.categories.len()), (Some(""), "", 0));
    }
}

/// Each address has a column for the whole of it beside those of its parts: the street's are the
/// street, and the other says it again, or goes to the note.
#[test]
fn an_address_beside_its_street_says_it_again() {
    let whole = "3 rue du Four\nBâtiment B\n44000 Nantes\nFrance";
    let text = exported(
        FOR_OUTLOOK,
        &[
            &[
                ("First Name", "Ana"),
                ("Home Address", whole),
                ("Home Street", "3 rue du Four"),
                ("Home Street 2", "Bâtiment B"),
                ("Home City", "Nantes"),
            ],
            &[
                ("First Name", "Ben"),
                ("Business Address", "3, RUE DU FOUR, 44000 Nantes"),
                ("Business Street", "3 rue du Four"),
                ("Business City", "Nantes"),
            ],
            &[("First Name", "Cleo"), ("Other Address", "13 rue du Four"), ("Other Street", "3 rue du Four"), ("Other City", "Nantes")],
            &[("First Name", "Dan"), ("Home Address", "8 quai Vert"), ("Home City", "Rezé"), ("Business Address", "9 rue Haute")],
        ],
    );
    let read = csv::read(text.as_bytes()).unwrap();
    assert_eq!((read.cards.len(), read.unread, read.ignored.len()), (4, 0, 0));
    let said: Vec<(Vec<&str>, &str)> =
        read.cards.iter().map(|c| (c.addresses.iter().map(|a| a.street.as_str()).collect(), c.note.as_str())).collect();
    assert_eq!(said[0], (vec!["3 rue du Four\nBâtiment B"], ""));
    assert_eq!(said[1], (vec!["3 rue du Four"], ""), "whatever the case and the commas");
    assert_eq!(said[2], (vec!["3 rue du Four"], "Other Address: 13 rue du Four"), "another street isn't lost");
    assert_eq!(said[3], (vec!["9 rue Haute", "8 quai Vert"], ""), "alone, it's the street");

    let french = "Prénom;Adresse (bureau);Rue (bureau);Rue (bureau) 2;Ville (bureau);Adresse (domicile)\r\n\
Zoé;\"3 rue du Four\nBât. B\n44000 Nantes\";3 rue du Four;Bât. B;Nantes;8 quai Vert\r\n";
    let card = first(french);
    let streets = ["work", "home"].map(|kind| address(&card, kind).street.as_str());
    assert_eq!((streets, card.note.as_str()), (["3 rue du Four\nBât. B", "8 quai Vert"], ""));
    // Thunderbird's two lines, neither of which is another's repetition.
    let card = first("First Name,Home Address,Home Address 2,Home City\r\nZoé,3 rue du Four,Bâtiment B,Nantes\r\n");
    assert_eq!((address(&card, "home").street.as_str(), card.note.as_str()), ("3 rue du Four\nBâtiment B", ""));
}

/// Neither form has a column for the name as it's shown: it's its parts, the middle one too.
#[test]
fn a_middle_name_is_shown() {
    let text = exported(
        FOR_OUTLOOK,
        &[
            &[("First Name", "Jean"), ("Middle Name", "Pierre"), ("Last Name", "Dupont"), ("Title", "Dr."), ("E-mail Address", "jean@example.com")],
            &[("First Name", "Jean"), ("Last Name", "Dupont")],
            &[("Middle Name", "Pierre"), ("Last Name", "Dupont")],
            &[("Middle Name", "Pierre"), ("E-mail Address", "pierre@example.com")],
        ],
    );
    let read = csv::read(text.as_bytes()).unwrap();
    assert_eq!(
        read.cards.iter().map(Card::display).collect::<Vec<_>>(),
        ["Jean Pierre Dupont", "Jean Dupont", "Pierre Dupont", "pierre@example.com"]
    );
    let card = read.cards.first().unwrap();
    assert_eq!((card.given.as_str(), card.family.as_str(), card.name_extras()), ("Jean", "Dupont", ["Pierre", "Dr.", ""].map(String::from)));
    let back = parse(&write(card)).remove(0);
    assert_eq!((back.name.as_str(), back.name_extras()), ("Jean Pierre Dupont", card.name_extras()));
}
