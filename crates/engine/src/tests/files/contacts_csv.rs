// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: contacts CSV bytes, conservative repeat-import identity, and scoped export.

use quatrelle_model::pim::{LOCAL, StoredCard};
use quatrelle_model::vcard::Card;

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
    let params = json!({"name": "picked.csv", "data": bytes.clone()});
    let held = s.run("file.open", &params).unwrap();
    assert_eq!(held["count"], 1, "{held}");
    assert_eq!(held["path"], "", "a picked file has no native path");
    assert_eq!(held["ignored"], json!(["Note interne"]), "{held}");
    assert!(!s.people("").iter().any(|person| person.card.given == "André"), "opening adds nobody");
    let added = s.run("file.add", &params).unwrap();
    assert_eq!(added["added"], 1, "{added}");
    assert!(s.people("").iter().any(|person| person.card.given == "André" && person.card.family == "Martin"));

    assert!(s.run("file.open", &json!({"name": "picked.txt", "data": bytes.clone()})).is_err());
    assert!(s.run("file.open", &json!({"path": "picked.csv", "name": "picked.csv", "data": bytes})).is_err());
    assert!(s.run("file.open", &json!({"name": "picked.csv", "data": "not bytes"})).is_err());
    assert!(s.run("file.open", &json!({"data": []})).is_err());
    done(s);
}

#[test]
fn email_identity_ignores_case_and_surrounding_space_without_replacing_the_card() {
    let mut s = sample_session("csv-email-identity");
    s.run("contact.create", &json!({"name": "Existing Name", "emails": ["Person@Example.com"]})).unwrap();
    let scratch = TempFolder::new("csv-email-identity");
    let path = scratch.put(
        "people.csv",
        b"Display Name,E-mail Address\r\nNew Name, person@example.com \r\nNew Name,PERSON@example.com\r\nOther Person,other@example.com\r\n",
    );
    let held = open_path(&mut s, &path).unwrap();
    assert_eq!((held["count"].as_u64(), held["already"].as_u64()), (Some(1), Some(2)), "{held}");
    let added = add_path(&mut s, &path).unwrap();
    assert_eq!((added["added"].as_u64(), added["already"].as_u64()), (Some(1), Some(2)), "{added}");
    let matching: Vec<_> = s
        .people("")
        .into_iter()
        .filter(|person| person.card.emails.iter().any(|email| email.value.trim().eq_ignore_ascii_case("person@example.com")))
        .collect();
    assert_eq!(matching.len(), 1);
    assert_eq!(matching[0].card.display(), "Existing Name", "the card already there stays as it was");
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

#[test]
fn rows_past_the_import_cap_do_not_identify_later_rows() {
    let mut s = sample_session("csv-cap-identity");
    let scratch = TempFolder::new("csv-cap-identity");
    let cap = crate::cmd::MAX_FILE_CARDS as u64;
    let mut text = String::from("Display Name,E-mail Address\r\n");
    for n in 0..=crate::cmd::MAX_FILE_CARDS {
        text.push_str(&format!("Bulk {n},bulk{n}@example.com\r\n"));
    }
    text.push_str(&format!("Bulk {0},bulk{0}@example.com\r\n", crate::cmd::MAX_FILE_CARDS));
    let path = scratch.put("bulk.csv", text.as_bytes());
    let held = open_path(&mut s, &path).unwrap();
    assert_eq!(held["count"].as_u64(), Some(cap), "{held}");
    assert_eq!(held["more"].as_u64(), Some(2), "both rows past the cap are 'more', not 'already': {held}");
    assert_eq!(held["already"].as_u64(), Some(0), "{held}");

    let before = s.people("").len();
    let added = add_path(&mut s, &path).unwrap();
    assert_eq!((added["added"].as_u64(), added["already"].as_u64(), added["more"].as_u64()), (Some(cap), Some(0), Some(2)), "{added}");
    let held = open_path(&mut s, &path).unwrap();
    assert_eq!(
        (held["count"].as_u64(), held["already"].as_u64(), held["more"].as_u64()),
        (Some(0), Some(cap), Some(2)),
        "the repeat keeps the same cap: {held}"
    );
    let added = add_path(&mut s, &path).unwrap();
    assert_eq!((added["added"].as_u64(), added["already"].as_u64(), added["more"].as_u64()), (Some(0), Some(cap), Some(2)), "{added}");
    assert_eq!(s.people("").len(), before + crate::cmd::MAX_FILE_CARDS, "the tail is never drained by repeats");
    done(s);
}

#[test]
fn every_csv_name_form_the_model_accepts_has_a_display_value() {
    let mut s = sample_session("csv-name-forms");
    let bytes = concat!("Middle Name,Nickname,Name Prefix,Name Suffix\r\n", "Middle,,,,\r\n", ",Nick,,\r\n", ",,Dr.,Jr.\r\n",).as_bytes().to_vec();
    let params = json!({"name": "names.csv", "data": bytes});
    let held = s.run("file.open", &params).unwrap();
    assert_eq!((held["count"].as_u64(), held["unreadable"].as_u64()), (Some(3), Some(0)), "{held}");
    for name in ["Middle", "Nick", "Dr."] {
        assert!(held["titles"].as_array().is_some_and(|titles| titles.iter().any(|title| title == name)), "{name}: {held}");
    }
    let added = s.run("file.add", &params).unwrap();
    assert_eq!(added["added"], 3, "{added}");
    for name in ["Middle", "Nick", "Dr."] {
        assert!(s.people("").iter().any(|person| person.card.display() == name), "{name}");
    }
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
    assert_eq!(s.contacts_csv("CSV Scope", None, None).unwrap().1, 2, "both books without a scope");
    assert_eq!(s.contacts_csv("CSV Scope", Some("sample"), Some(&book)).unwrap().1, 1);
    assert_eq!(s.contacts_csv("Alpha", Some("sample"), Some(&book)).unwrap().1, 0, "query and book both apply");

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
    let csv = quatrelle_model::vcard::csv::write(&[]);
    assert_eq!(quatrelle_model::vcard::csv::write_bounded(&[], csv.len()).as_deref(), Some(csv.as_str()));
    assert!(quatrelle_model::vcard::csv::write_bounded(&[], csv.len() - 1).is_none(), "one byte less refuses the same output");

    let mut s = sample_session("csv-export-bytes");
    let p = s.pim_mut("sample");
    let cards = quatrelle_model::vcard::csv::MAX_OUTPUT_BYTES / quatrelle_model::vcard::csv::MAX_FIELD_BYTES + 1;
    for n in 0..cards {
        p.cards.push(StoredCard {
            book: LOCAL.into(),
            card: Card {
                uid: format!("csv-bytes-{n}"),
                name: format!("CSV Huge {n}"),
                note: "x".repeat(quatrelle_model::vcard::csv::MAX_FIELD_BYTES),
                ..Default::default()
            },
            ..Default::default()
        });
    }
    let error = s.contacts_csv("CSV Huge", None, None).unwrap_err().to_string();
    assert!(error.contains("too big") && error.contains("16777216"), "{error}");
    done(s);
}

#[test]
fn export_refuses_to_silently_truncate_past_the_model_cap() {
    let mut s = sample_session("csv-export-cap");
    let p = s.pim_mut("sample");
    for n in 0..=quatrelle_model::vcard::csv::MAX_CARDS {
        p.cards.push(StoredCard {
            book: LOCAL.into(),
            card: Card { uid: format!("csv-cap-{n}"), name: format!("CSV Cap {n}"), ..Default::default() },
            ..Default::default()
        });
    }
    let error = s.contacts_csv("CSV Cap", None, None).unwrap_err().to_string();
    assert!(error.contains("50000"), "{error}");
    done(s);
}
