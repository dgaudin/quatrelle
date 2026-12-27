// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: contacts CSV bytes, conservative repeat-import identity, and scoped export.

use quatrelle_model::pim::{LOCAL, StoredCard};
use quatrelle_model::vcard::{Card, csv};

use super::*;

fn utf16le(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xff, 0xfe];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

#[test]
fn utf16_csv_opens_as_bytes_and_a_repeat_adds_nobody() {
    let mut s = sample_session("csv-utf16");
    let scratch = TempFolder::new("csv-utf16");
    let text = "First Name,Last Name,E-mail Address,Legacy ID\r\nZoë,Łukasz,zoe@example.com,42\r\n";
    let path = scratch.put("contacts.CSV", &utf16le(text));
    let before = s.people("").len();

    let held = open_path(&mut s, &path).unwrap();
    assert_eq!(held["kind"], "contacts", "{held}");
    assert_eq!((held["count"].as_u64(), held["already"].as_u64(), held["unreadable"].as_u64()), (Some(1), Some(0), Some(0)), "{held}");
    assert_eq!(held["ignored"], json!(["Legacy ID"]), "{held}");
    assert_eq!(s.people("").len(), before, "opening adds nobody");
    assert!(s.take_jobs().is_empty(), "opening asks no server for anything");

    let added = add_path(&mut s, &path).unwrap();
    assert_eq!((added["added"].as_u64(), added["already"].as_u64()), (Some(1), Some(0)), "{added}");
    assert_eq!(added["ignored"], json!(["Legacy ID"]), "{added}");
    let card = s.people("").into_iter().find(|person| person.card.given == "Zoë").expect("the UTF-16 card");
    assert_eq!(card.card.family, "Łukasz");

    let held = open_path(&mut s, &path).unwrap();
    assert_eq!((held["count"].as_u64(), held["already"].as_u64()), (Some(0), Some(1)), "{held}");
    let added = add_path(&mut s, &path).unwrap();
    assert_eq!((added["added"].as_u64(), added["already"].as_u64()), (Some(0), Some(1)), "{added}");
    assert_eq!(s.people("").len(), before + 1, "the repeat import changes nothing");
    done(s);
}

#[test]
fn a_browser_csv_keeps_windows_1252_bytes_and_validates_its_source() {
    let mut s = sample_session("csv-picked");
    let bytes = b"Pr\xe9nom;Nom;Adresse de messagerie;Note interne\r\nAndr\xe9;Martin;andre@example.com;42\r\n".to_vec();
    let held = s.open_picked("picked.csv", &bytes, Default::default()).unwrap();
    assert_eq!(held["count"], 1, "{held}");
    assert_eq!(held["path"], "", "a picked file has no native path");
    assert_eq!(held["ignored"], json!(["Note interne"]), "{held}");
    assert!(!s.people("").iter().any(|person| person.card.given == "André"), "opening adds nobody");
    let added = s.add_picked("picked.csv", &bytes, Default::default()).unwrap();
    assert_eq!(added["added"], 1, "{added}");
    assert!(s.people("").iter().any(|person| person.card.given == "André" && person.card.family == "Martin"));

    assert!(s.open_picked("picked.txt", &bytes, Default::default()).is_err());
    assert!(
        s.open_picked("picked.csv", b"not contacts", Default::default()).is_err() && s.open_picked("picked.csv", b"", Default::default()).is_err()
    );
    let long = vec![b'a'; csv::MAX_INPUT_BYTES + 1];
    for name in ["long.csv", "long.vcf"] {
        let refused =
            [s.open_picked(name, &long, Default::default()), s.add_picked(name, &long, Default::default())].map(|r| r.unwrap_err().to_string());
        assert!(refused.iter().all(|r| r.contains("too big")), "{refused:?}");
    }
    // The commands take a path, not a list of bytes: each would be a number of its own in memory.
    assert!(s.run("file.open", &json!({"name": "picked.csv", "data": bytes})).is_err());
    done(s);
}

#[test]
fn someone_is_known_by_an_address_and_a_name_and_never_replaced() {
    let mut s = sample_session("csv-email-identity");
    s.run("contact.create", &json!({"name": "Zoé Martin", "emails": ["Person@Example.com"], "org": "Studio"})).unwrap();
    let scratch = TempFolder::new("csv-email-identity");
    let path = scratch.put(
        "people.csv",
        "Display Name,E-mail Address,First Name,Last Name,Company\r\nZOE MARTIN, person@example.com ,,,Other\r\n\"Martin, Zoe\",PERSON@example.com,,,\r\n,person@example.com,Zoé,Martin,\r\n,person@example.com,,,\r\nperson@example.com,person@example.com,,,\r\nOther Person,other@example.com,,,\r\n"
            .as_bytes(),
    );
    let held = open_path(&mut s, &path).unwrap();
    assert_eq!((held["count"].as_u64(), held["already"].as_u64()), (Some(1), Some(5)), "{held}");
    let added = add_path(&mut s, &path).unwrap();
    assert_eq!((added["added"].as_u64(), added["already"].as_u64()), (Some(1), Some(5)), "{added}");
    let matching: Vec<_> = s
        .people("")
        .into_iter()
        .filter(|person| person.card.emails.iter().any(|email| email.value.trim().eq_ignore_ascii_case("person@example.com")))
        .collect();
    assert_eq!(matching.len(), 1);
    assert_eq!(matching[0].card.display(), "Zoé Martin", "the card already there stays as it was");
    assert_eq!(matching[0].card.org, "Studio");
    done(s);
}

/// A family's address, or `contact@`, is several people's: two names are two people, and those
/// the file gives once are there once however often it's brought in.
#[test]
fn two_people_who_share_an_address_are_two() {
    let mut s = sample_session("csv-shared-address");
    let scratch = TempFolder::new("csv-shared-address");
    let path = scratch.put(
        "p.csv",
        b"First Name,Last Name,E-mail Address,Mobile Phone,Suffix\r\nMaud,Riviere,famille@example.com,0600000001,\r\nLeo,Riviere,famille@example.com,0600000002,\r\n\
Ina,Blanc,contact@example.com,,\r\nTom,Noir,contact@example.com,,\r\nSam,Okafor,okafor@example.com,,Sr.\r\nSam,Okafor,okafor@example.com,,Jr.\r\n",
    );
    let before = s.people("").len();
    let held = open_path(&mut s, &path).unwrap();
    assert_eq!((held["count"].as_u64(), held["already"].as_u64()), (Some(6), Some(0)), "{held}");
    assert_eq!(add_path(&mut s, &path).unwrap()["added"], 6);
    let again = add_path(&mut s, &path).unwrap();
    assert_eq!((again["added"].as_u64(), again["already"].as_u64()), (Some(0), Some(6)), "{again}");
    assert_eq!(s.people("").len(), before + 6);
    done(s);
}

/// An address alone is the first person with a name who has it, and only them.
#[test]
fn an_address_without_a_name_is_one_persons() {
    let mut s = sample_session("csv-nameless");
    let scratch = TempFolder::new("csv-nameless");
    let path = scratch.put(
        "p.csv",
        b"Display Name,E-mail Address\r\n,contact@example.com\r\nIna Blanc,contact@example.com\r\nTom Noir,contact@example.com\r\n,contact@example.com\r\n",
    );
    for (added, already) in [(2, 2), (0, 4), (0, 4)] {
        let answer = add_path(&mut s, &path).unwrap();
        assert_eq!((answer["added"].as_u64(), answer["already"].as_u64()), (Some(added), Some(already)), "{answer}");
    }
    assert!(s.people("").iter().any(|p| p.card.display() == "Tom Noir"));
    done(s);
}

/// Someone in an address book shared with the user, and a contact group of the same name, take
/// nobody out of the file.
#[test]
fn a_shared_address_book_or_a_group_takes_nobody_out() {
    let mut s = sample_session("csv-shared-book");
    let p = s.pim_mut("sample");
    p.books.push(quatrelle_model::pim::BookInfo { id: "public".into(), name: "Directory".into(), read_only: true, ..Default::default() });
    let card = Card {
        uid: "their-zoe".into(),
        name: "Zoe Park Csv".into(),
        emails: vec![quatrelle_model::vcard::Typed { value: "zoe-csv@example.com".into(), kind: String::new() }],
        ..Default::default()
    };
    p.cards.push(StoredCard { book: "public".into(), card, ..Default::default() });
    let mut group = Card { uid: "group-csv".into(), name: "Atelier Csv".into(), ..Default::default() };
    group.mark_group();
    p.cards.push(StoredCard { book: LOCAL.into(), card: group, ..Default::default() });
    let data = b"Display Name,E-mail Address\r\nZoe Park Csv,zoe-csv@example.com\r\nAtelier Csv,\r\n".to_vec();
    let added = s.add_picked("p.csv", &data, Default::default()).unwrap();
    assert_eq!((added["added"].as_u64(), added["already"].as_u64()), (Some(2), Some(0)), "{added}");
    done(s);
}

/// The same number and name are the same person though one of the two has an address too, and a
/// company is known by its own; names of a megabyte with fifty addresses each don't fill the memory.
#[test]
fn a_number_and_a_name_are_enough_and_long_names_are_not_copied() {
    let mut s = sample_session("csv-number-name");
    s.run("contact.create", &json!({"name": "Ina Csv", "emails": ["ina-csv@example.com"], "phones": ["02 40 00 00 01"]})).unwrap();
    let text = "Display Name,Business Phone,Company\r\nIna Csv,0240000001,\r\n,02 40 00 00 02,Garage Martin\r\n,0240000002,GARAGE MARTIN\r\n,0240000002,Studio\r\n";
    let held = s.open_picked("p.csv", text.as_bytes(), Default::default()).unwrap();
    assert_eq!((held["count"].as_u64(), held["already"].as_u64()), (Some(2), Some(2)), "{held}");

    let addresses = |n: usize| (0..50).map(|i| format!("a{n}x{i}@example.com")).collect::<Vec<_>>().join(" ::: ");
    let mut text = String::from("Display Name,E-mail Address\r\n");
    for n in 0..15 {
        text.push_str(&format!("{n}{},{}\r\n", "x".repeat(1_000_000), addresses(n)));
    }
    let started = std::time::Instant::now();
    let held = s.file_csv(text.as_bytes(), Default::default()).unwrap();
    assert_eq!((held.items.len(), held.already), (15, 0));
    assert!(started.elapsed() < std::time::Duration::from_secs(30), "took {:?}", started.elapsed());
    done(s);
}

#[test]
fn without_email_a_number_and_the_folded_name_must_both_match() {
    let mut s = sample_session("csv-phone-identity");
    s.run("contact.create", &json!({"name": "Élodie Martin", "phones": [{"value": "+33 1 23 45 67 89", "kind": "cell"}]})).unwrap();
    let scratch = TempFolder::new("csv-phone-identity");
    let path = scratch.put(
        "people.csv",
        concat!(
            "Display Name,Mobile Phone\r\n",
            "elodie martin,+33-1-23-45-67-89\r\n",
            "Élodie Martin,+33 1 23 45 67 89\r\n",
            "Other Person,+33 1 23 45 67 89\r\n",
        )
        .as_bytes(),
    );
    let held = open_path(&mut s, &path).unwrap();
    assert_eq!((held["count"].as_u64(), held["already"].as_u64()), (Some(1), Some(2)), "{held}");
    let added = add_path(&mut s, &path).unwrap();
    assert_eq!(added["added"], 1, "the same number with another name is a different card: {added}");
    assert!(s.people("").iter().any(|person| person.card.display() == "Other Person"));
    done(s);
}

#[test]
fn name_only_and_phone_only_cards_use_their_exact_projection() {
    let mut s = sample_session("csv-projection-identity");
    let scratch = TempFolder::new("csv-projection-identity");
    let path = scratch.put(
        "people.csv",
        concat!(
            "Display Name,Mobile Phone,Notes\r\n",
            "CSV Solo 7f3a,,same\r\n",
            "CSV Solo 7f3a,,same\r\n",
            "CSV Solo 7f3a,,different\r\n",
            ",+33 1 23 45 67 89,phone\r\n",
            ",+33 1 23 45 67 89,phone\r\n",
            ",+33 1 23 45 67 89,other\r\n",
        )
        .as_bytes(),
    );
    let held = open_path(&mut s, &path).unwrap();
    assert_eq!((held["count"].as_u64(), held["already"].as_u64(), held["unreadable"].as_u64()), (Some(4), Some(2), Some(0)), "{held}");
    let added = add_path(&mut s, &path).unwrap();
    assert_eq!((added["added"].as_u64(), added["already"].as_u64()), (Some(4), Some(2)), "{added}");
    assert!(s.people("").iter().any(|person| person.card.display() == "+33 1 23 45 67 89"), "a phone-only card has a display name");

    let held = open_path(&mut s, &path).unwrap();
    assert_eq!((held["count"].as_u64(), held["already"].as_u64()), (Some(0), Some(6)), "every row is known on a repeat: {held}");
    done(s);
}

/// Google Contacts gives one address book as a `.vcf` and as a CSV: the second adds nobody,
/// however each writes a name, for someone with a middle name, an address, a number or neither.
#[test]
fn googles_two_exports_are_the_same_people() {
    let mut s = sample_session("csv-google-twice");
    let scratch = TempFolder::new("csv-google-twice");
    let people = [
        ("Jean Pierre Dupont 7a", "Dupont 7a;Jean;Pierre;;", ["Jean", "Pierre", "Dupont 7a", "", ""], "jean7a@example.com", ""),
        ("Martin 7a\\, Zoé", "Martin 7a;Zoé;;;", ["Zoé", "", "Martin 7a", "", ""], "zoe7a@example.com", ""),
        ("j.durand7a", ";j.durand7a;;;", ["j.", "", "durand7a", "", ""], "j.durand7a@example.com", ""),
        ("Dr. Ana Lima 7a Jr.", "Lima 7a;Ana;;Dr.;Jr.", ["Ana", "", "Lima 7a", "Dr.", "Jr."], "ana7a@example.com", ""),
        ("", ";;;;", ["", "", "", "", ""], "nobody7a@example.com", ""),
        ("Tom Alan Noir 7a", "Noir 7a;Tom;Alan;;", ["Tom", "Alan", "Noir 7a", "", ""], "", "+33 2 40 00 00 07"),
        ("Ida May Roux 7a", "Roux 7a;Ida;May;;", ["Ida", "May", "Roux 7a", "", ""], "", ""),
    ];
    let mut vcf = String::new();
    let mut csv = String::from("First Name,Middle Name,Last Name,Title,Suffix,E-mail Address,Mobile Phone,Categories,Job Title\r\n");
    for (shown, n, [given, middle, family, title, suffix], email, phone) in people {
        let line = |name: &str, value: &str| if value.is_empty() { String::new() } else { format!("{name}:{value}\r\n") };
        let (email_line, phone_line) = (line("EMAIL;TYPE=INTERNET", email), line("TEL;TYPE=CELL", phone));
        vcf.push_str(&format!(
            "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:{shown}\r\nN:{n}\r\n{email_line}{phone_line}CATEGORIES:myContacts\r\nitem1.X-ABLabel:\r\nEND:VCARD\r\n"
        ));
        csv.push_str(&format!("{given},{middle},{family},{title},{suffix},{email},{phone},,\r\n"));
    }
    let (vcf, csv) = (scratch.put("contacts.vcf", vcf.as_bytes()), scratch.put("contacts.csv", csv.as_bytes()));
    assert_eq!(add_path(&mut s, &vcf).unwrap()["added"], 7);
    assert!(s.people("7a").iter().all(|p| p.card.categories.is_empty() && p.card.note.is_empty()), "Google's own group is no category");
    let again = add_path(&mut s, &csv).unwrap();
    assert_eq!((again["added"].as_u64(), again["already"].as_u64()), (Some(0), Some(7)), "{again}");

    // The others of the line stay, here and on the card as it's written again.
    let one = b"BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Leo 7b\r\nCATEGORIES:myContacts,Amis,mycontacts too\r\nEND:VCARD\r\n";
    add_path(&mut s, &scratch.put("one.vcf", one)).unwrap();
    let leo = s.people("Leo 7b").remove(0).card;
    assert_eq!(leo.categories, ["Amis", "mycontacts too"]);
    assert!(!quatrelle_model::vcard::write(&leo).contains("myContacts"));
    done(s);
}

/// Which of a date's numbers is the day is said by the whole file, so by each import of a big one
/// the same, though the line that says it comes in with the second only.
#[test]
fn each_import_of_a_big_file_reads_its_dates_alike() {
    let mut s = sample_session("csv-dates");
    let people = crate::cmd::MAX_FILE_CARDS + 10;
    let mut text = String::from("Display Name,E-mail Address,Birthday\r\n");
    for n in 0..people {
        text.push_str(&format!("Dated {n},dated{n}@example.com,03/04/1980\r\n"));
    }
    text.push_str("Dated last,dated@example.com,25/12/1980\r\n");
    let (name, bytes) = ("dates.csv", text.as_bytes());
    for added in [crate::cmd::MAX_FILE_CARDS, 11, 0] {
        assert_eq!(s.add_picked(name, bytes, Default::default()).unwrap()["added"].as_u64(), Some(added as u64));
        let dated = s.people("Dated ");
        assert!(dated.iter().all(|p| matches!(p.card.birthday.as_str(), "1980-04-03" | "1980-12-25") && p.card.note.is_empty()), "{added}");
    }
    assert_eq!(s.people("Dated ").len(), people + 1);
    done(s);
}

/// A big address book comes in over several times, as a `.vcf` does: each takes the next ones.
#[test]
fn a_big_file_goes_on_where_it_stopped() {
    let mut s = sample_session("csv-cap");
    let scratch = TempFolder::new("csv-cap");
    let cap = crate::cmd::MAX_FILE_CARDS;
    let people = cap + cap / 2;
    let mut text = String::from("Display Name,E-mail Address\r\n");
    for n in 0..people {
        text.push_str(&format!("Bulk {n},bulk{n}@example.com\r\n"));
    }
    // The last one twice: there already, though past what goes in at once.
    text.push_str(&format!("Bulk {0},bulk{0}@example.com\r\n", people - 1));
    let path = scratch.put("bulk.csv", text.as_bytes());
    let before = s.people("").len();
    let told = |v: &Value| ["added", "already", "more"].map(|k| v[k].as_u64().unwrap_or_default() as usize);
    let held = open_path(&mut s, &path).unwrap();
    assert_eq!(
        (held["count"].as_u64(), held["more"].as_u64(), held["already"].as_u64()),
        (Some(cap as u64), Some(cap as u64 / 2), Some(1)),
        "{held}"
    );
    assert_eq!(told(&add_path(&mut s, &path).unwrap()), [cap, 1, cap / 2]);
    assert_eq!(told(&add_path(&mut s, &path).unwrap()), [cap / 2, cap + 1, 0], "the second time takes the rest");
    assert_eq!(told(&add_path(&mut s, &path).unwrap()), [0, people + 1, 0], "and then nobody is left to add");
    assert_eq!(s.people("").len(), before + people);
    done(s);
}

/// Whoever the model reads has a name to show; what comes before or after a name isn't one.
#[test]
fn everyone_read_has_a_name_to_show() {
    let mut s = sample_session("csv-name-forms");
    let text = "Middle Name,Nickname,Name Prefix,Name Suffix,Company,Business Phone\r\nMiddle,,,,,\r\n,Nick,,,,\r\n,,Dr.,Jr.,,\r\n,,,,Garage 9f1,0240000009\r\n,,,,,0240000010\r\n";
    let (name, bytes) = ("names.csv", text.as_bytes());
    let held = s.open_picked(name, bytes, Default::default()).unwrap();
    assert_eq!((held["count"].as_u64(), held["unreadable"].as_u64()), (Some(4), Some(1)), "{held}");
    assert_eq!(held["titles"], json!(["Middle", "Nick", "Garage 9f1", "0240000010"]), "{held}");
    let added = s.add_picked(name, bytes, Default::default()).unwrap();
    assert_eq!(added["added"], 4, "{added}");
    for name in ["Middle", "Nick", "Garage 9f1", "0240000010"] {
        assert!(s.people("").iter().any(|person| person.card.display() == name), "{name}");
    }
    assert_eq!(s.people("garage 9f1").len(), 1, "and is found by it");
    done(s);
}

/// The names in the question are on one line and read in their own order, a number's too.
#[test]
fn the_names_asked_about_are_plain() {
    let mut s = sample_session("csv-plain-names");
    let text = "Display Name,Business Phone\r\n,02 40\u{202e} 00 00 11\r\n\"Ina\nLima 7d\",\r\n";
    let scratch = TempFolder::new("csv-plain-names");
    let held = open_path(&mut s, &scratch.put("p.csv", text.as_bytes())).unwrap();
    assert_eq!(held["titles"], json!(["02 40 00 00 11", "InaLima 7d"]), "{held}");
    done(s);
}

/// The nickname someone is given here isn't told to others: their address goes without a name.
#[test]
fn a_nickname_isnt_written_to_others() {
    let mut s = sample_session("csv-nickname");
    let text = "Nickname,Title,Job Title,E-mail Address,Company\r\nLittle Bear 3c,Dr.,,bear-3c@example.com,Studio\r\n";
    s.add_picked("p.csv", text.as_bytes(), Default::default()).unwrap();
    let person = s.person_by_email("bear-3c@example.com").expect("the contact");
    assert_eq!((person.card.nickname.as_str(), person.card.display().as_str()), ("Little Bear 3c", "bear-3c@example.com"));
    let uid = person.card.uid.clone();
    let group = s.run("group.create", &json!({"name": "Bears 3c", "members": [{"uid": uid}]})).unwrap();
    assert!(
        !group.to_string().contains("Little Bear") && !s.people("Bears 3c").iter().any(|p| format!("{:?}", p.card.extra).contains("Little Bear"))
    );
    done(s);
}

#[test]
fn export_uses_the_exact_scope_asks_for_disk_and_changes_no_contact() {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    let mut s = sample_session("csv-export");
    let alpha = s.run("contact.create", &json!({"name": "CSV Scope Alpha 7c1", "emails": ["alpha@example.com"]})).unwrap();
    let beta = s.run("contact.create", &json!({"name": "CSV Scope Beta 7c1", "emails": ["beta@example.com"]})).unwrap();
    let book = s.run("book.create", &json!({"account": "sample", "name": "CSV Scope book"})).unwrap()["book"].as_str().unwrap().to_string();
    s.run("contact.move", &json!({"uid": beta["uid"].clone(), "book": book.clone()})).unwrap();
    let alpha_uid = alpha["uid"].as_str().unwrap();
    assert!(s.find_person(alpha_uid).is_some());
    assert_eq!(s.contacts_csv("CSV Scope", None, None).unwrap().contacts, 2, "both books without a scope");
    assert_eq!(s.contacts_csv("CSV Scope", Some("sample"), Some(&book)).unwrap().contacts, 1);
    assert_eq!(s.contacts_csv("Alpha", Some("sample"), Some(&book)).unwrap().contacts, 0, "query and book both apply");

    let (asked, documented) = s.registry().get("contacts.exportCsv").map(|spec| (spec.asks.is_some(), spec.params)).unwrap();
    assert!(asked, "writing to disk always asks an agent first");
    assert!(s.registry().get("contacts.exportCsv").is_some_and(|spec| (spec.enabled)(&s).is_none()), "native disk export is enabled");
    for key in ["path", "query", "account", "book"] {
        assert!(documented.contains(key), "the params name {key}: {documented}");
    }
    let scratch = TempFolder::new("csv-export");
    let path = scratch.0.join("contacts.csv");
    std::fs::write(&path, b"old").unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let (revision, count) = (s.pim_revision, s.people("").len());
    let saved = s
        .run("contacts.exportCsv", &json!({"path": path.display().to_string(), "query": "CSV Scope", "account": "sample", "book": book.clone()}))
        .unwrap();
    assert_eq!(saved["contacts"], 1, "{saved}");
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(saved["bytes"].as_u64(), Some(bytes.len() as u64));
    assert!(bytes.starts_with(&[0xef, 0xbb, 0xbf]), "the UTF-8 mark is written");
    let text = String::from_utf8(bytes).unwrap();
    assert!(text.contains("CSV Scope Beta 7c1") && !text.contains("CSV Scope Alpha 7c1"), "only the selected book is written");
    assert_eq!((s.pim_revision, s.people("").len()), (revision, count), "export mutates no contact");
    assert!(s.take_jobs().is_empty(), "export asks no sync");
    #[cfg(unix)]
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600, "an existing file becomes private");

    let invalid = scratch.0.join("invalid.csv");
    for params in [
        json!({"path": invalid.display().to_string(), "account": "sample"}),
        json!({"path": invalid.display().to_string(), "book": book.clone()}),
        json!({"path": invalid.display().to_string(), "account": "missing", "book": book.clone()}),
        json!({"path": invalid.display().to_string(), "account": "sample", "book": "missing"}),
        json!({"path": invalid.display().to_string(), "query": 42}),
        json!({"path": invalid.display().to_string(), "query": null}),
        json!({"path": invalid.display().to_string(), "account": 42, "book": book.clone()}),
        json!({"path": invalid.display().to_string(), "account": "sample", "book": false}),
    ] {
        assert!(s.run("contacts.exportCsv", &params).is_err(), "{params}");
    }
    assert!(!invalid.exists(), "a refused scope writes nothing");
    let missing = scratch.0.join("missing/contacts.csv");
    assert!(s.run("contacts.exportCsv", &json!({"path": missing.display().to_string(), "query": "CSV Scope"})).is_err());
    assert!(!scratch.0.join("missing").exists(), "a failed export creates no parent directory");
    done(s);
}

/// What a CSV can't hold is said: the contacts with something else on their card, and the groups.
#[test]
fn an_export_says_what_it_leaves_out() {
    let mut s = sample_session("csv-left-out");
    s.run("contact.create", &json!({"name": "Left Ana 4d2", "emails": ["ana@example.com"]})).unwrap();
    let emails: Vec<String> = (0..6).map(|n| format!("ben{n}@example.com")).collect();
    s.run("contact.create", &json!({"name": "Left Ben 4d2", "emails": emails})).unwrap();
    s.run("contact.create", &json!({"name": "Left Cleo 4d2", "ims": ["cleo@chat.example"]})).unwrap();
    s.run("group.create", &json!({"name": "Left Group 4d2", "members": ["ana@example.com"]})).unwrap();
    let out = s.contacts_csv("4d2", None, None).unwrap();
    assert_eq!((out.contacts, out.incomplete, out.groups), (3, 2, 1));
    let text = String::from_utf8(out.bytes).unwrap();
    assert!(text.contains("Left Ana") && !text.contains("Left Group"), "a group isn't written as a person");
    let scratch = TempFolder::new("csv-left-out");
    let path = scratch.0.join("contacts.csv").display().to_string();
    let saved = s.run("contacts.exportCsv", &json!({"path": path, "query": "4d2"})).unwrap();
    assert_eq!((saved["contacts"].as_u64(), saved["incomplete"].as_u64(), saved["groups"].as_u64()), (Some(3), Some(2), Some(1)), "{saved}");
    done(s);
}

#[cfg(unix)]
#[test]
fn export_replaces_a_link_without_following_it_and_a_failed_rename_keeps_the_old_place() {
    let mut s = sample_session("csv-atomic-export");
    s.run("contact.create", &json!({"name": "CSV Atomic 31b", "emails": ["atomic@example.com"]})).unwrap();
    let scratch = TempFolder::new("csv-atomic-export");
    let target = scratch.0.join("target.txt");
    std::fs::write(&target, b"keep").unwrap();
    let link = scratch.0.join("link.csv");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let saved = s.run("contacts.exportCsv", &json!({"path": link.display().to_string(), "query": "CSV Atomic 31b"})).unwrap();
    assert_eq!(saved["contacts"], 1, "{saved}");
    assert_eq!(std::fs::read(&target).unwrap(), b"keep", "the link's target is never written or chmodded");
    assert!(!std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "the link itself is replaced");
    assert!(std::fs::read(&link).unwrap().starts_with(&[0xef, 0xbb, 0xbf]));

    let directory = scratch.0.join("directory.csv");
    std::fs::create_dir(&directory).unwrap();
    let old = directory.join("old.txt");
    std::fs::write(&old, b"keep").unwrap();
    assert!(s.run("contacts.exportCsv", &json!({"path": directory.display().to_string(), "query": "CSV Atomic 31b"})).is_err());
    assert_eq!(std::fs::read(&old).unwrap(), b"keep", "a failed rename leaves the old place whole");
    done(s);
}

#[test]
fn export_output_has_an_exact_byte_bound() {
    let text = csv::write(&[]);
    assert_eq!(csv::write_bounded(&[], text.len()).as_deref(), Some(text.as_str()));
    assert!(csv::write_bounded(&[], text.len() - 1).is_none(), "one byte less refuses the same output");

    let mut s = sample_session("csv-export-bytes");
    let p = s.pim_mut("sample");
    let cards = csv::MAX_OUTPUT_BYTES / csv::MAX_FIELD_BYTES + 1;
    for n in 0..cards {
        p.cards.push(StoredCard {
            book: LOCAL.into(),
            card: Card { uid: format!("csv-bytes-{n}"), name: format!("CSV Huge {n}"), note: "x".repeat(csv::MAX_FIELD_BYTES), ..Default::default() },
            ..Default::default()
        });
    }
    let error = s.contacts_csv("CSV Huge", None, None).unwrap_err().to_string();
    assert!(error.contains("more than 16 MB") && csv::MAX_OUTPUT_BYTES == 16 << 20, "{error}");
    done(s);
}

#[test]
fn export_refuses_to_silently_truncate_past_the_model_cap() {
    let mut s = sample_session("csv-export-cap");
    let p = s.pim_mut("sample");
    for n in 0..=csv::MAX_CARDS {
        p.cards.push(StoredCard {
            book: LOCAL.into(),
            card: Card { uid: format!("csv-cap-{n}"), name: format!("CSV Cap {n}"), ..Default::default() },
            ..Default::default()
        });
    }
    let error = s.contacts_csv("CSV Cap", None, None).unwrap_err().to_string();
    assert!(error.contains("50,000 contacts at most") && csv::MAX_CARDS == 50_000, "{error}");
    done(s);
}
