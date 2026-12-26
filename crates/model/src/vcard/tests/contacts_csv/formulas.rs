// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! No cell of the file we write is a formula, wherever a spreadsheet cuts it, and what can't be
//! one is written as it is.

use proptest::prelude::*;

use super::outlook::first;
use super::*;

/// Every piece a spreadsheet set to `;`, or to tabs, can make a cell of: our quotes hold nothing
/// together for it, and are taken off a cell's start (the one that ends a value is left).
fn cells(text: &str) -> impl Iterator<Item = &str> {
    text.trim_start_matches('\u{feff}').split([';', '\t', '\r', '\n']).map(|cell| cell.trim_start_matches(['"', ' ']).trim_end_matches('"'))
}

/// Whether one of them could do something: it begins as a formula does, and has more than words
/// and digits. (An apostrophe inside a word, `- it's`, quotes no other file's name.)
fn formula(cell: &str) -> bool {
    let quotes = |(at, _): (usize, &str)| {
        let (before, after) = (cell.get(..at).unwrap_or_default(), cell.get(at + 1..).unwrap_or_default());
        !(before.ends_with(char::is_alphanumeric) && after.starts_with(char::is_alphanumeric))
    };
    cell.starts_with(['=', '@'])
        || (cell.starts_with(['+', '-']) && (cell.contains(['=', '|', '[', '"', '\\']) || cell.match_indices('\'').any(quotes)))
}

fn written(card: &Card) -> String {
    csv::write(std::slice::from_ref(card))
}

/// A name with a `;` in it gives a cell of its own where the separator is `;`, which our quotes
/// don't keep together: each such piece has its mark, and reads back as it was.
#[test]
fn a_formula_after_a_separator_is_marked() {
    for value in [
        "a;=cmd|' /C calc'!A0;b",
        "a;\"=cmd|' /C calc'!A0",
        "a; =cmd|' /C calc'!A0",
        "=1+1;=2+2",
        "a;'=1+1",
        "a;''=1+1",
        "'=1+1",
        "a;@SUM(A1)",
        "a;-cmd|' /C calc'!A0",
        "a;+cmd|' /C calc'!A0",
    ] {
        for card in [
            Card { name: value.into(), ..Default::default() },
            Card { given: value.into(), family: value.into(), ..Default::default() },
            Card { name: "Sam".into(), note: format!("{value}\n{value}\t{value}\r\n{value}"), ..Default::default() },
            Card { name: "Sam".into(), categories: vec![value.replace(';', " ")], title: value.into(), ..Default::default() },
        ] {
            let text = written(&card);
            assert_eq!(cells(&text).filter(|cell| formula(cell)).collect::<Vec<_>>(), [] as [&str; 0], "{text}");
            assert_eq!(first(&text), card);
        }
    }
}

/// A list in a note stays as it was written; a line of it that could do something is marked.
#[test]
fn a_list_in_a_note_is_left_alone() {
    let list = "À voir :\n- un point\n- l'appeler, zoe@studio.example !\r\n  - et 2 – « déjà » + dit\n---\n-12,5\n- fin";
    let card = |note: &str| Card { name: "Sam".into(), note: note.into(), ..Default::default() };
    let text = written(&card(list));
    assert!(text.contains(&format!("\"{}\"", list.replace("-12,5", "'-12,5"))), "{text}");
    assert_eq!(first(&text).note, list);
    for line in [
        "- cmd|' /C calc'!A0",
        "- HYPERLINK(A1)",
        "- 'file:///tmp/x.ods'#$Sheet1.A1",
        "- [x.xls]a!A1",
        "- \\\\server\\share",
        "- a=b",
        "- ＝1",
        "-x",
        "- x!A1",
        "- @SUM",
    ] {
        let text = written(&card(&format!("À voir :\n{line}\nfin")));
        assert!(text.contains(&format!("\n'{}", line.replace('"', "\"\""))), "{line}: {text}");
        assert_eq!(first(&text).note, format!("À voir :\n{line}\nfin"));
    }
}

/// A number is written as it is, wherever it goes: Outlook and Google would keep the mark. One
/// that someone else marked is read without it.
#[test]
fn a_number_stays_a_number() {
    for number in ["+33 2 40 00 00 01", "+33 (0)2-40.00.00/01", "-12.5", "+33\u{a0}2\u{202f}40"] {
        let card =
            Card { name: "Sam".into(), phones: vec![Typed { value: number.into(), kind: "cell".into() }], note: number.into(), ..Default::default() };
        let text = written(&card);
        let line = text.lines().nth(1).unwrap_or_default();
        assert!(line.contains(&format!(",{number},")) && line.ends_with(&format!(",{number}")) && !line.contains('\''), "{line}");
        assert_eq!(first(&text), card);
        let marked = first(&format!("First Name,Mobile Phone\r\nSam,'{number}\r\n"));
        assert_eq!(marked.phones.first().map(|p| p.value.as_str()), Some(number));
    }
    for more in ["+33 2 40=1", "+a", "-1+cmd|' /C calc'!A0"] {
        let text = written(&Card { name: "Sam".into(), title: more.into(), ..Default::default() });
        assert!(text.contains(&format!(",'{more},")), "{text}");
    }
    // At a line's start, what follows in the other columns is in the same cell elsewhere.
    let text = written(&Card { given: "+1".into(), family: "cmd|' /C calc'!A0".into(), ..Default::default() });
    assert!(text.contains("\r\n'+1,"), "{text}");
}

proptest! {
    /// Any text made of what matters here: no cell is a formula, and it reads back as it was.
    #[test]
    fn no_cell_is_a_formula(
        note in prop::collection::vec(prop::sample::select(&['=', '+', '-', '@', '\'', '"', ';', ',', '\t', '\r', '\n', ' ', '|', '(', '1', 'a', 'é'][..]), 0..40),
        given in prop::collection::vec(prop::sample::select(&['=', '+', '-', '@', '\'', '"', ';', ',', ' ', '|', '1', 'a'][..]), 0..12),
    ) {
        let card = Card { name: "Sam".into(), given: given.into_iter().collect(), note: note.into_iter().collect::<String>().trim_end().to_string(), ..Default::default() };
        let text = written(&card);
        let bad: Vec<&str> = cells(&text).filter(|cell| formula(cell)).collect();
        prop_assert!(bad.is_empty(), "{:?} in {:?}", bad, text);
        prop_assert_eq!(first(&text), card);
    }
}
