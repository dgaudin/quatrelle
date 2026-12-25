// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! How a spreadsheet leaves a contacts file: lines with nothing, dates nobody gave, and the
//! separator said on the first line.

use super::outlook::first;
use super::*;

/// A line that holds nothing isn't one that can't be read, wherever it is and whatever its
/// separators; those that hold something and give nobody are counted, all of them.
#[test]
fn blank_lines_are_passed_over() {
    let read = csv::read(b"\r\n;;\r\nFirst Name;Notes;Birthday\r\n\r\nSam;;\r\n;;\r\n \t;\"\";\r\nIna;;\r\n;A note;\r\n\n\n").unwrap();
    assert_eq!(read.cards.iter().map(|c| c.given.as_str()).collect::<Vec<_>>(), ["Sam", "Ina"]);
    assert_eq!(read.unread, 1, "the note alone");
    // Excel writes them to the end of a sheet: they don't count among the most rows read.
    let text = format!("First Name,Notes\r\n{}Sam,\r\n", ",\r\n".repeat(csv::MAX_ROWS + 10));
    let read = csv::read(text.as_bytes()).unwrap();
    assert_eq!((read.cards.len(), read.unread), (1, 0));
    let text = format!("First Name,Notes\r\n{}", ",x\r\n".repeat(csv::MAX_ROWS + 10));
    assert_eq!(csv::read(text.as_bytes()).unwrap().unread, csv::MAX_ROWS + 10, "each is counted, past the most too");
}

/// Outlook writes `0/0/00` for a date nobody gave.
#[test]
fn a_date_of_zeros_is_none() {
    for date in ["0/0/00", "00/00/00", "0/0/0000", "00.00.0000", "0000-00-00", "0000-00-00T00:00:00"] {
        let card = first(&format!("First Name,Birthday,Anniversary\r\nSam,{date},{date}\r\n"));
        assert_eq!((card.birthday.as_str(), card.anniversary.as_str(), card.note.as_str()), ("", "", ""), "{date}");
    }
    for said in ["10/0/00", "Tuesday", "?"] {
        assert_eq!(first(&format!("First Name,Birthday\r\nSam,{said}\r\n")).note, format!("Birthday: {said}"), "one that says something is kept");
    }
}

/// Excel is told the separator on a first line of its own.
#[test]
fn the_separator_said_first_is_taken() {
    for (line, sep) in [("sep=;", ";"), ("SEP=,", ","), ("\"sep=;\"", ";"), ("sep=\t", "\t"), ("sep=|", "|")] {
        let text = format!("{line}\r\nFirst Name{sep}Last Name\r\nSam{sep}Okafor\r\n");
        for bytes in [text.clone().into_bytes(), format!("\u{feff}{text}").into_bytes(), marked_utf16(&text, true)] {
            let read = csv::read(&bytes).unwrap();
            let card = read.cards.first().unwrap();
            assert_eq!((card.given.as_str(), card.family.as_str(), read.unread), ("Sam", "Okafor", 0), "{line}");
        }
    }
    // One that isn't the file's own, or says nothing: the columns say it.
    assert_eq!(first("sep=;\r\nFirst Name,Last Name\r\nSam,Okafor\r\n").family, "Okafor");
    for nothing in ["sep=\r\n", "sep=;", "sep=ab\r\nFirst Name\r\nSam\r\n", "sep=\"\r\nFirst Name\r\nSam\r\n"] {
        assert!(csv::read(nothing.as_bytes()).is_none(), "{nothing:?}");
    }
}

/// Hostile shapes within the most bytes read: linear, whatever they are made of.
#[test]
fn a_full_file_is_read_in_a_bounded_time() {
    let most = csv::MAX_INPUT_BYTES;
    let head = b"First Name,Notes,Phone 1 - Value\r\n".to_vec();
    let fill = |piece: &[u8]| [head.clone(), piece.repeat((most - head.len()) / piece.len())].concat();
    for (what, bytes) in [
        ("commas", vec![b','; most]),
        ("empty lines", fill(b"\n")),
        ("blank lines", fill(b",\n")),
        ("notes alone", fill(b",x\n")),
        ("names", fill(b"x\n")),
        ("a quote never closed", [head.clone(), b"\"".to_vec(), vec![b'a'; most - head.len() - 1]].concat()),
        ("quotes", fill(b"\"\"\"\",")),
        ("wide rows", fill(format!("{}\n", "x,".repeat(csv::MAX_COLUMNS)).as_bytes())),
        ("names shown", {
            let words = "ab ".repeat(170_000);
            let row = format!("{words},x@y.example,{words}\n");
            format!("First Name,E-mail Address,E-mail Display Name\n{}", row.repeat((most - 60) / row.len())).into_bytes()
        }),
        ("dates that say nothing", [b"First Name,Birthday\n".to_vec(), b"x,03/04/1980\n".repeat((most - 20) / 13)].concat()),
        ("values in a cell", fill(b"x,,1 ::: 2 ::: 3 ::: 4 ::: 5\n")),
    ] {
        assert!(bytes.len() <= most);
        let started = std::time::Instant::now();
        let read = csv::read(&bytes);
        let took = started.elapsed();
        println!("{what}: {took:?}, {:?}", read.map(|r| (r.cards.len(), r.unread)));
        assert!(took < std::time::Duration::from_secs(30), "{what}: {took:?}");
    }
}
