// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A file's cards read one at a time say what the whole text does, and a hostile file is held to
//! one card's bound, not to its own length.

use std::io::{BufReader, Read};

use proptest::prelude::*;

use super::*;

/// The cards read, and how many couldn't be.
fn each(bytes: &[u8], piece: usize) -> (Vec<Card>, usize) {
    let (mut cards, mut lost) = (Vec::new(), 0);
    read_each(&mut BufReader::with_capacity(piece, bytes), |card| {
        match card {
            Some(c) => cards.push(c),
            None => lost += 1,
        }
        true
    })
    .unwrap();
    (cards, lost)
}

/// The names and notes of a file's cards.
fn said(bytes: &[u8]) -> (Vec<String>, usize) {
    let (cards, lost) = each(bytes, 64);
    (cards.into_iter().map(|c| format!("{}{}", c.name, c.note)).collect(), lost)
}

#[test]
fn a_card_that_isnt_whole_is_counted() {
    let good = "BEGIN:VCARD\r\nFN:Ana\r\nEND:VCARD\r\n";
    assert_eq!(
        said(format!("{good}BEGIN:VCARD\r\nFN:Ben\r\n{good}").as_bytes()),
        (vec!["Ana".into(), "Ana".into()], 1),
        "begun again before its end"
    );
    assert_eq!(said(format!("{good}BEGIN:VCARD\r\nFN:Ben\r\nEND:VCA").as_bytes()), (vec!["Ana".into()], 1), "a file cut short");
    assert_eq!(said(format!("junk\r\nEND:VCARD\r\n{good}\r\n\r\nFN:nobody").as_bytes()), (vec!["Ana".into()], 0));
    assert_eq!(said(b"BEGIN:VCARD\nFN:Ana\nEND:VCARD").0, ["Ana"], "its last line without an end");
    // The mark some programs put before UTF-8 hid the first card.
    let marked = format!("\u{feff}{good}");
    assert_eq!(said(marked.as_bytes()).0, ["Ana"]);
    assert_eq!(parse(&marked).len(), 1);
}

/// It stops when it's told to.
#[test]
fn the_reading_stops_when_told() {
    let text = "BEGIN:VCARD\nFN:Ana\nEND:VCARD\n".repeat(10);
    let mut seen = 0;
    read_each(&mut text.as_bytes(), |_| {
        seen += 1;
        seen < 3
    })
    .unwrap();
    assert_eq!(seen, 3);
}

/// `count` times `piece`, made as it's read: a file of any length that nobody holds.
struct Endless {
    piece: &'static [u8],
    count: usize,
    at: usize,
}

impl Read for Endless {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let mut n = 0;
        while n < out.len() && self.count > 0 {
            let part = &self.piece[self.at..];
            let k = part.len().min(out.len() - n);
            out[n..n + k].copy_from_slice(&part[..k]);
            (n, self.at) = (n + k, self.at + k);
            if self.at == self.piece.len() {
                (self.at, self.count) = (0, self.count - 1);
            }
        }
        Ok(n)
    }
}

/// A card of 100 MB, as one line, as a folded one, as a quoted-printable one, or as a million
/// lines: it's let go of, those around it are read, and little of it is ever held.
#[test]
fn a_card_past_its_bound_is_let_go_of() {
    let good: &[u8] = b"\r\nEND:VCARD\r\nBEGIN:VCARD\r\nFN:After\r\nEND:VCARD\r\n";
    for (what, head, piece) in [
        ("one line", "NOTE:", &b"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"[..]),
        ("a folded line", "NOTE:", b"\r\n xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"),
        ("quoted-printable", "NOTE;ENCODING=QUOTED-PRINTABLE:", b"=\r\nxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"),
        ("many lines", "FN:X\r\n", b"X-LINE:xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\r\n"),
        ("lines in no card", "END:VCARD\r\nX:", b"\r\n xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"),
    ] {
        let first = format!("BEGIN:VCARD\r\nFN:Before\r\nEND:VCARD\r\nBEGIN:VCARD\r\nFN:Big\r\n{head}");
        let long = Endless { piece, count: 100_000_000 / piece.len(), at: 0 };
        let (mut names, mut lost) = (Vec::new(), 0);
        let started = std::time::Instant::now();
        read_each(&mut BufReader::new(first.as_bytes().chain(long).chain(good)), |card| {
            match card {
                Some(c) => names.push(c.name),
                None => lost += 1,
            }
            true
        })
        .unwrap();
        let whole = what == "lines in no card";
        let expected: &[&str] = if whole { &["Before", "Big", "After"] } else { &["Before", "After"] };
        assert_eq!((names, lost), (expected.iter().map(|n| n.to_string()).collect::<Vec<_>>(), usize::from(!whole)), "{what}");
        println!("{what}: {:?}", started.elapsed());
        assert!(started.elapsed() < std::time::Duration::from_secs(20), "{what}: {:?}", started.elapsed());
    }
}

/// An address book in one file: each card comes back as it is, with its picture and the lines of
/// other programs, whatever its values hold.
#[test]
fn an_address_book_in_one_file_comes_back_whole() {
    let card = |n: usize| {
        let mut c = Card {
            uid: format!("u{n}"),
            name: format!("Zoé\r\nEND:VCARD\r\nBEGIN:VCARD \u{202e}{n}").replace("\r\n", " "),
            note: format!("ligne {n}\nEND:VCARD\nBEGIN:VCARD\nUID:planted\nFN:Planted"),
            title: "a;b,c\\d\\n".into(),
            emails: (0..8).map(|i| Typed { value: format!("p{n}x{i}@example.com"), kind: "home".into() }).collect(),
            ims: vec![Typed { value: "zoe@chat.example".into(), kind: String::new() }],
            extra: vec![format!("X-ABLABEL;X=\"a:b\":{}", "é".repeat(200)), "X-SOCIALPROFILE;TYPE=x:https://x.example/z".into()],
            ..Default::default()
        };
        c.set_photo(Some(("png", &vec![n as u8; 3000])));
        c
    };
    let cards: Vec<Card> = (0..300).map(card).collect();
    let text: String = cards.iter().map(write).collect();
    let (back, lost) = each(text.as_bytes(), 4096);
    assert_eq!((back.len(), lost), (300, 0));
    for (was, now) in cards.iter().zip(back) {
        assert_eq!(*was, Card { as_written: Default::default(), ..now });
    }
}

const PIECES: &[&str] = &[
    "BEGIN:VCARD",
    "END:VCARD",
    "begin:vcard ",
    "item1.END:VCARD",
    "FN:Ana",
    "FN:",
    "NOTE:a\\nb",
    "NOTE;ENCODING=QUOTED-PRINTABLE:a=",
    "=C3=A9",
    " more",
    "\tmore",
    " END:VCARD",
    "X:1",
    "VERSION:3.0",
    "EMAIL;TYPE=\"a:b\":x@y",
    "KIND:group",
    "MEMBER:mailto:a@b.example",
    "\u{feff}",
    "é",
    "",
];

proptest! {
    /// Whatever the lines, and however they reach it, reading them one at a time gives what
    /// reading the whole text does.
    #[test]
    fn one_at_a_time_or_all_at_once(
        lines in prop::collection::vec((prop::sample::select(PIECES), any::<bool>()), 0..40),
        ended in any::<bool>(),
        piece in 1usize..40,
    ) {
        let mut text: String = lines.iter().map(|(l, cr)| format!("{l}{}", if *cr { "\r\n" } else { "\n" })).collect();
        if !ended {
            text.truncate(text.trim_end_matches(['\r', '\n']).len());
        }
        prop_assert_eq!(each(text.as_bytes(), piece).0, parse(&text));
    }
}
