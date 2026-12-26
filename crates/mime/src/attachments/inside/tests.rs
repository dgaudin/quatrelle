// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What attached files say, and what hostile ones don't cost.

use std::time::{Duration, Instant};

use super::samples::*;
use super::*;

/// The files' text of a message with these.
fn read(files: &[(&str, &str, &[u8])]) -> FilesText {
    files_text(&message(files), &mut || true)
}

/// The text of one file, empty when it gives none.
fn one(name: &str, mime: &str, data: &[u8]) -> String {
    let mut got = read(&[(name, mime, data)]);
    assert!(got.files.len() <= 1, "{:?}", got.files);
    got.files.pop().map(|f| f.text).unwrap_or_default()
}

const DOCX: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";

#[test]
fn a_pdf_says_its_lines() {
    let got = read(&[("Invoice.pdf", "application/pdf", &pdf(&["Invoice 2026-118", "Total due: 1 240,50 EUR"]))]);
    assert_eq!(got.files, [FileText { name: "Invoice.pdf".into(), text: "Invoice 2026-118\nTotal due: 1 240,50 EUR".into() }]);
    assert_eq!((got.broken, got.stopped), (0, false));
}

/// Letters placed one by one, words apart by a gap alone, a line drawn twice (filled, then
/// outlined), text nobody sees behind a scan, and accents.
#[test]
fn letters_make_words_by_where_they_are() {
    let page = |content: &[u8]| one("a.pdf", "application/pdf", &page_with("", content, &[]));
    assert_eq!(page(b"BT /F1 12 Tf 72 700 Td [(Bud) 20 (get) -400 (review)] TJ ET"), "Budget review");
    assert_eq!(page(b"BT /F1 12 Tf 1 0 0 1 72 700 Tm (left) Tj 1 0 0 1 300 700 Tm (right) Tj 1 0 0 1 72 650 Tm (under) Tj ET"), "left right\nunder");
    assert_eq!(page(b"BT /F1 12 Tf 2 Tr 72 700 Td (once) Tj ET"), "once");
    assert_eq!(page(b"BT /F1 12 Tf 3 Tr 72 700 Td (behind the scan) Tj ET"), "behind the scan");
    assert_eq!(page(b"BT /F1 12 Tf 72 700 Td (R\xe9sum\xe9) Tj ET"), "R\u{e9}sum\u{e9}");
}

/// Base 85 over the packing, as a common library of invoicing programs writes every page.
#[test]
fn a_page_written_in_base_85_is_read() {
    let packed = deflated(b"BT /F1 12 Tf 72 700 Td (quarterly figures) Tj ET");
    let mut letters = String::new();
    for c in packed.chunks(4) {
        let mut four = [0u8; 4];
        four[..c.len()].copy_from_slice(c);
        let mut n = u32::from_be_bytes(four);
        let mut five = [0u8; 5];
        for d in five.iter_mut().rev() {
            *d = b'!' + u8::try_from(n % 85).unwrap();
            n /= 85;
        }
        letters.extend(five[..=c.len()].iter().map(|b| char::from(*b)));
    }
    letters.push_str("~>");
    let pdf = page_with("/Filter [/ASCII85Decode /FlateDecode]", letters.as_bytes(), &[]);
    assert_eq!(one("a.pdf", "application/pdf", &pdf), "quarterly figures");
}

#[test]
fn an_office_file_says_what_is_written_in_it() {
    let word = zip(&[
        ("word/footnotes.xml", "<w:footnotes><w:p><w:r><w:t>See appendix</w:t></w:r></w:p></w:footnotes>"),
        (
            "word/document.xml",
            "<?xml version=\"1.0\"?><w:document><w:body><w:p><w:r><w:t>Lease </w:t></w:r><w:r><w:t>agree</w:t></w:r><w:r><w:t>ment &amp; terms</w:t></w:r></w:p>\
             <w:p><w:r><w:delText>struck out</w:delText><w:t>One</w:t><w:tab/><w:t>two</w:t></w:r></w:p></w:body></w:document>",
        ),
        ("word/styles.xml", "<w:styles><w:t>Heading</w:t></w:styles>"),
    ]);
    assert_eq!(one("lease.docx", DOCX, &word), "Lease agreement & terms\nOne two\nSee appendix");
    // By what's in it, whatever it's called.
    assert_eq!(one("lease", "application/octet-stream", &word), "Lease agreement & terms\nOne two\nSee appendix");
    let excel = zip(&[
        ("xl/workbook.xml", "<workbook><sheets><sheet name=\"Q3 &lt;draft&gt;\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>"),
        ("xl/sharedStrings.xml", "<sst><si><t>Travel</t></si><si><r><t>Ho</t></r><r><t>tel</t></r><rPh><t>kana</t></rPh></si></sst>"),
        (
            "xl/worksheets/sheet1.xml",
            "<worksheet><sheetData><row r=\"900\"><c r=\"A900\" t=\"s\"><v>1</v></c><c r=\"B900\"><v>4815.16</v></c><c t=\"inlineStr\"><is><t>inline</t></is></c></row></sheetData></worksheet>",
        ),
    ]);
    assert_eq!(one("costs.xlsx", "application/octet-stream", &excel), "Q3 <draft>\nTravel\nHotel\n4815.16 inline");
    let slide = |t: &str| format!("<p:sld><a:p><a:r><a:t>{t}</a:t></a:r></a:p></p:sld>");
    let (first, second, tenth) = (slide("first"), slide("second"), slide("tenth"));
    let slides = zip(&[
        ("ppt/notesSlides/notesSlide1.xml", &slide("said aloud")),
        ("ppt/slides/slide10.xml", &tenth),
        ("ppt/slides/slide1.xml", &first),
        ("ppt/slides/slide2.xml", &second),
    ]);
    assert_eq!(one("deck.pptx", "application/octet-stream", &slides), "first\nsecond\ntenth\nsaid aloud");
}

#[test]
fn an_open_document_says_its_body() {
    let content = "<office:document-content><office:automatic-styles><style:x>style</style:x></office:automatic-styles><office:body><office:text>\
                   <text:tracked-changes><text:p>gone</text:p></text:tracked-changes><text:h>Plan</text:h><text:p>Paint<text:s/>the <text:span>hall</text:span></text:p>\
                   </office:text></office:body></office:document-content>";
    let odt = zip(&[("mimetype", "application/vnd.oasis.opendocument.text"), ("content.xml", content), ("META-INF/manifest.xml", "<manifest/>")]);
    assert_eq!(one("plan.odt", "application/vnd.oasis.opendocument.text", &odt), "Plan\nPaint the hall");
    let enciphered = zip(&[("content.xml", "\u{1}\u{7f}9<text:p>noise"), ("META-INF/manifest.xml", "<manifest/>")]);
    assert_eq!(one("plan.odt", "application/vnd.oasis.opendocument.text", &enciphered), "");
}

#[test]
fn plain_files_and_attached_messages_are_read() {
    assert_eq!(one("notes.txt", "text/plain", "Café\r\n\r\n  at nine".as_bytes()), "Café\nat nine");
    assert_eq!(one("old.csv", "application/octet-stream", b"caf\xe9;9"), "café;9");
    assert_eq!(one("u.txt", "application/octet-stream", b"\xff\xfeo\0k\0"), "ok");
    assert_eq!(one("page.html", "text/html", b"<p>Seen</p><script>unseen()</script><style>p{}</style>"), "Seen");
    assert_eq!(one("memo.rtf", "application/rtf", b"{\\rtf1\\ansi Dear \\b Ana\\b0\\par}"), "Dear Ana");
    assert_eq!(one("photo.png", "image/png", b"\x89PNG\r\n\x1a\n text"), "", "a picture says nothing");
    assert_eq!(one("tool.exe", "application/octet-stream", b"MZ words in a program"), "");
    let inner = message(&[("plan.pdf", "application/pdf", &pdf(&["ground floor"]))]);
    let got = read(&[("Minutes.eml", "message/rfc822", &inner)]);
    let said: Vec<(&str, &str)> = got.files.iter().map(|f| (f.name.as_str(), f.text.as_str())).collect();
    assert_eq!(said, [("Minutes.eml", "See attached."), ("Minutes.eml › plan.pdf", "ground floor")]);
}

/// What's enciphered gives nothing, with nothing said of it.
#[test]
fn a_protected_file_gives_nothing() {
    let mut locked = pdf(&["secret"]);
    let at = memchr::memmem::rfind(&locked, b"/Root").unwrap();
    locked.splice(at..at, *b"/Encrypt 9 0 R ");
    assert_eq!(one("a.pdf", "application/pdf", &locked), "");
    let mut hidden = pdf(&["secret"]);
    hidden.splice(at..at, *b"/#45ncrypt 9 0 R ");
    assert_eq!(one("a.pdf", "application/pdf", &hidden), "", "its name written another way");
    // Office's protected files are in another container.
    assert_eq!(one("a.docx", DOCX, b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1 EncryptedPackage"), "");
}

/// An enciphered or a signed message's own envelope isn't a file of it.
#[test]
fn an_enciphered_message_gives_nothing() {
    let sealed = b"MIME-Version: 1.0\r\nContent-Type: application/pkcs7-mime; smime-type=enveloped-data; name=\"smime.p7m\"\r\n\
                   Content-Disposition: attachment; filename=\"smime.p7m\"\r\n\r\n{\\rtf1 words}\r\n";
    assert_eq!(files_text(sealed, &mut || true).files, []);
}

/// A PDF of a few kilobytes whose page says it's gigabytes long: refused before hayro unpacks it,
/// however it's packed. (Without `open_pdf`, the test takes the memory it says.)
#[test]
fn a_pdf_that_unpacks_without_end_is_refused() {
    let zeros = deflated(&vec![b' '; 300 << 20]);
    let twice = deflated(&zeros);
    let hex: String = zeros.iter().map(|b| format!("{b:02x}")).collect();
    let began = Instant::now();
    for (what, filter, data) in [
        ("one packing", "/Filter /FlateDecode", &zeros),
        ("one in the other", "/Filter [/FlateDecode /FlateDecode]", &twice),
        ("written in letters", "/Filter [/ASCIIHexDecode /FlateDecode]", &hex.into_bytes()),
        ("named by reference", "/Filter 6 0 R", &b"text".to_vec()),
        ("one of several by reference", "/Filter [/FlateDecode 6 0 R]", &b"text".to_vec()),
        ("runs", "/Filter /RL", &b"\x81a".repeat(5 << 20)),
    ] {
        let mut on = || true;
        let mut out = Written::new(1000, &mut on);
        assert!(!pdf::text(&page_with(filter, data, &[]), &mut out), "{what}");
    }
    assert!(began.elapsed() < Duration::from_secs(20), "{:?}", began.elapsed());
}

/// A form drawn ten times by one drawn ten times, and so on: the reading stops when it's told to,
/// and the text of the file before stays.
#[test]
fn a_reading_that_never_ends_is_stopped() {
    let calls = "/X Do ".repeat(40);
    let form = |inner: usize| {
        stream(&format!("/Type /XObject /Subtype /Form /BBox [0 0 100 100] /Resources << /XObject << /X {inner} 0 R >> >>"), calls.as_bytes())
    };
    let deep: Vec<Vec<u8>> = (0..12).map(|i| form(7 + i)).chain([stream("/Type /XObject /Subtype /Form /BBox [0 0 9 9]", b"0 0 1 1 re f")]).collect();
    let bomb = page_with("", b"/X Do", &deep);
    let raw = message(&[("first.txt", "text/plain", b"kept"), ("bomb.pdf", "application/pdf", &bomb), ("last.txt", "text/plain", b"later")]);
    let began = Instant::now();
    let got = files_text(&raw, &mut || began.elapsed() < Duration::from_millis(300));
    assert!(got.stopped);
    assert_eq!(got.files, [FileText { name: "first.txt".into(), text: "kept".into() }]);
    assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
}

/// A zip whose parts unpack to gigabytes, whether each is within what one may be or not: what
/// comes after the cap isn't looked at.
#[test]
fn a_zip_that_unpacks_without_end_stops_at_the_cap() {
    for (megabytes, count) in [(20, 8), (70, 4)] {
        let big = format!("<w:p><w:t>{}</w:t></w:p>", " ".repeat(megabytes << 20));
        let names: Vec<String> = (0..count).map(|i| format!("word/part{i}.xml")).collect();
        let mut parts: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), big.as_str())).collect();
        parts.insert(0, ("word/document.xml", "<w:p><w:t>first words</w:t></w:p>"));
        parts.push(("word/part99.xml", "<w:p><w:t>last words</w:t></w:p>"));
        assert_eq!(one("a.docx", DOCX, &zip(&parts)), "first words", "{count} of {megabytes} MB");
    }
}

/// Entities that grow a thousandfold at each step are left as they're written.
#[test]
fn a_documents_own_entities_are_not_followed() {
    let xml =
        "<!DOCTYPE x [<!ENTITY a \"ha\"><!ENTITY b \"&a;&a;&a;&a;&a;&a;&a;&a;&a;&a;\">]><w:document><w:p><w:t>&b; there</w:t></w:p></w:document>";
    let got = one("a.docx", DOCX, &zip(&[("word/document.xml", xml)]));
    assert!(got.contains("there") && !got.contains("haha"), "{got}");
}

/// What one file and a whole message may give is bounded, and so is how many files are read.
#[test]
fn how_much_is_kept_is_bounded() {
    let long = "word ".repeat(200_000);
    let files: Vec<(String, &[u8])> = (0..80).map(|i| (format!("{i}.txt"), long.as_bytes())).collect();
    let files: Vec<(&str, &str, &[u8])> = files.iter().map(|(n, d)| (n.as_str(), "text/plain", *d)).collect();
    let got = read(&files);
    assert_eq!(got.files.len(), 3);
    assert!(got.files.iter().all(|f| f.text.chars().count() <= MAX_FILE_CHARS));
    assert!(got.files.iter().map(|f| f.text.chars().count()).sum::<usize>() <= MAX_CHARS);
    let small: Vec<(String, &[u8])> = (0..80).map(|i| (format!("{i}.txt"), &b"x"[..])).collect();
    let small: Vec<(&str, &str, &[u8])> = small.iter().map(|(n, d)| (n.as_str(), "text/plain", *d)).collect();
    assert_eq!(read(&small).files.len(), MAX_FILES);
}

/// Junk of every kind, cut anywhere: nothing breaks.
#[test]
fn damaged_files_break_nothing() {
    let whole = pdf(&["some words"]);
    let office = zip(&[("word/document.xml", "<w:p><w:t>some words</w:t></w:p>")]);
    for data in [&whole, &office] {
        for cut in (0..data.len()).step_by(7) {
            let mut on = || true;
            read(&[("a", "application/pdf", &data[..cut])]);
            let mut flipped = data.clone();
            flipped[cut] ^= 0x55;
            files_text(&message(&[("a.bin", "application/octet-stream", &flipped)]), &mut on);
        }
    }
}

/// A parser that breaks costs its file alone: what it had read stays, and the next is read.
#[test]
fn a_parser_that_breaks_costs_its_file_alone() {
    let mut on = || true;
    let mut r = Reading { files: Vec::new(), chars: 100, seen: 0, stopped: false, broken: 0, on: &mut on };
    r.keep("a.pdf", &mut |out| {
        out.push("before");
        panic!("a reader's own fault")
    });
    r.keep("b.pdf", &mut |out| {
        out.push("after");
        true
    });
    let texts: Vec<&str> = r.files.iter().map(|f| f.text.as_str()).collect();
    assert_eq!((texts, r.broken, r.stopped), (vec!["before", "after"], 1, false));
}

/// Beginnings of streams by the ten thousand and a single end far off: looking for each one's end
/// would go through the file as many times.
#[test]
fn streams_that_never_end_are_refused() {
    let mut data = b"%PDF-1.4\n".to_vec();
    (0..20_000).for_each(|i| data.extend(format!("{i} 0 obj << >> stream\nx\n").as_bytes()));
    data.extend(vec![b' '; 1 << 20]);
    data.extend(b"endstream");
    let began = Instant::now();
    let mut on = || true;
    assert!(!pdf::text(&data, &mut Written::new(1000, &mut on)));
    assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
}

/// Bombs hidden further than the beginning of what unpacks, or in how they say they're packed.
#[test]
fn a_hidden_bomb_is_refused() {
    let mut missed = Vec::new();
    for (what, data) in crate::pdf::tests::bombs(600) {
        let mut on = || true;
        let began = Instant::now();
        if pdf::text(&data, &mut Written::new(1000, &mut on)) {
            missed.push((what, data.len(), began.elapsed()));
        }
    }
    assert!(missed.is_empty(), "{missed:?}");
}
