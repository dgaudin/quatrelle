// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Mail merge: who is written to, the fields of a text, and what goes in their place.

use std::borrow::Cow;

use proptest::prelude::*;

use super::*;
use crate::vcard::csv::{MAX_LIST_COLUMNS, NotAList, rows};
use crate::vcard::{PostalAddress, Typed};

fn card(given: &str, family: &str, email: &str) -> Card {
    Card {
        name: format!("{given} {family}").trim().to_string(),
        given: given.into(),
        family: family.into(),
        emails: vec![Typed { value: email.into(), kind: String::new() }],
        ..Default::default()
    }
}

fn who(name: &str, email: &str) -> EmailAddress {
    EmailAddress::new(name, email)
}

fn none() -> BTreeMap<String, String> {
    BTreeMap::new()
}

/// `text` filled in for person `n`.
fn filled(list: &List, n: usize, text: &str, instead: &BTreeMap<String, String>) -> String {
    fill(text, &find(text, &list.fields).spots, |s| Cow::Borrowed(list.say(n, s.field, instead)))
}

fn of_file(text: &str) -> List {
    List::of_rows(&rows("list.csv", text.as_bytes()).unwrap(), &names(), |_| None)
}

#[test]
fn each_contact_has_what_their_card_says() {
    let mut claire = card("Claire", "Martin", "claire@studio.example");
    claire.org = "Studio".into();
    claire.title = "Director".into();
    claire.phones = vec![Typed { value: "+33 2 40 00 00 01".into(), kind: "work".into() }];
    claire.addresses =
        vec![PostalAddress { street: "1 Quay".into(), ..Default::default() }, PostalAddress { city: "Nantes".into(), ..Default::default() }];
    let people = [(who("Claire Martin", "claire@studio.example"), Some(&claire)), (who("Bob", "bob@studio.example"), None)];
    let list = List::of_people(people, &names());
    let all: String = Detail::ALL.iter().map(|d| format!("{}|", written(d.name()))).collect();
    assert_eq!(filled(&list, 0, &all, &none()), "Claire|Martin|Claire Martin|Studio|Director|claire@studio.example|+33 2 40 00 00 01|Nantes|");
    // Someone who's no contact: a name and an address, the name never taken apart.
    assert_eq!(filled(&list, 1, &all, &none()), "||Bob|||bob@studio.example|||");
    assert_eq!((list.missing(0), list.missing(2)), (1, 0));
}

#[test]
fn a_contact_is_written_to_once_and_one_without_an_address_is_said() {
    let list = List::of_people(
        [
            (who("Claire", "claire@studio.example"), None),
            (who("", "CLAIRE@studio.example"), None),
            (who("Dan", ""), None),
            (who("Eve", "eve at studio"), None),
        ],
        &names(),
    );
    assert_eq!(list.people.iter().map(|p| p.who.email.as_str()).collect::<Vec<_>>(), ["claire@studio.example"]);
    assert_eq!(list.twice, ["CLAIRE@studio.example"]);
    let left: Vec<(&str, Why)> = list.left_out.iter().map(|l| (l.who.as_str(), l.why)).collect();
    assert_eq!(left, [("Dan", Why::NoAddress), ("Eve", Why::NotAnAddress)]);
}

/// A contact known by their address alone has no name: nobody is called by it.
#[test]
fn an_address_is_no_ones_name() {
    let mut c = card("", "", "claire@studio.example");
    c.name = "claire@studio.example".into();
    let list = List::of_people([(who("", "claire@studio.example"), Some(&c))], &names());
    assert_eq!(filled(&list, 0, "Hello «Full name»!", &none()), "Hello !");
    assert_eq!(list.missing(2), 1);
}

#[test]
fn quotes_are_left_and_a_field_of_no_list_is_said() {
    let list = List::of_people([(who("Claire", "claire@studio.example"), None)], &names());
    let found = find("Bonjour « Claire », «\u{202f}Claire\u{a0}», «First name» and «Unknown», « First name »", &list.fields);
    assert_eq!(found.spots, [Spot { at: 32..44, field: 0 }]);
    assert_eq!(found.strays, ["Unknown"]);
    // Not over two lines, not past the longest name, not from one quote into another.
    for text in ["«First\nname»", "« «First name", "»First name«", "«»", &format!("«{}»", "x".repeat(NAME_MAX + 1))] {
        assert_eq!(find(text, &list.fields), Found::default(), "{text}");
    }
    assert_eq!(find("« «First name» »", &list.fields).spots, [Spot { at: 2..14, field: 0 }]);
}

#[test]
fn an_empty_field_has_what_is_written_instead() {
    let claire = card("Claire", "Martin", "claire@studio.example");
    let list = List::of_people(
        [(who("", "claire@studio.example"), Some(&claire)), (who("", "bob@studio.example"), None), (who("", "ops@studio.example"), None)],
        &names(),
    );
    let text = "Hello «First name»,";
    assert_eq!(filled(&list, 1, text, &none()), "Hello ,", "nothing, as Word does");
    let instead = BTreeMap::from([("First name".to_string(), "all".to_string())]);
    assert_eq!([0, 1, 2].map(|n| filled(&list, n, text, &instead)), ["Hello Claire,", "Hello all,", "Hello all,"]);
    assert_eq!(list.missing(0), 2);
}

/// What a value says isn't read again: it stays as it is, whatever it looks like.
#[test]
fn a_value_that_looks_like_a_field_stays_as_it_is() {
    let evil = card("«Last name»", "<img src=x>", "claire@studio.example");
    let list = List::of_people([(who("", "claire@studio.example"), Some(&evil))], &names());
    assert_eq!(filled(&list, 0, "«First name» «Last name»", &none()), "«Last name» <img src=x>");
}

#[test]
fn a_value_keeps_its_lines_and_loses_what_a_text_gives_a_meaning_to() {
    assert_eq!(value("  1 Quay\r\n44000\rNantes\0\u{7}  "), ("1 Quay\n44000\nNantes".to_string(), false));
    assert_eq!(value("a\u{fffc}b\u{e005}c\u{e001}d\u{202e}e\u{feff}").0, "abcde");
    assert_eq!(one_line("Claire\nBcc: eve@evil.example\t\n"), "Claire Bcc: eve@evil.example");
    let (long, cut) = value(&"é".repeat(VALUE_MAX + 1));
    assert_eq!((long.chars().count(), cut), (VALUE_MAX, true));
    assert_eq!(value(&format!(" {} \n ", "é".repeat(VALUE_MAX))), ("é".repeat(VALUE_MAX), false));
    // Found by the fuzz target: the space behind a character left out stayed.
    assert_eq!(value("\u{e005} 1 Quay \0"), ("1 Quay".to_string(), false));
}

#[test]
fn a_files_columns_are_fields_and_its_rows_people() {
    let list = of_file(
        "Prénom;Dossier;Adresse de courrier;Société\r\nClaire;2026-01;claire@studio.example;Studio\r\nBob;\"2026-02\nurgent\";Bob <bob@studio.example>;\r\n",
    );
    let columns: Vec<&str> = list.fields.iter().filter(|f| f.is_column()).map(|f| f.name.as_str()).collect();
    assert_eq!(columns, ["Prénom", "Dossier", "Adresse de courrier", "Société"]);
    assert_eq!(filled(&list, 1, "«Prénom»/«Dossier»/«First name»/«Company»", &none()), "Bob/2026-02\nurgent/Bob/");
    assert_eq!(list.people[0].who, who("Claire", "claire@studio.example"), "named by its columns");
    assert_eq!(list.people[1].who, who("Bob", "bob@studio.example"));
}

/// A column called as a contact's field takes its place: one name, one field.
#[test]
fn a_column_takes_the_place_of_the_field_of_its_name() {
    let list = of_file("First name,E-mail,First name\nClaire,claire@studio.example,C.\n");
    let named = |n: &str| list.fields.iter().filter(|f| f.name == n).count();
    assert_eq!((named("First name"), named("First name 2")), (1, 1));
    assert_eq!(filled(&list, 0, "«First name» «First name 2»", &none()), "Claire C.");
    // Found by the fuzz target: the second of two long names was too long to be found in a text.
    let long = "é".repeat(NAME_MAX);
    let list = of_file(&format!("E-mail,{long},{long}\nclaire@studio.example,1,2\n"));
    let text: String = list.fields.iter().filter(|f| f.is_column()).map(|f| written(&f.name)).collect();
    assert_eq!(filled(&list, 0, &text, &none()), "claire@studio.example12");
}

/// What the file doesn't say, the contacts do.
#[test]
fn what_a_file_doesnt_say_the_contacts_do() {
    let claire = card("Claire", "Martin", "claire@studio.example");
    let read = rows("list.csv", b"E-mail,Case\nclaire@studio.example,12\nbob@studio.example,13\n").unwrap();
    let list = List::of_rows(&read, &names(), |a| (a == "claire@studio.example").then_some(&claire));
    assert_eq!(filled(&list, 0, "«First name» «Case»", &none()), "Claire 12");
    assert_eq!(filled(&list, 1, "«First name» «Case»", &none()), " 13");
}

/// Nobody is written to in someone else's place, and nobody is left out unsaid.
#[test]
fn a_row_without_one_address_is_left_out_and_said() {
    let list = of_file(
        "Name,E-mail\nClaire,claire@studio.example\nDan,\nEve,eve@a.example; eve@b.example\nFay,fay at home\n,\"a@x.example / b@x.example\"\nGus,\"gus\"@x.example\nClaire,claire@studio.example\n",
    );
    assert_eq!(list.people.len(), 2, "both rows of an address that's there twice");
    assert_eq!(list.twice, ["claire@studio.example"]);
    let left: Vec<(&str, Why)> = list.left_out.iter().map(|l| (l.who.as_str(), l.why)).collect();
    let expected = [
        ("#7", Why::Unreadable),
        ("Dan", Why::NoAddress),
        ("Eve", Why::Several),
        ("Fay", Why::NotAnAddress),
        ("a@x.example / b@x.example", Why::Several),
    ];
    assert_eq!(left, expected);
}

#[test]
fn a_file_with_no_names_over_its_columns_loses_no_one() {
    let list = of_file("claire@studio.example,Claire\nbob@studio.example,Bob\n");
    assert_eq!(list.people.len(), 2);
    assert_eq!(filled(&list, 0, "«#2»", &none()), "Claire");
    assert_eq!(of_file("claire@studio.example").people.len(), 1);
}

#[test]
fn a_list_too_long_is_refused_whole() {
    let file = |n: usize| format!("E-mail\n{}", (0..n).map(|i| format!("p{i}@studio.example\n")).collect::<String>());
    assert_eq!(rows("l", file(PEOPLE_MAX).as_bytes()).unwrap().rows.len(), PEOPLE_MAX);
    assert_eq!(rows("l", file(PEOPLE_MAX + 240).as_bytes()), Err(NotAList::TooMany(PEOPLE_MAX + 240)));
    assert_eq!(rows("l", b"").unwrap_err(), NotAList::Empty);
    assert_eq!(rows("l", b"PK\x03\x04\x14\0rows").unwrap_err(), NotAList::Spreadsheet);
    assert_eq!(rows("l", b"E-mail;Name\n").unwrap_err(), NotAList::Empty);
    assert_eq!(rows("l", b"Name;Case\nClaire;12\n").unwrap_err(), NotAList::NoAddress);
}

#[test]
fn the_addresses_are_found_whatever_their_column_is_called() {
    let mut read = rows("l", b"Reply to,Contact,Other\nx,claire@studio.example,\ny,bob@studio.example,boss@studio.example\n").unwrap();
    assert_eq!(read.address, 1, "the column with the most");
    assert!(read.take_addresses_from(2) && !read.take_addresses_from(3));
    let list = List::of_rows(&read, &names(), |_| None);
    assert_eq!(list.people.iter().map(|p| p.who.email.as_str()).collect::<Vec<_>>(), ["boss@studio.example"]);
    assert_eq!(list.left_out.len(), 1);
    let wide: String = (0..70).map(|n| format!("c{n},")).collect();
    let read = rows("l", format!("mail,{wide}\nclaire@studio.example\n").as_bytes()).unwrap();
    assert_eq!((read.columns.len(), read.columns_left), (MAX_LIST_COLUMNS, 8));
}

#[test]
fn a_long_value_is_cut_and_said() {
    let list = of_file(&format!("E-mail,Case\nclaire@studio.example,{}\n", "x".repeat(VALUE_MAX * 3)));
    assert_eq!(list.cut, 1);
    assert_eq!(filled(&list, 0, "«Case»", &none()).len(), VALUE_MAX);
}

/// A file read again as it's kept with the message is the same.
#[test]
fn a_file_is_kept_as_it_is() {
    let read = rows("l", "Prénom;E-mail\nClaire;claire@studio.example\n\"x\"y;z\n".as_bytes()).unwrap();
    assert_eq!(read.unread, [3]);
    let kept: Rows = serde_json::from_str(&serde_json::to_string(&read).unwrap()).unwrap();
    assert_eq!(kept, read);
}

#[test]
fn whose_an_address_is() {
    let list = List::of_people([(who("", "claire@studio.example"), None), (who("", "bob@studio.example"), None)], &names());
    assert!(list.is_anothers(0, "Bob@studio.example"));
    assert!(!list.is_anothers(1, "bob@studio.example") && !list.is_anothers(0, "dan@studio.example"));
}

proptest! {
    /// Whatever the values, the text around the fields stays as it is, and each value goes in
    /// whole and once.
    #[test]
    fn only_the_fields_change(before in "[^«»]{0,40}", between in "[^«»]{0,40}", after in "[^«»]{0,40}", given in "\\PC{0,60}", family in "\\PC{0,60}") {
        let c = card(&given, &family, "claire@studio.example");
        let list = List::of_people([(who("", "claire@studio.example"), Some(&c))], &names());
        let text = format!("{before}«First name»{between}«Last name»{after}");
        prop_assert_eq!(filled(&list, 0, &text, &none()), format!("{before}{}{between}{}{after}", value(&given).0, value(&family).0));
    }

    /// No text and no field's name stops it, and each spot is a field's name between guillemets.
    #[test]
    fn any_text_is_looked_through(text in "[«» \nFirst name\u{e9}]{0,200}") {
        let fields = List::of_people([], &names()).fields;
        let found = find(&text, &fields);
        let mut end = 0;
        for s in &found.spots {
            prop_assert!(s.at.start >= end);
            end = s.at.end;
            prop_assert_eq!(text.chars().skip(s.at.start).take(s.at.len()).collect::<String>(), written(&fields[s.field].name));
        }
        prop_assert_eq!(fill(&text, &found.spots, |s| Cow::Owned(written(&fields[s.field].name))), text);
    }

    /// Any file is read or refused, and everyone in it is written to or said.
    #[test]
    fn any_file_is_read_or_refused(bytes in proptest::collection::vec(any::<u8>(), 0..600), rows_of in "([a-z@.;,\"]{0,12}\n){0,8}") {
        for file in [bytes.as_slice(), rows_of.as_bytes()] {
            let Ok(read) = rows("l", file) else { continue };
            let list = List::of_rows(&read, &names(), |_| None);
            prop_assert_eq!(list.people.len() + list.left_out.len(), read.rows.len() + read.unread.len());
            prop_assert!(list.people.iter().all(|p| plain_address(&p.who.email)));
        }
    }
}
