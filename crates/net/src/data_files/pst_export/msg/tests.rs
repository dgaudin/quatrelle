// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Messages written as `.msg` files: what the file's own storages say (read here with nothing of
//! the reader's), and the message the reader makes of it again.

use std::io::{Cursor, Read};

use proptest::prelude::*;
use quatrelle_mime::smime::{self, Protection};

use super::*;

/// The storages of a `.msg`, read as they are.
struct Stored(cfb::CompoundFile<Cursor<Vec<u8>>>);

impl Stored {
    fn stream(&mut self, path: &str) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        self.0.open_stream(path).ok()?.read_to_end(&mut out).ok()?;
        Some(out)
    }

    /// The entry of the property `tag` of `dir`, whose header has `header` bytes.
    fn entry(&mut self, dir: &str, header: usize, tag: u32) -> Option<[u8; 8]> {
        let all = self.stream(&format!("{dir}/__properties_version1.0")).unwrap();
        assert_eq!((all.len() - header) % 16, 0);
        let e = all[header..].chunks(16).find(|e| e[..4] == tag.to_le_bytes())?;
        Some(e[8..].try_into().unwrap())
    }

    /// The text of the property `id` of `dir`, whose size says its end besides.
    fn text(&mut self, dir: &str, id: u16) -> Option<String> {
        let b = self.stream(&format!("{dir}/__substg1.0_{id:04X}001F"))?;
        let header = if dir.is_empty() { 32 } else { 8 };
        let e = self.entry(dir, header, u32::from(id) << 16 | 0x001F).unwrap();
        assert_eq!(e[..4], u32::try_from(b.len() + 2).unwrap().to_le_bytes());
        Some(String::from_utf16(&b.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()).unwrap())
    }

    fn bin(&mut self, dir: &str, id: u16) -> Option<Vec<u8>> {
        self.stream(&format!("{dir}/__substg1.0_{id:04X}0102"))
    }

    fn int(&mut self, dir: &str, id: u16) -> Option<i32> {
        let header = if dir.is_empty() { 32 } else { 8 };
        self.entry(dir, header, u32::from(id) << 16 | 3).map(|e| i32::from_le_bytes(e[..4].try_into().unwrap()))
    }

    fn storages(&self, of: &str) -> usize {
        self.0.read_storage("/").unwrap().filter(|e| e.name().starts_with(of)).count()
    }
}

fn attachment(i: usize) -> String {
    format!("/__attach_version1.0_#{i:08X}")
}

fn write_as(raw: &[u8], s: &Summary, marks: &ExportMarks) -> Result<Vec<u8>, String> {
    message_file(&Store::memory(), s, FolderRole::Inbox, marks, raw)
}

/// `raw` as a `.msg`, its storages, and the message the reader makes of it.
fn written(raw: &[u8]) -> (Stored, Vec<u8>) {
    let file = write_as(raw, &Summary::default(), &ExportMarks::default()).unwrap();
    let back = crate::msg::to_mime(&file).unwrap();
    (Stored(cfb::CompoundFile::open(Cursor::new(file)).unwrap()), back)
}

fn file(name: &str, mime: &str, data: &[u8]) -> mime::OutAttachment {
    mime::OutAttachment { name: name.into(), mime: mime.into(), data: data.to_vec(), ..Default::default() }
}

fn draft(subject: &str, body: &str, attachments: Vec<mime::OutAttachment>) -> mime::Draft {
    mime::Draft {
        to: vec![EmailAddress::new("Ana", "ana@studio.example")],
        subject: subject.into(),
        body: body.into(),
        attachments,
        ..Default::default()
    }
}

fn build(d: &mime::Draft) -> Vec<u8> {
    mime::build(d, &EmailAddress::new("Riley", "riley@studio.example"), 1_790_000_000, "m1@studio.example").unwrap()
}

/// The names and bytes of a message's files.
fn files(raw: &[u8]) -> Vec<(String, Vec<u8>)> {
    let p = mime::parse(raw).unwrap();
    p.attachments.iter().map(|a| (a.name.clone(), mime::attachment_data(raw, a.index).unwrap())).collect()
}

/// An ordinary message: what Outlook reads in its storages, and the same message read back.
#[test]
fn an_ordinary_message_is_written_and_read_back() {
    let mut d = draft("Re: Räder — 予定", "Hello Ana,\nthe figures.\n", vec![file("Zahlen für Q3.csv", "text/csv", b"Q3,42\n")]);
    d.html = Some("<p>Hello <b>Ana</b>, é</p><img src=\"cid:logo@studio.example\">".into());
    d.inline = vec![mime::InlinePicture {
        cid: "logo@studio.example".into(),
        name: "logo.png".into(),
        mime: "image/png".into(),
        data: crate::msg::tests::PNG_1PX.to_vec(),
    }];
    d.cc = vec![EmailAddress::new("Ben", "ben@studio.example"), EmailAddress::new("", "carol@studio.example")];
    let raw = build(&d);
    let (mut m, back) = written(&raw);
    assert_eq!(m.text("", 0x001A).as_deref(), Some("IPM.Note"));
    assert_eq!(m.text("", 0x0037).as_deref(), Some("Re: Räder — 予定"));
    assert_eq!((m.text("", 0x003D).as_deref(), m.text("", 0x0E1D).as_deref()), (Some("Re: "), Some("Räder — 予定")));
    assert_eq!(m.text("", 0x1000).as_deref(), Some("Hello Ana,\r\nthe figures."));
    assert!(String::from_utf8(m.bin("", 0x1013).unwrap()).unwrap().contains("<b>Ana</b>, é"));
    assert_eq!((m.text("", 0x0C1A).as_deref(), m.text("", 0x5D02).as_deref()), (Some("Riley"), Some("riley@studio.example")));
    // Names alone, as Outlook shows them; no Bcc: no empty text, which the format has no place for.
    assert_eq!((m.text("", 0x0E04).as_deref(), m.text("", 0x0E03).as_deref()), (Some("Ana"), Some("Ben; carol@studio.example")));
    assert_eq!(m.text("", 0x0E02), None);
    // The counts of its header: three recipients, two attachments.
    let head = m.stream("/__properties_version1.0").unwrap();
    assert_eq!(head[8..32], [3, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!((m.storages("__recip"), m.storages("__attach")), (3, 2));
    // The picture is in the text; the file is beside it.
    let of = |m: &mut Stored, name: &str| (0..2).map(attachment).find(|a| m.text(a, 0x3707).as_deref() == Some(name)).unwrap();
    let (picture, csv) = (of(&mut m, "logo.png"), of(&mut m, "Zahlen für Q3.csv"));
    assert_eq!((m.int(&picture, 0x3714), m.int(&csv, 0x3714)), (Some(4), None));
    assert_eq!((m.entry(&picture, 8, 0x7FFE_000B), m.entry(&csv, 8, 0x7FFE_000B)), (Some([1, 0, 0, 0, 0, 0, 0, 0]), None));
    assert_eq!((m.text(&csv, 0x3703).as_deref(), m.bin(&csv, 0x3701).as_deref()), (Some(".csv"), Some(&b"Q3,42\n"[..])));

    let (was, is) = (mime::parse(&raw).unwrap(), mime::parse(&back).unwrap());
    assert_eq!((is.subject, is.from, is.to, is.cc, is.date, is.message_id), (was.subject, was.from, was.to, was.cc, was.date, was.message_id));
    assert_eq!(is.text, was.text);
    assert_eq!(mime::html_body(&back), mime::html_body(&raw));
    let sorted = |mut f: Vec<(String, Vec<u8>)>| {
        f.sort();
        f
    };
    assert_eq!(sorted(files(&back)), sorted(files(&raw)));
}

/// A file the HTML only links to stays in sight, with its own bytes; what only says it is a
/// message is a file with its own bytes too.
#[test]
fn a_file_stays_a_file() {
    let mut d = draft("Linked", "See Q3.", vec![file("q3.csv", "text/csv", b"Q3,42\n")]);
    d.attachments[0].content_id = "figures@studio.example".into();
    d.html = Some("<p>See <a href=\"cid:figures@studio.example\">Q3</a>.</p>".into());
    let (mut m, _) = written(&build(&d));
    let csv = attachment(0);
    assert_eq!((m.text(&csv, 0x3712).as_deref(), m.bin(&csv, 0x3701).as_deref()), (Some("figures@studio.example"), Some(&b"Q3,42\n"[..])));
    assert_eq!((m.int(&csv, 0x3714), m.entry(&csv, 8, 0x7FFE_000B)), (None, None));

    let odd = build(&draft("Odd", "x", vec![file("odd.eml", "message/rfc822", b"\xFF\xFE no header here")]));
    let (mut m, back_odd) = written(&odd);
    assert_eq!((m.int(&attachment(0), 0x3705), m.bin(&attachment(0), 0x3701)), (Some(1), files(&odd).pop().map(|f| f.1)));
    assert_eq!(files(&back_odd), files(&odd));
}

/// An invitation is a request with its meeting (when, where, which), and its calendar's file.
#[test]
fn an_invitation_carries_its_meeting() {
    let ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:review@studio.example\r\nDTSTAMP:20261101T100000Z\r\n\
               DTSTART:20261110T100000Z\r\nDTEND:20261110T110000Z\r\nSUMMARY:Review\r\nLOCATION:Suite B\r\nORGANIZER:mailto:riley@studio.example\r\n\
               ATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:ana@studio.example\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let raw = build(&draft("Review", "Join us.", vec![file("invite.ics", "text/calendar; method=REQUEST", ics.as_bytes())]));
    let (mut m, back) = written(&raw);
    assert_eq!(m.text("", 0x001A).as_deref(), Some("IPM.Schedule.Meeting.Request"));
    // The named ones, by the names' own streams: PSETID_Appointment's 0x820D (start), 0x8208 (place).
    let names = m.stream("/__nameid_version1.0/__substg1.0_00030102").unwrap();
    let id = |lid: u32| 0x8000 + u16::from_le_bytes(names.chunks(8).find(|e| e[..4] == lid.to_le_bytes()).unwrap()[6..].try_into().unwrap());
    let start = m.entry("", 32, u32::from(id(0x820D)) << 16 | 0x0040).unwrap();
    assert_eq!(i64::from_le_bytes(start), item::filetime(1_794_304_800));
    assert_eq!(m.text("", id(0x8208)).as_deref(), Some("Suite B"));
    assert_eq!(m.text(&attachment(0), 0x3707).as_deref(), Some("invite.ics"));
    let p = mime::parse(&back).unwrap();
    let cal = p.attachments.iter().find(|a| a.mime.starts_with("text/calendar")).unwrap();
    assert_eq!(mime::attachment_text(&back, cal.index).as_deref(), Some(ics));
}

/// The texts after the body's (a list's footer, Apple Mail's text after a picture), every To
/// field, who sent it for whom, and where answers go: all in the file.
#[test]
fn what_the_reading_pane_leaves_out_is_kept() {
    let raw = "From: Ana <ana@studio.example>\r\nSender: Desk <desk@studio.example>\r\nReply-To: Teams <team@studio.example>, x@studio.example\r\n\
        To: Ben <ben@studio.example>\r\nTo: Carol <carol@studio.example>\r\nBcc: The room\r\nSubject: Plans\r\nDate: Mon, 2 Nov 2026 10:00:00 +0000\r\n\
        MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nFirst\r\n\
        --b\r\nContent-Type: image/png; name=a.png\r\nContent-Transfer-Encoding: base64\r\n\r\niVBORw0K\r\n\
        --b\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nDeuxième\r\n--b\r\nContent-Type: text/html\r\n\r\n<p>Third</p>\r\n--b--\r\n";
    let (mut m, back) = written(raw.as_bytes());
    assert_eq!(m.storages("__attach"), 3);
    assert_eq!(m.text(&attachment(1), 0x3707).as_deref(), Some("ATT00001.txt"));
    assert_eq!(String::from_utf8(m.bin(&attachment(1), 0x3701).unwrap()).unwrap().trim(), "\u{feff}Deuxième");
    assert!(files(&back).iter().any(|(n, d)| n == "ATT00002.htm" && d.starts_with(b"<p>Third</p>")), "{:?}", files(&back));
    // Two fields, and a name without an address.
    assert_eq!((m.text("", 0x0E04).as_deref(), m.text("", 0x0E02).as_deref()), (Some("Ben; Carol"), Some("The room")));
    let recipient = |n: usize| format!("/__recip_version1.0_#{n:08X}");
    assert_eq!((m.storages("__recip"), m.text(&recipient(1), 0x39FE).as_deref()), (3, Some("carol@studio.example")));
    assert_eq!((m.text(&recipient(2), 0x3001).as_deref(), m.text(&recipient(2), 0x3002)), (Some("The room"), None));
    // The sender and who it is from, as entry ids too: what Outlook's Reply goes by.
    let who = |b: &[u8]| crate::pst::one_off_address(b).unwrap();
    assert_eq!(who(&m.bin("", 0x0C19).unwrap()), ("Desk".to_string(), "desk@studio.example".to_string()));
    assert_eq!(who(&m.bin("", 0x0041).unwrap()), ("Ana".to_string(), "ana@studio.example".to_string()));
    // Two people to answer, each on four bytes (the first one's end isn't).
    assert_eq!(m.text("", 0x0050).as_deref(), Some("Teams; x@studio.example"));
    let list = m.bin("", 0x004F).unwrap();
    let word = |at: usize| u32::from_le_bytes(list[at..at + 4].try_into().unwrap()) as usize;
    assert_eq!((word(0), word(4)), (2, list.len() - 8));
    let first = word(8);
    assert_eq!(who(&list[12..12 + first]).1, "team@studio.example");
    assert_eq!(first % 4, 2);
    let second = (12 + first).next_multiple_of(4);
    assert_eq!((who(&list[second + 4..]).1.as_str(), second + 4 + word(second)), ("x@studio.example", list.len()));
}

/// Signed and encrypted mail keeps the bytes its signature is over and what is sealed, and no
/// copy of the message beside what Outlook shows.
#[test]
fn signed_mail_keeps_its_signed_bytes() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../smime/testdata/riley-aes.p12");
    let id = quatrelle_smime::read_p12(&std::fs::read(path).unwrap(), "secret").unwrap();
    let mut sign =
        |entity: &[u8]| quatrelle_smime::sign(entity, &id, 1_792_900_000, &mut rand_core::UnwrapErr(getrandom::SysRng)).map_err(|e| format!("{e:?}"));
    let plain = build(&draft("Signed", "Approved.", vec![file("terms.txt", "text/plain", b"the terms")]));
    let signed = smime::protect(&plain, Some(&mut sign), None, false, false, "=_sig").unwrap();
    let (mut m, back) = written(&signed);
    assert_eq!(m.text("", 0x001A).as_deref(), Some("IPM.Note.SMIME.MultipartSigned"));
    assert_eq!((m.storages("__attach"), m.bin(&attachment(0), 0x3701)), (1, Some(smime::entity_of(&signed).1)));
    let Protection::Signed { content, signature } = smime::protection(&back) else { panic!("not signed any more") };
    assert!(quatrelle_smime::verify(&signature, Some(&content)).is_ok());

    let pgp = b"From: Ana <ana@studio.example>\r\nTo: ben@studio.example\r\nSubject: PGP\r\nMIME-Version: 1.0\r\n\
        Content-Type: multipart/signed; micalg=pgp-sha256;\r\n protocol=\"application/pgp-signature\"; boundary=s\r\n\r\n\
        --s\r\nContent-Type: text/plain\r\n\r\nApproved. \r\n--s\r\nContent-Type: application/pgp-signature; name=signature.asc\r\n\r\n\
        -----BEGIN PGP SIGNATURE-----\r\n\r\nAAAA\r\n-----END PGP SIGNATURE-----\r\n--s--\r\n";
    let (mut m, _) = written(pgp);
    assert_eq!(m.text("", 0x001A).as_deref(), Some("IPM.Note.SMIME.MultipartSigned"));
    assert_eq!(m.text("", 0x1000).as_deref().map(str::trim), Some("Approved."));
    assert_eq!((m.storages("__attach"), m.bin(&attachment(0), 0x3701)), (1, Some(smime::entity_of(pgp).1)));

    // Encrypted with OpenPGP: its two parts, as they came.
    let sealed = b"From: Ana <ana@studio.example>\r\nTo: ben@studio.example\r\nSubject: Sealed\r\nMIME-Version: 1.0\r\n\
        Content-Type: multipart/encrypted; protocol=\"application/pgp-encrypted\"; boundary=e\r\n\r\n\
        --e\r\nContent-Type: application/pgp-encrypted\r\n\r\nVersion: 1\r\n--e\r\nContent-Type: application/octet-stream; name=encrypted.asc\r\n\r\n\
        -----BEGIN PGP MESSAGE-----\r\n\r\nAAAA\r\n-----END PGP MESSAGE-----\r\n--e--\r\n";
    let (m, back) = written(sealed);
    assert_eq!(m.storages("__attach"), 2);
    assert!(files(&back).iter().any(|(n, d)| n == "encrypted.asc" && d.starts_with(b"-----BEGIN PGP MESSAGE-----")), "{:?}", files(&back));
}

/// Attached messages are messages in the file, each with its own file, as deep as the reader
/// goes; below, the email itself, whole.
#[test]
fn attached_messages_are_messages_down_to_what_is_read() {
    let mut raw = build(&draft("Level 3", "The bottom.", vec![file("deep.txt", "text/plain", b"found it")]));
    for level in ["Level 2", "Level 1", "Top"] {
        raw = build(&draft(level, "See attached.", vec![file("inner.eml", "message/rfc822", &raw)]));
    }
    let (mut m, mut back) = written(&raw);
    let first = attachment(0);
    assert_eq!((m.int(&first, 0x3705), m.text(&first, 0x3001).as_deref()), (Some(5), Some("Level 1")));
    assert_eq!(m.entry(&first, 8, 0x3701_000D), Some([0xFF, 0xFF, 0xFF, 0xFF, 1, 0, 0, 0]));
    // (An attached message's own header has 24 bytes.)
    let inner = format!("{first}/__substg1.0_3701000D");
    assert!(m.entry(&inner, 24, 0x0037_001F).is_some());
    let third = format!("{inner}{first}/__substg1.0_3701000D{first}");
    assert_eq!((m.int(&third, 0x3705), m.text(&third, 0x370E).as_deref()), (Some(1), Some("message/rfc822")));
    for level in ["Level 1", "Level 2", "Level 3"] {
        back = files(&back).pop().unwrap().1;
        assert_eq!(mime::parse(&back).unwrap().subject, level);
    }
    assert_eq!(files(&back), [("deep.txt".to_string(), b"found it".to_vec())]);
}

/// What a stranger writes doesn't stop the save: line breaks and tabs in names, a name too long
/// for a file, a header block a data file has no room for, 40 messages attached, 3,000 people.
#[test]
fn odd_mail_is_cleaned_not_refused() {
    let long = "名".repeat(300);
    let head = format!(
        "From: =?utf-8?Q?A=0Ana?= <ana@studio.example>\r\nTo: ben@studio.example\r\nSubject: =?utf-8?Q?Facture=0Anovembre=07?=\r\nX-Long: {}\r\n",
        "a ".repeat(150_000)
    );
    let raw = format!(
        "{head}MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nHi\0\r\n\
         --b\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename*=utf-8''{}.pdf\r\n\r\n%PDF\r\n--b--\r\n",
        long.bytes().map(|b| format!("%{b:02X}")).collect::<String>()
    );
    let (mut m, _) = written(raw.as_bytes());
    assert_eq!((m.text("", 0x0037).as_deref(), m.text("", 0x0C1A).as_deref()), (Some("Facture novembre "), Some("A na")));
    let name = m.text(&attachment(0), 0x3707).unwrap();
    assert!(name.ends_with("名.pdf") && name.chars().count() <= 255, "{name}");
    assert_eq!(m.text("", 0x007D).unwrap().len(), head.len() + "MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=b\r\n".len());

    let inner = build(&draft("Inner", "x", Vec::new()));
    let mut d = draft("Many", "x", (0..40).map(|i| file(&format!("{i}.eml"), "message/rfc822", &inner)).collect());
    d.to = (0..3_000).map(|i| EmailAddress::new("", format!("p{i}@studio.example"))).collect();
    let (mut m, back) = written(&build(&d));
    let p = mime::parse(&back).unwrap();
    assert_eq!((p.to.len(), p.attachments.len()), (3_000, 40));
    // The people a file holds, and the names of all.
    assert_eq!((m.storages("__recip"), m.text("", 0x0E04).unwrap().split("; ").count()), (MAX_PARTS, 3_000));
}

/// What can't go in whole is refused, and says what to do instead; so is what isn't a message.
#[test]
fn too_much_is_refused_never_cut() {
    let d = draft("Many", "x", (0..=MAX_PARTS).map(|i| file(&format!("{i}.txt"), "text/plain", b"x")).collect());
    let made = |raw: &[u8]| write_as(raw, &Summary::default(), &ExportMarks::default());
    assert_eq!(made(&build(&d)), Err(TOO_MUCH.into()));
    assert_eq!(made(&vec![b'x'; MAX_SOURCE + 1]), Err(TOO_MUCH.into()));
    assert_eq!(made(b""), Err(NOT_MADE.into()));
}

/// What the folder's list keeps of it goes in, and its category under the name it was given.
#[test]
fn flags_and_categories_go_in() {
    let mut s = Summary { received: 1_790_000_500, message_id: "m1@studio.example".into(), ..Default::default() };
    (s.flags.seen, s.flags.flagged, s.flags.keywords) = (true, true, vec!["$label4".into()]);
    let marks = ExportMarks {
        due: [("m1@studio.example".to_string(), 20_800)].into(),
        categories: quatrelle_model::organize::default_categories(),
        ..Default::default()
    };
    let bytes = write_as(&build(&draft("Plans", "x", Vec::new())), &s, &marks).unwrap();
    let mut m = Stored(cfb::CompoundFile::open(Cursor::new(bytes)).unwrap());
    assert_eq!((m.int("", 0x0E07), m.int("", 0x1090)), (Some(1), Some(2)));
    assert_eq!(i64::from_le_bytes(m.entry("", 32, 0x0E06_0040).unwrap()), item::filetime(1_790_000_500));
    let texts = m.stream("/__nameid_version1.0/__substg1.0_00040102").unwrap();
    let keywords: Vec<u8> = [vec![16, 0, 0, 0], "Keywords".encode_utf16().flat_map(u16::to_le_bytes).collect()].concat();
    let at = texts.windows(keywords.len()).position(|w| w == keywords).unwrap();
    let names = m.stream("/__nameid_version1.0/__substg1.0_00030102").unwrap();
    // PS_PUBLIC_STRINGS (2), named by a text.
    let e = names.chunks(8).find(|e| e[..4] == u32::try_from(at).unwrap().to_le_bytes() && e[4..6] == [5, 0]).unwrap();
    let id = 0x8000 + u16::from_le_bytes([e[6], e[7]]);
    let value = m.stream(&format!("/__substg1.0_{id:04X}101F-00000000")).unwrap();
    assert_eq!(value, "To do\0".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>());
}

#[test]
fn html_says_the_charset_it_goes_in() {
    let latin = "<html><head><META http-equiv=Content-Type content=\"text/html; charset=ISO-8859-1\"></head><body>é charset=x</body></html>";
    assert_eq!(in_utf8(latin), latin.replace("ISO-8859-1", "utf-8"));
    assert_eq!(in_utf8("<head><meta charset='windows-1252'></head>é"), "<head><meta charset='utf-8'></head>é");
    for as_it_is in ["<p>é</p>", "<p>charset=latin1</p>", "<meta charset="] {
        assert_eq!(in_utf8(as_it_is), as_it_is);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Any subject, text, names and file come back as they went.
    #[test]
    fn any_message_comes_back(
        subject in "[A-Za-zÀ-ÿΑ-ω0-9 :,.!?'-]{1,60}",
        body in "[A-Za-zÀ-ÿ0-9 ,.\n-]{0,300}",
        name in "[A-Za-zÀ-ÿ ]{0,20}",
        data in proptest::collection::vec(any::<u8>(), 1..6_000),
    ) {
        let mut d = draft(subject.trim(), &body, vec![file("data.bin", "application/octet-stream", &data)]);
        d.cc = vec![EmailAddress::new(name.trim(), "zoe@studio.example")];
        let raw = build(&d);
        let (_, back) = written(&raw);
        let (was, is) = (mime::parse(&raw).unwrap(), mime::parse(&back).unwrap());
        prop_assert_eq!((is.subject, is.cc, is.text.trim_end()), (was.subject, was.cc, was.text.trim_end()));
        prop_assert_eq!(files(&back), files(&raw));
    }
}
