// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message's header fields as anyone may write them: addresses broken by a comment, a fold or
//! a control character, a quote inside a boundary, and more recipients than anyone writes to.

use super::*;

mod importance;

fn from(field: &[u8]) -> EmailAddress {
    let raw = [b"From: ", field, b"\r\nSubject: s\r\n\r\nbody\r\n"].concat();
    let shown = parse(&raw).unwrap().from;
    // The list says the same sender as the reading pane.
    assert_eq!(summary_from_header(&raw, MessageKey::default(), Flags::default(), 0, 0).from, shown);
    shown
}

/// A comment or a folded line inside an address's domain leaves it whole. Before, the rest went
/// to the name: `ana@bank.co(x).example` was shown, answered and checked as `ana@bank.co`.
#[test]
fn a_domain_stays_whole_through_a_comment_or_a_fold() {
    for (field, email) in [
        (&b"ana@(x)bank.example"[..], "ana@bank.example"),
        (b"ana@bank.co(x).example", "ana@bank.co.example"),
        (b"ana@bank.co\r\n .example", "ana@bank.co.example"),
        (b"Ana <ana@bank.co(x).example>", "ana@bank.co.example"),
    ] {
        assert_eq!(from(field).email, email, "{}", String::from_utf8_lossy(field));
    }
}

/// An address with a control character in it is none: a bare CR or a NUL no longer reaches the
/// screen, an answer or a command to the server.
#[test]
fn an_address_with_a_control_character_is_none() {
    for field in [&b"ana@bank.example\r@evil.example"[..], b"ana@bank.example\0.evil.example", b"Ana <ana\x07@bank.example>"] {
        let shown = from(field);
        assert_eq!(shown.email, "", "{}", String::from_utf8_lossy(field).escape_debug());
    }
    // The other recipients stay.
    let raw = b"From: a@x.example\r\nTo: Bo <bo@x.example>, cy\0@x.example, di@x.example\r\n\r\nbody\r\n";
    let to: Vec<String> = parse(raw).unwrap().to.into_iter().map(|a| a.email).collect();
    assert_eq!(to, ["bo@x.example", "di@x.example"]);
}

/// A quote inside a boundary that isn't quoted is part of it: the parts are found, and the
/// attached file with them.
#[test]
fn a_quote_inside_a_boundary_is_part_of_it() {
    let raw = b"From: a@x.example\r\nContent-Type: multipart/mixed; boundary=<\"\">\r\n\r\n\
        --<\"\">\r\nContent-Type: text/plain\r\n\r\nHello\r\n\
        --<\"\">\r\nContent-Type: application/pdf; name=a.pdf\r\nContent-Disposition: attachment; filename=a.pdf\r\n\r\n%PDF\r\n\
        --<\"\">--\r\n";
    let p = parse(raw).unwrap();
    assert_eq!(p.text.trim(), "Hello");
    assert_eq!(p.attachments.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["a.pdf"]);
}

/// A header made of a million recipients isn't read into as many addresses (many times the
/// message's size in memory): what's past a mebibyte of header is left out, the body stays.
#[test]
fn a_flood_of_recipients_is_left_out() {
    let mut raw = b"From: Ana <ana@x.example>\r\nSubject: Hi\r\nTo: ".to_vec();
    raw.extend(b"a@b.example,".repeat(200_000));
    raw.extend_from_slice(b"z@b.example\r\n\r\nThe body\r\n");
    let p = parse(&raw).unwrap();
    assert!(p.to.len() < 100_000, "{} recipients", p.to.len());
    assert_eq!((p.from.email.as_str(), p.subject.as_str(), p.text.trim()), ("ana@x.example", "Hi", "The body"));
    // A long list as a real one may be is whole.
    let mut raw = b"From: Ana <ana@x.example>\r\nTo: ".to_vec();
    raw.extend(b"someone.somewhere@department.example, ".repeat(5_000));
    raw.extend_from_slice(b"z@b.example\r\nSubject: Hi\r\n\r\nThe body\r\n");
    let p = parse(&raw).unwrap();
    assert_eq!((p.to.len(), p.subject.as_str()), (5_001, "Hi"));
}

/// A filter's own mark, as SpamAssassin writes it; anything else, or nothing, isn't one.
#[test]
fn mail_marked_as_junk_by_the_server_is_seen_as_such() {
    let marked = |head: &str| {
        let raw = format!("From: a@example.org\r\nTo: b@example.com\r\nSubject: s\r\n{head}\r\nHello\r\n");
        let key = quatrelle_model::MessageKey { account: "a".into(), folder: "INBOX".into(), validity: 1, uid: 1 };
        summary_from_full(raw.as_bytes(), key, Default::default(), 0, 0).marked_junk
    };
    for yes in [
        "X-Spam-Flag: YES\r\n",
        "x-spam-flag: yes\r\n",
        "X-Spam-Status: Yes, score=9.1 required=5.0\r\n",
        "X-Spam-Flag: NO\r\nX-Spam-Status: Yes\r\n",
    ] {
        assert!(marked(yes), "{yes}");
    }
    for no in
        ["", "X-Spam-Flag: NO\r\n", "X-Spam-Flag:\r\n", "X-Spam-Status: No, score=0.1\r\n", "X-Spam-Status: yesterday\r\n", "X-Spam-Flag: \u{e9}\r\n"]
    {
        assert!(!marked(no), "{no}");
    }
}
