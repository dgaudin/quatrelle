// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A date that can be read two ways (`03/04/1980`): the rest of the file says which, or the
//! language of its columns, or nothing does.

use super::*;

/// The birthday, the anniversary and the note of each person of a file.
fn dates(text: &str) -> Vec<[String; 3]> {
    csv::read(text.as_bytes()).unwrap().cards.into_iter().map(|c| [c.birthday, c.anniversary, c.note]).collect()
}

fn said(birthday: &str, anniversary: &str, note: &str) -> [String; 3] {
    [birthday, anniversary, note].map(String::from)
}

/// One date with its 25th first, or second, says it of the whole file: in another column, in a
/// later line, even one that gives nobody.
#[test]
fn a_file_says_its_own_order() {
    let day_first = "First Name,Birthday,Anniversary\r\nSam,03/04/1980,\r\nIna,,25/12/2001\r\nTom,,1.2.2003\r\n";
    assert_eq!(dates(day_first), [said("1980-04-03", "", ""), said("", "2001-12-25", ""), said("", "2003-02-01", "")]);
    let month_first = "First Name,Birthday,Anniversary\r\nSam,03/04/1980,\r\n,,12/25/2001\r\n";
    assert_eq!(dates(month_first), [said("1980-03-04", "", "")]);
    let french = "Prénom;Anniversaire;Anniversaire de mariage ou fête\r\nSam;03/04/1980;\r\nIna;;12/25/2001\r\n";
    assert_eq!(dates(french), [said("1980-03-04", "", ""), said("", "2001-12-25", "")], "the file before the language of its columns");
}

/// Both orders in one file: nothing is worked out, not even from its columns' language. What can
/// be read one way only still is.
#[test]
fn a_file_that_contradicts_itself_says_nothing() {
    for (columns, name) in [("First Name,Birthday,Anniversary", "Birthday"), ("Prénom,Anniversaire,Anniversaire de mariage ou fête", "Anniversaire")]
    {
        let text = format!("{columns}\r\nSam,03/04/1980,\r\nIna,25/12/2001,\r\nTom,,12/25/2001\r\n");
        assert_eq!(dates(&text), [said("", "", &format!("{name}: 03/04/1980")), said("2001-12-25", "", ""), said("", "2001-12-25", "")]);
    }
}

/// Outlook's French columns are a day-first computer's; English ones may be anyone's.
#[test]
fn the_columns_language_says_it_when_the_file_doesnt() {
    assert_eq!(dates("Prénom;Anniversaire;Anniversaire de mariage ou fête\r\nSam;03/04/1980;5/6/2001\r\n"), [said("1980-04-03", "2001-06-05", "")]);
    assert_eq!(dates("First Name,Birthday\r\nSam,03/04/1980\r\n"), [said("", "", "Birthday: 03/04/1980")]);
    assert_eq!(dates("First Name,Birthday\r\nSam,05/05/1980\r\n"), [said("1980-05-05", "", "")], "the same day either way");
}

/// What isn't a date says nothing of the others, and a year of two digits is still not read.
#[test]
fn only_a_real_date_says_the_order() {
    for other in ["99/12/1980", "31/02/1980", "13/13/1980", "25/12/80", "80/12/25", "25/12", "1980/25/12", "25/12/1980/1", "x25/12/1980"] {
        let read = dates(&format!("First Name,Birthday\r\nSam,03/04/1980\r\nIna,{other}\r\n"));
        assert_eq!(read, [said("", "", "Birthday: 03/04/1980"), said("", "", &format!("Birthday: {other}"))], "{other}");
    }
    assert_eq!(dates("Prénom;Anniversaire\r\nSam;03/04/80\r\n"), [said("", "", "Anniversaire: 03/04/80")]);
}

/// The whole file is looked at, past the most contacts read; a cell of a megabyte costs nothing.
#[test]
fn the_last_line_says_it_of_the_first() {
    let mut text = String::from("First Name,Birthday,Anniversary\r\nSam,03/04/1980,\r\n");
    text.push_str(&"x,,\r\n".repeat(csv::MAX_ROWS + 10));
    let undecided = csv::read(text.as_bytes()).unwrap();
    assert_eq!(undecided.cards.first().map(|c| c.note.as_str()), Some("Birthday: 03/04/1980"));
    text.push_str("Ina,,25/12/2001\r\n");
    let read = csv::read(text.as_bytes()).unwrap();
    assert_eq!(read.cards.first().map(|c| c.birthday.as_str()), Some("1980-04-03"));
    assert_eq!((read.cards.len(), read.unread), (undecided.cards.len(), undecided.unread + 1), "and nobody is counted twice");

    let started = std::time::Instant::now();
    for cell in ["9/".repeat(500_000), "9".repeat(1_000_000), "03/04/1980 ".repeat(90_000)] {
        let text = format!("First Name,Birthday\r\n{}", format!("Sam,{cell}\r\n").repeat(15));
        assert_eq!(csv::read(text.as_bytes()).unwrap().cards.len(), 15);
    }
    assert!(started.elapsed() < std::time::Duration::from_secs(20), "took {:?}", started.elapsed());
}
