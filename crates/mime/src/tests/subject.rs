// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A received message's subject changed (issue #392): the field replaced in place, the rest of
//! the source as it was.

use super::*;

const MAIL: &[u8] = b"From: Ann <ann@studio.example>\r\nSubject: Invoice\r\nMessage-ID: <i1@studio.example>\r\n\r\nSubject: in the body\r\n";

#[test]
fn the_subject_is_replaced_and_nothing_else() {
    let out = with_subject(MAIL, "[Paid] Invoice");
    assert_eq!(
        String::from_utf8_lossy(&out),
        "From: Ann <ann@studio.example>\r\nSubject: [Paid] Invoice\r\nMessage-ID: <i1@studio.example>\r\n\r\nSubject: in the body\r\n"
    );
    assert_eq!(parse(&out).unwrap().subject, "[Paid] Invoice");
    // Done twice, it's the same as once.
    assert_eq!(with_subject(&out, "[Paid] Invoice"), out);
}

#[test]
fn other_scripts_are_encoded_and_read_back() {
    for s in ["Rückfrage: Angebot", "Счёт оплачен", "請求書 ✅", "a".repeat(400).as_str()] {
        let out = with_subject(MAIL, s);
        let text = String::from_utf8_lossy(&out);
        assert_eq!(parse(&out).unwrap().subject, s, "{text}");
        // Every header line short enough, and the body untouched.
        assert!(text.lines().all(|l| l.len() <= 998), "{text}");
        assert!(out.ends_with(b"\r\n\r\nSubject: in the body\r\n"), "{text}");
    }
}

#[test]
fn line_breaks_and_controls_never_reach_the_header() {
    let out = with_subject(MAIL, "Two\r\nBcc: eve@evil.example\n\tlines\u{0}");
    let p = parse(&out).unwrap();
    assert_eq!(p.subject, "Two  Bcc: eve@evil.example  lines");
    assert!(!String::from_utf8_lossy(&out).contains("\r\nBcc:"));
    assert_eq!(clean_subject("  x  "), "x");
    assert_eq!(clean_subject(&"y".repeat(SUBJECT_MAX + 50)).chars().count(), SUBJECT_MAX);
}

#[test]
fn folded_duplicate_and_missing_subjects() {
    // Folded, written in lower case, and a second one: the first replaced whole, the other gone.
    let raw = b"subject: one\r\n two\r\nTo: b@studio.example\r\nSUBJECT: again\r\n\r\nbody";
    let out = with_subject(raw, "New");
    assert_eq!(String::from_utf8_lossy(&out), "Subject: New\r\nTo: b@studio.example\r\n\r\nbody");
    // None: added at the header's end.
    let out = with_subject(b"To: b@studio.example\r\n\r\nbody", "Added");
    assert_eq!(String::from_utf8_lossy(&out), "To: b@studio.example\r\nSubject: Added\r\n\r\nbody");
    // Bare LFs stay bare.
    let out = with_subject(b"To: b@studio.example\nSubject: old\n\nbody\r\n", "Sch\u{f6}n");
    let text = String::from_utf8_lossy(&out);
    assert!(!text.split("\n\n").next().unwrap_or_default().contains('\r'), "{text}");
    assert_eq!(parse(&out).unwrap().subject, "Sch\u{f6}n");
    // No blank line at all, no line end at the end, or nothing: still a header with a subject.
    assert_eq!(with_subject(b"To: b@studio.example", "x"), b"To: b@studio.example\r\nSubject: x\r\n".to_vec());
    assert_eq!(with_subject(b"", "x"), b"Subject: x\r\n".to_vec());
    // Empty: an empty subject, still one field.
    let out = with_subject(MAIL, "");
    assert_eq!(String::from_utf8_lossy(&out).matches("Subject:").count(), 2, "the header's and the body's");
    assert_eq!(parse(&out).unwrap().subject, "");
}

#[test]
fn the_same_source_whatever_its_line_ends() {
    let lf: Vec<u8> = MAIL.iter().copied().filter(|b| *b != b'\r').collect();
    assert!(same_source(MAIL, &lf));
    assert!(same_source(MAIL, MAIL));
    assert!(!same_source(MAIL, &with_subject(MAIL, "Other")));
    // One letter apart in the body, the same length: not the same.
    let other = String::from_utf8_lossy(MAIL).replace("in the body", "in the bodx");
    assert!(!same_source(MAIL, other.as_bytes()));
    assert!(!same_source(MAIL, &MAIL[..MAIL.len() - 1]));
}

/// A stranger's subject: no character that ends a line anywhere (the Unicode line and paragraph
/// separators, NEL, a lone CR) nor any other control character reaches the header; cut at its
/// characters, never inside one; and what's written is read back as typed.
#[test]
fn a_hostile_subject_stays_one_line_of_text() {
    for s in ["a\rBcc: eve@evil.example", "a\u{2028}b\u{2029}c", "a\u{85}Bcc: x", "a\u{1b}[31mred", "\u{7f}del"] {
        let out = with_subject(MAIL, s);
        let head = String::from_utf8_lossy(&out[..header_end(&out).unwrap().start]).into_owned();
        assert_eq!(head.matches("\r\n").count(), head.matches('\n').count(), "{head:?}");
        assert!(!head.contains("\nBcc:"), "{head:?}");
        assert!(!head.chars().any(|c| (c.is_control() && c != '\r' && c != '\n') || c == '\u{2028}' || c == '\u{2029}'), "{head:?}");
        assert_eq!(parse(&out).unwrap().subject, clean_subject(s), "{head:?}");
        assert!(same_but_subject(MAIL, &out), "{head:?}");
    }
    // Cut at a character, however many bytes it takes.
    let long = "\u{e9}\u{1f600}".repeat(SUBJECT_MAX);
    let cut = clean_subject(&long);
    assert_eq!(cut.chars().count(), SUBJECT_MAX);
    let out = with_subject(MAIL, &long);
    assert_eq!(parse(&out).unwrap().subject, cut);
    assert!(String::from_utf8_lossy(&out).lines().all(|l| l.len() <= 998));
    // Text that looks like an encoded word is read back as it was typed, not decoded.
    let out = with_subject(MAIL, "=?utf-8?B?QmNjOiBldmU=?=");
    assert_eq!(parse(&out).unwrap().subject, "=?utf-8?B?QmNjOiBldmU=?=");
}

/// What tells a copy from its message: the same source but for its `Subject:` fields, whatever
/// else; one byte apart anywhere else, in the header or the body, is another message.
#[test]
fn the_same_message_but_for_its_subject() {
    let out = with_subject(MAIL, "[Paid] Invoice");
    assert!(same_but_subject(MAIL, &out) && same_but_subject(&out, MAIL));
    // Folded, doubled, missing, or a header that never ends: still the same message.
    for raw in [&b"subject: one\r\n two\r\nTo: b@studio.example\r\nSUBJECT: again\r\n\r\nbody"[..], b"To: b@studio.example", b"", b"To: b\n\nbody"] {
        assert!(same_but_subject(raw, &with_subject(raw, "New")), "{:?}", String::from_utf8_lossy(raw));
    }
    let other_header = String::from_utf8_lossy(&out).replace("From: Ann", "From: Eve");
    assert!(!same_but_subject(MAIL, other_header.as_bytes()));
    let other_body = String::from_utf8_lossy(&out).replace("in the body", "in the bodx");
    assert!(!same_but_subject(MAIL, other_body.as_bytes()));
    let shorter = &out[..out.len() - 1];
    assert!(!same_but_subject(MAIL, shorter));
    // A field moved out of the header into the body, or the blank line moved: not the same.
    assert!(!same_but_subject(b"A: 1\r\nB: 2\r\n\r\nbody", b"A: 1\r\n\r\nB: 2\r\nbody"));
}

/// The Message-ID read from the header alone, never the body, whatever the line ends.
#[test]
fn the_message_id_is_the_headers() {
    assert_eq!(written_message_id(MAIL), "i1@studio.example");
    assert_eq!(written_message_id(b"To: b\nMessage-ID:\n <x@y>\n\nbody"), "x@y");
    assert_eq!(written_message_id(b"To: b\r\n\r\nMessage-ID: <body@y>\r\n"), "");
    assert_eq!(header_end(b"A: 1\r\n\r\nb"), Some(6..8));
    assert_eq!(header_end(b"A: 1\n\nb"), Some(5..6));
    assert_eq!(header_end(b"A: 1"), None);
}

/// The copy read back is the one put: one changed anywhere but its subject, or whose subject
/// reads otherwise, is not.
#[test]
fn a_copy_read_back_is_checked() {
    let put = with_subject(MAIL, "[Paid] Invoice");
    assert!(is_copy_of(&put, &put, "[Paid] Invoice"));
    assert!(is_copy_of(&put, &put, "  [Paid]\tInvoice ".replace('\t', " ").trim()));
    assert!(!is_copy_of(&put, MAIL, "[Paid] Invoice"), "the message itself");
    let refolded = String::from_utf8_lossy(&put).replace("Subject: [Paid] Invoice", "Subject: =?utf-8?Q?=5BPaid=5D_Invoice?=");
    assert!(is_copy_of(&put, refolded.as_bytes(), "[Paid] Invoice"), "the subject written another way");
    let other = String::from_utf8_lossy(&put).replace("in the body", "in the bodY");
    assert!(!is_copy_of(&put, other.as_bytes(), "[Paid] Invoice"));
    assert!(!is_copy_of(&put, &put, "[Paid] Invoice 2"));
}
