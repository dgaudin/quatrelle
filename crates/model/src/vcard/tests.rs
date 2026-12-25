// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! vCard: reading and writing cards back.

use super::reading::MAX_INPUT;
use super::written::quoted_printable;
use super::*;

mod contacts_csv;
mod details;
mod one_at_a_time;
mod round_trip;

#[test]
fn a_card_keeps_the_photo_and_outlooks_fields() {
    // vCard 3 as Exchange and Outlook write it: a picture in base64, and their X- fields.
    let text = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:zoe\r\nFN:Zoe Park\r\nN:Park;Zoe;;;\r\n\
ORG:Studio Lantern;Story\r\nTITLE:Director\r\nROLE:Storyteller\r\nX-OFFICE:Room 4\r\n\
X-MANAGER:Riley Kim\r\nX-ASSISTANT:Sam Lee\r\nX-SPOUSE:Ann Park\r\nURL:https://zoe.example\r\n\
IMPP:xmpp:zoe@chat.example\r\nNICKNAME:Z\r\nANNIVERSARY:2018-06-02\r\n\
PHOTO;ENCODING=b;TYPE=JPEG:aGVsbG8=\r\nEND:VCARD\r\n";
    let c = &parse(text)[0];
    assert_eq!(c.org, "Studio Lantern");
    assert_eq!(c.department, "Story");
    assert_eq!(c.profession, "Storyteller");
    assert_eq!((c.office.as_str(), c.manager.as_str(), c.assistant.as_str()), ("Room 4", "Riley Kim", "Sam Lee"));
    assert_eq!(c.spouse, "Ann Park");
    assert_eq!(c.web_pages, [Typed { value: "https://zoe.example".into(), kind: String::new() }]);
    assert_eq!(c.ims, [Typed { value: "zoe@chat.example".into(), kind: String::new() }], "the xmpp: prefix is dropped");
    assert_eq!(c.nickname, "Z");
    assert_eq!(c.anniversary, "2018-06-02");
    let photo = c.photo.as_ref().unwrap();
    assert_eq!(photo.media, "image/jpeg");
    assert_eq!(photo.bytes(1024).unwrap(), b"hello");
    // Written back as vCard 4 and read again: nothing lost.
    let back = parse(&write(c))[0].clone();
    assert_eq!(&back, c);
    // vCard 4's data URI, and a picture over the cap (read without it).
    let v4 = parse("BEGIN:VCARD\nVERSION:4.0\nFN:A\nPHOTO:data:image/png;base64,aGVsbG8=\nEND:VCARD\n")[0].clone();
    assert_eq!(v4.photo.as_ref().unwrap().media, "image/png");
    assert_eq!(v4.photo.as_ref().unwrap().bytes(1024).unwrap(), b"hello");
    // A 4.0 value's escapes, as RFC 6350's erratum 3845 writes them and Radicale writes them
    // back: the comma and the semicolon escaped.
    let escaped = parse("BEGIN:VCARD\nVERSION:4.0\nFN:E\nPHOTO:data:image/png\\;base64\\,aGVsbG8=\nEND:VCARD\n")[0].clone();
    assert_eq!(escaped.photo.as_ref().unwrap().media, "image/png");
    assert_eq!(escaped.photo.as_ref().unwrap().bytes(1024).unwrap(), b"hello");
    // Set by a command: written as a 4.0 value (the comma escaped), and read back the same.
    let mut set = Card { name: "F".into(), ..Default::default() };
    set.set_photo(Some(("png", b"hello")));
    let w = write(&set);
    assert!(w.contains("PHOTO:data:image/png;base64\\,aGVsbG8="), "{w}");
    assert_eq!(parse(&w)[0].photo, set.photo);
    set.set_photo(None);
    assert!(set.photo.is_none() && !write(&set).contains("PHOTO"));
    let big = format!("BEGIN:VCARD\nVERSION:4.0\nFN:B\nPHOTO:data:image/jpeg;base64,{}\nEND:VCARD\n", base64_encode(&vec![0u8; MAX_PHOTO + 1]));
    assert!(parse(&big)[0].photo.is_none(), "too big: read without its picture");
    // A link to a picture isn't fetched (no remote content without asking).
    let link = parse("BEGIN:VCARD\nVERSION:4.0\nFN:C\nPHOTO;VALUE=uri:https://x.example/p.jpg\nEND:VCARD\n")[0].clone();
    assert!(link.photo.is_none());
    // Hostile base64.
    assert_eq!(base64_decode("%%%"), None);
    assert_eq!(base64_decode("aGVsbG8"), Some(b"hello".to_vec()));
    assert_eq!(base64_encode(b"hello"), "aGVsbG8=");
}

#[test]
fn reads_both_versions_and_writes_back() {
    let v3 = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:zoe-1\r\nFN:Zoe Park\r\nN:Park;Zoe;;;\r\n\
item1.EMAIL;TYPE=INTERNET,WORK:zoe@studio.example\r\nEMAIL;HOME:zoe@home.example\r\n\
TEL;TYPE=CELL,VOICE:+49 151 234\r\nORG:Studio Lantern;Story\r\nTITLE:Director\r\n\
NOTE:Prefers mornings\\, not Mondays.\\nCall first.\r\nBDAY:1990-04-01\r\n\
PHOTO;ENCODING=b;TYPE=JPEG:AAAA\r\n BBBB\r\nEND:VCARD\r\n\
BEGIN:VCARD\r\nVERSION:4.0\r\nUID:urn:uuid:ann\r\nEMAIL:ann@x.example\r\nEND:VCARD\r\n";
    let cards = parse(v3);
    assert_eq!(cards.len(), 2);
    let z = &cards[0];
    assert_eq!((z.name.as_str(), z.given.as_str(), z.family.as_str()), ("Zoe Park", "Zoe", "Park"));
    assert_eq!(
        z.emails,
        vec![Typed { value: "zoe@studio.example".into(), kind: "work".into() }, Typed { value: "zoe@home.example".into(), kind: "home".into() }]
    );
    assert_eq!(z.phones[0], Typed { value: "+49 151 234".into(), kind: "cell".into() });
    assert_eq!((z.org.as_str(), z.department.as_str(), z.title.as_str()), ("Studio Lantern", "Story", "Director"));
    assert_eq!(z.note, "Prefers mornings, not Mondays.\nCall first.");
    assert_eq!(z.birthday, "1990-04-01");
    // Exchange's placeholder year in, `--MM-DD` out, and back again.
    assert_eq!(birthday_of("1604-02-20T00:00:00Z").as_deref(), Some("--02-20"));
    assert_eq!(birthday_for_exchange("--02-20").as_deref(), Some("1604-02-20"));
    assert_eq!(birthday_for_exchange("1990-04-01").as_deref(), Some("1990-04-01"));
    assert_eq!(birthday_for_exchange("soon"), None);
    assert!(z.photo.is_some(), "the picture is read, not left as a raw line");
    assert_eq!(cards[1].display(), "ann@x.example");
    let back = parse(&write(z));
    assert_eq!(back.len(), 1);
    let unkept = |c: &Card| Card { as_written: BTreeMap::new(), ..c.clone() };
    assert_eq!(unkept(&back[0]), unkept(z));
    assert!(z.as_written.iter().all(|(k, v)| back[0].as_written.get(k) == Some(v)), "lines kept as they were read: {:?}", back[0].as_written);
    assert!(z.matches("lantern") && z.matches("ZOE@home") && z.matches("+49151") && !z.matches("ann"));
}

/// A card's uid or name with a control character was written raw (RFC 6350 allows none but
/// HTAB); it's left out of what's written and of a uid read, so the uid kept is the one
/// written.
#[test]
fn a_control_character_is_neither_written_nor_kept_in_a_uid() {
    let c = Card { uid: "zoe\u{1}-1".into(), name: "Zoe\u{1b} Park".into(), ..Default::default() };
    let text = write(&c);
    assert!(!text.contains(|c: char| c.is_ascii_control() && !matches!(c, '\t' | '\r' | '\n')), "{text:?}");
    let back = parse(&text).remove(0);
    assert_eq!((back.uid.as_str(), back.name.as_str()), ("zoe-1", "Zoe Park"));
    let kept = parse(&text.replace("UID:zoe-1", "UID:zoe\u{1}-1")).remove(0);
    assert_eq!(kept.uid, "zoe-1");
    // A line kept as written that would end the card once its control is left out.
    let odd = "BEGIN:VCARD\r\nVERSION:4.0\r\nUID:z\r\nFN:Zoe\r\nEND:VCARD\u{1}\r\nX-AFTER:kept\r\nEND:VCARD\r\n";
    let z = parse(odd).remove(0);
    let back = parse(&write(&z));
    assert_eq!(back.len(), 1);
    assert_eq!(back[0].extra, ["X-AFTER:kept"]);
    // The same with a colon inside quotes in the head: read as a line whose value is
    // `VCARD\u{1}`, so kept; written, it must not become an end.
    let quoted = "BEGIN:VCARD\r\nVERSION:4.0\r\nUID:z\r\nFN:Zoe\r\nEND;X=\"a:b\":VCARD\u{1}\r\nX-AFTER:kept\r\nEND:VCARD\r\n";
    let z = parse(quoted).remove(0);
    let back = parse(&write(&z));
    assert_eq!(back.len(), 1);
    assert_eq!(back[0].extra, ["X-AFTER:kept"]);
}

/// Issue #1: addresses and birthdays are fields of their own (Outlook's Business, Home and
/// Other addresses, and Birthday).
#[test]
fn addresses_and_birthdays() {
    let text = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Jos\r\nADR;TYPE=WORK:;;An street 1;Brussel;;1000;Belgium\r\n\
ADR;TYPE=home:;Flat 2;Rue Haute 9;Gent;Oost-Vlaanderen;9000;Belgium\r\nBDAY:--0712\r\nTEL;TYPE=WORK:+32 2 123\r\n\
TEL;TYPE=HOME:+32 9 456\r\nTEL;TYPE=CELL:+32 490\r\nEND:VCARD\r\n";
    let c = parse(text).remove(0);
    assert_eq!(c.addresses.len(), 2);
    assert_eq!((c.addresses[0].kind.as_str(), c.addresses[0].street.as_str(), c.addresses[0].postcode.as_str()), ("work", "An street 1", "1000"));
    assert_eq!(c.addresses[1].street, "Flat 2\nRue Haute 9");
    assert_eq!(c.addresses[0].one_line(), "An street 1, 1000 Brussel, Belgium");
    assert_eq!(c.birthday, "--07-12");
    let kinds: Vec<&str> = c.phones.iter().map(|p| p.kind.as_str()).collect();
    assert_eq!(kinds, ["work", "home", "cell"]);
    let back = parse(&write(&c)).remove(0);
    assert_eq!((back.addresses.clone(), back.birthday.clone(), back.phones.clone()), (c.addresses.clone(), c.birthday.clone(), c.phones.clone()));
    assert!(write(&Card { birthday: "1990-04-01".into(), ..Default::default() }).contains("BDAY:19900401"));
    for (v, want) in [
        ("19900401", Some("1990-04-01")),
        ("1990-04-01T00:00:00Z", Some("1990-04-01")),
        ("--0401", Some("--04-01")),
        ("1990-13-01", None),
        ("x", None),
        ("", None),
    ] {
        assert_eq!(birthday_of(v).as_deref(), want, "{v}");
    }
}

/// Version 2.1 cards (older phones, exported address books) write accented text as
/// quoted-printable, with soft line breaks and a character set.
#[test]
fn quoted_printable_values() {
    let v = "BEGIN:VCARD\r\nVERSION:2.1\r\n\
N;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:M=C3=BCller;J=C3=BCrgen\r\n\
FN;CHARSET=ISO-8859-1;QUOTED-PRINTABLE:J=FCrgen M=FCller\r\n\
NOTE;ENCODING=QUOTED-PRINTABLE:Caf=C3=A9 au lait,=0D=0Athen a very long line that has been bro=\r\n\
ken in two\r\n\
ORG;CHARSET=WINDOWS-1252;ENCODING=QUOTED-PRINTABLE:=93Studio=94 =3D 50=80\r\n\
TITLE:Price=5 not encoded\r\nEND:VCARD\r\n";
    let c = parse(v).remove(0);
    assert_eq!((c.family.as_str(), c.given.as_str()), ("Müller", "Jürgen"));
    assert_eq!(c.name, "Jürgen Müller");
    assert_eq!(c.note, "Café au lait,\r\nthen a very long line that has been broken in two");
    assert_eq!(c.org, "“Studio” = 50€");
    assert_eq!(c.title, "Price=5 not encoded");
    // Broken escapes stay as written.
    assert_eq!(quoted_printable("a=Zb=4", String::new()), "a=Zb=4");
    assert_eq!(quoted_printable("=FF=FE", String::new()), "ÿþ");
}

/// A quoted-printable line with no colon that goes on for the whole 16 MiB of `=` breaks is
/// read in one pass (its head was read again at each break: seconds for 1 MiB already), and a
/// head folded before its encoding still reads.
#[test]
fn endless_quoted_printable_breaks_read_quickly() {
    let mut text = "BEGIN:VCARD\nX;ENCODING=QUOTED-PRINTABLE;Y=".to_string();
    text.push_str(&"\nz=".repeat((MAX_INPUT - text.len()) / 3));
    let started = std::time::Instant::now();
    assert!(parse(&text).is_empty());
    assert!(started.elapsed() < std::time::Duration::from_secs(16), "took {:?}", started.elapsed());
    let folded = parse("BEGIN:VCARD\nNOTE;ENCODING=QUOTED-\n PRINTABLE:caf=\n=C3=A9\nEND:VCARD");
    assert_eq!(folded[0].note, "café");
}

/// A text cut by the size cap inside a character is still cut (it was read whole).
#[test]
fn the_size_cap_holds_inside_a_character() {
    let mut text = "x".repeat(MAX_INPUT - 1);
    text.push('é');
    text.push_str("\nBEGIN:VCARD\nFN:Late\nEND:VCARD\n");
    assert!(parse(&text).is_empty());
}

#[test]
fn junk_is_harmless() {
    for junk in ["", "BEGIN:VCARD", "END:VCARD", ":::", "BEGIN:VCARD\nFN\nEMAIL;TYPE=\"a:b\":x@y\nEND:VCARD", &"BEGIN:VCARD\n".repeat(1000)] {
        let _ = parse(junk);
    }
    assert_eq!(parse("BEGIN:VCARD\nEMAIL;TYPE=\"a:b\":x@y\nEND:VCARD")[0].emails[0].value, "x@y", "colons in quoted parameters");
}

/// The people search reads accents away, both ways round, as the mail search does.
#[test]
fn a_card_is_found_without_its_accents() {
    let c = Card { name: "Hélène Dupré".into(), org: "Société Générale".into(), ..Default::default() };
    for q in ["helene", "DUPRE", "societe", "hélène"] {
        assert!(c.matches(q), "{q}");
    }
    let plain = Card { name: "Helene Dupre".into(), ..Default::default() };
    assert!(plain.matches("Hélène") && !plain.matches("zoé"));
}

#[test]
fn categories_and_class_are_read_bounded_and_written_back() {
    let text = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:ana\r\nFN:Ana\r\nCATEGORIES:Clients,Golf\\, club, clients ,,\r\nCATEGORIES:Board\r\nCLASS:CONFIDENTIAL\r\nEND:VCARD\r\n";
    let c = &parse(text)[0];
    assert_eq!(c.categories, ["Clients", "Golf, club", "Board"], "split at commas not escaped, none twice, two lines read");
    assert!(c.private, "confidential is private");
    assert!(!c.extra.iter().any(|l| l.starts_with("CATEGORIES") || l.starts_with("CLASS")), "read, not kept as written");
    let back = &parse(&write(c))[0];
    assert_eq!((back.categories.clone(), back.private), (c.categories.clone(), true));
    // As written while they say the same (#324); made private here, `PRIVATE`.
    assert!(write(c).contains("CLASS:CONFIDENTIAL\r\n"), "{}", write(c));
    assert!(write(c).contains("CATEGORIES:Clients,Golf\\, club, clients ,,\r\nCATEGORIES:Board\r\n"), "{}", write(c));
    let made = Card { uid: "m".into(), name: "M".into(), private: true, ..Default::default() };
    assert!(write(&made).contains("CLASS:PRIVATE\r\n"));
    // A stranger's list: at most so many, each so long, no control characters.
    let many = (0..500).map(|i| format!("c{i}")).collect::<Vec<_>>().join(",");
    let long = "x".repeat(5000);
    let text = format!("BEGIN:VCARD\r\nUID:z\r\nFN:Z\r\nCATEGORIES:{long},a\u{7}b,{many}\r\nCLASS:PUBLIC\r\nEND:VCARD\r\n");
    let c = &parse(&text)[0];
    assert_eq!(c.categories.len(), MAX_CARD_CATEGORIES);
    assert!(c.categories.iter().all(|x| x.chars().count() <= MAX_CATEGORY_CHARS && !x.contains('\u{7}')));
    assert_eq!(c.categories.get(1).map(String::as_str), Some("ab"));
    assert!(!c.private, "public isn't private");
    let plain = Card { uid: "p".into(), name: "P".into(), ..Default::default() };
    assert!(!write(&plain).contains("CATEGORIES") && !write(&plain).contains("CLASS"), "nothing written for none");
}

#[test]
fn a_contact_group_is_told_from_a_person() {
    let group = parse("BEGIN:VCARD\r\nVERSION:4.0\r\nUID:g1\r\nFN:Team\r\nKIND:group\r\nMEMBER:urn:uuid:a\r\nEND:VCARD\r\n");
    assert!(group.first().is_some_and(Card::is_group), "{group:?}");
    let typed = Card { extra: vec!["KIND;VALUE=text: Group ".into()], ..Default::default() };
    assert!(typed.is_group());
    let person = parse("BEGIN:VCARD\r\nVERSION:4.0\r\nUID:p1\r\nFN:Ana\r\nKIND:individual\r\nEND:VCARD\r\n");
    assert!(person.first().is_some_and(|c| !c.is_group()));
    assert!(!Card { extra: vec!["X-KIND:group".into(), "NOTE:KIND:group".into()], ..Default::default() }.is_group());
}
