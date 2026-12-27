// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the account, and its calendar or address book, that what a file holds goes to.

use quatrelle_model::pim::{BookInfo, CalendarInfo, LOCAL};

use super::*;

const CSV: &str = "First Name,Last Name,E-mail Address\r\nZoë,Łukasz,zoe.lukasz@example.com\r\n";
const ICS: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:harvest@example.com\r\nDTSTAMP:20260501T080000Z\r\nDTSTART:20260601T080000Z\r\nDTEND:20260601T090000Z\r\nSUMMARY:Harvest day\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

/// The sample account, the one on screen, and a second with two address books and two calendars of
/// its own, and one of each it can only read.
fn two_accounts(tag: &str) -> (Session, String) {
    let mut s = sample_session(tag);
    let config = quatrelle_model::AccountConfig { email: "riley@home.example".into(), ..Default::default() };
    let id = s.add_account(config, None).unwrap();
    s.take_jobs();
    let p = s.pim_mut(&id);
    for (book, name, read_only) in [("club", "Club", false), ("theirs", "Theirs", true)] {
        p.books.push(BookInfo { id: book.into(), name: name.into(), read_only, ..Default::default() });
        p.calendars.push(CalendarInfo { id: book.into(), name: name.into(), read_only, ..Default::default() });
    }
    (s, id)
}

fn with(path: &std::path::Path, account: &str, place: Option<&str>) -> Value {
    let mut v = json!({"path": path.display().to_string(), "account": account});
    if let Some(place) = place {
        v["place"] = json!(place);
    }
    v
}

#[test]
fn a_contacts_file_goes_to_the_account_and_the_book_named() {
    let (mut s, home) = two_accounts("into-book");
    let scratch = TempFolder::new("into-book");
    for (name, data) in
        [("p.csv", CSV), ("p.vcf", "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:u1\r\nFN:Bo Lind\r\nEMAIL:bo.lind@example.com\r\nEND:VCARD\r\n")]
    {
        let path = scratch.put(name, data.as_bytes());
        let first = s.run("file.open", &json!({"path": path.display().to_string()})).unwrap();
        assert_eq!((first["accountId"].as_str(), first["count"].as_u64()), (Some("sample"), Some(1)), "{first}: the account on screen, else");
        let held = s.run("file.open", &with(&path, &home, Some("club"))).unwrap();
        assert_eq!((held["accountId"].as_str(), held["place"].as_str(), held["into"].as_str()), (Some(home.as_str()), Some("club"), Some("Club")));
        assert_eq!(held["account"], "riley@home.example");
        let before = s.pim_mut("sample").cards.len();
        s.run("file.add", &with(&path, &home, Some("club"))).unwrap();
        assert_eq!(s.pim_mut("sample").cards.len(), before, "{name}: nobody in the other account");
        assert_eq!(s.pim_mut(&home).cards.last().map(|c| c.book.clone()).as_deref(), Some("club"), "{name}");
        // Already there in that account alone.
        let again = s.run("file.open", &with(&path, &home, None)).unwrap();
        assert_eq!((again["place"].as_str(), again["count"].as_u64(), again["already"].as_u64()), (Some(LOCAL), Some(0), Some(1)), "{again}");
        assert_eq!(s.run("file.open", &with(&path, "sample", None)).unwrap()["count"], 1, "{name}");
    }
    done(s);
}

#[test]
fn a_calendar_file_goes_to_the_calendar_named() {
    let (mut s, home) = two_accounts("into-calendar");
    let scratch = TempFolder::new("into-calendar");
    let path = scratch.put("h.ics", ICS.as_bytes());
    let held = s.run("file.open", &with(&path, &home, Some("club"))).unwrap();
    assert_eq!((held["count"].as_u64(), held["place"].as_str()), (Some(1), Some("club")), "{held}");
    s.run("file.add", &with(&path, &home, Some("club"))).unwrap();
    assert_eq!(s.pim_mut(&home).events.last().map(|e| e.calendar.clone()).as_deref(), Some("club"));
    assert!(!s.pim_mut("sample").events.iter().any(|e| e.event.summary == "Harvest day"));
    done(s);
}

/// One that can only be read, that isn't there, or another account's: refused, never the account's
/// own instead.
#[test]
fn a_place_that_cant_be_written_is_refused_and_nothing_is_added() {
    let (mut s, home) = two_accounts("into-refused");
    let scratch = TempFolder::new("into-refused");
    let files = [scratch.put("p.csv", CSV.as_bytes()), scratch.put("h.ics", ICS.as_bytes())];
    let counts = |s: &mut Session| (s.pim_mut("sample").cards.len(), s.pim_mut("sample").events.len());
    let before = counts(&mut s);
    for path in &files {
        for (account, place) in [(home.as_str(), Some("theirs")), (home.as_str(), Some("nowhere")), ("sample", Some("club")), ("nobody", None)] {
            for command in ["file.open", "file.add"] {
                let r = s.run(command, &with(path, account, place));
                assert!(matches!(r, Err(CmdError::Params(_))), "{command} {account} {place:?}: {r:?}");
            }
        }
        for bad in [json!({"path": path.display().to_string(), "place": "club"}), json!({"path": path.display().to_string(), "account": 7})] {
            assert!(matches!(s.run("file.add", &bad), Err(CmdError::Params(_))), "{bad}");
        }
    }
    assert_eq!(counts(&mut s), before);
    assert!(s.pim_mut(&home).cards.is_empty() && s.pim_mut(&home).events.is_empty());
    done(s);
}

/// Someone of one account brought in to another has an identifier of their own there: deleting them
/// there leaves the first alone, whichever is found first. The file read again finds them.
#[test]
fn someone_in_two_accounts_is_two_people() {
    let (mut s, home) = two_accounts("into-twice");
    let scratch = TempFolder::new("into-twice");
    let zoe = "BEGIN:VCARD\r\nVERSION:4.0\r\nUID:urn:uuid:zoe-1\r\nFN:Zoe Lind\r\nEMAIL:zoe.lind@example.com\r\nEND:VCARD\r\n";
    let path = scratch.put("p.vcf", zoe.as_bytes());
    s.run("file.add", &with(&path, "sample", None)).unwrap();
    s.run("file.add", &with(&path, &home, Some("club"))).unwrap();
    let uid_in = |s: &mut Session, account: &str| -> Vec<String> {
        s.pim_mut(account).cards.iter().filter(|c| c.card.name == "Zoe Lind").map(|c| c.card.uid.clone()).collect()
    };
    let (first, second) = (uid_in(&mut s, "sample"), uid_in(&mut s, &home));
    assert_eq!((first.len(), second.len()), (1, 1));
    assert_ne!(first, second);
    for account in ["sample", &home] {
        let again = s.run("file.open", &with(&path, account, None)).unwrap();
        assert_eq!((again["count"].as_u64(), again["already"].as_u64()), (Some(0), Some(1)), "{account}: {again}");
    }
    // A third account has its own too.
    let third = s.add_account(quatrelle_model::AccountConfig { email: "riley@club.example".into(), ..Default::default() }, None).unwrap();
    s.run("file.add", &with(&path, &third, None)).unwrap();
    let all: std::collections::HashSet<String> = [&first, &second, &uid_in(&mut s, &third)].into_iter().flatten().cloned().collect();
    assert_eq!(all.len(), 3, "{all:?}");
    s.run("contact.delete", &json!({"uid": second[0]})).unwrap();
    assert_eq!((uid_in(&mut s, "sample"), uid_in(&mut s, &home).len(), uid_in(&mut s, &third).len()), (first, 0, 1));
    done(s);
}

/// A file written from the second account, brought in to the first, or everyone's to either: they're
/// known there, whichever account's identifier it has.
#[test]
fn someone_written_from_one_account_is_known_in_the_other() {
    let (mut s, home) = two_accounts("into-back");
    let scratch = TempFolder::new("into-back");
    let zoe = "BEGIN:VCARD\r\nVERSION:4.0\r\nUID:zoe-1\r\nFN:Zoe Lind\r\nEMAIL:zoe.lind@example.com\r\nEND:VCARD\r\n";
    let path = scratch.put("p.vcf", zoe.as_bytes());
    for account in ["sample", home.as_str()] {
        s.run("file.add", &with(&path, account, None)).unwrap();
    }
    let second = s.pim_mut(&home).cards[0].card.uid.clone();
    let back = scratch.put("back.vcf", zoe.replace("zoe-1", &second).as_bytes());
    for account in ["sample", home.as_str()] {
        let held = s.run("file.open", &with(&back, account, None)).unwrap();
        assert_eq!((held["count"].as_u64(), held["already"].as_u64()), (Some(0), Some(1)), "{account}: {held}");
    }
    // To a third account it goes under one identifier more, not one over another.
    let third = s.add_account(quatrelle_model::AccountConfig { email: "riley@club.example".into(), ..Default::default() }, None).unwrap();
    s.run("file.add", &with(&back, &third, None)).unwrap();
    assert_eq!((second.as_str(), s.pim_mut(&third).cards[0].card.uid.as_str()), ("zoe-1-quatrelle-2", "zoe-1-quatrelle-3"));
    done(s);
}

/// A group of the file that names its people by their cards has them still, in the second account
/// too, whether they come with it or came before.
#[test]
fn a_group_follows_its_people_into_a_second_account() {
    let (mut s, home) = two_accounts("into-group");
    let scratch = TempFolder::new("into-group");
    let one = |uid: &str, name: &str| {
        let email = name.to_lowercase().replace(' ', ".");
        format!("BEGIN:VCARD\r\nVERSION:4.0\r\nUID:urn:uuid:{uid}\r\nFN:{name}\r\nEMAIL:{email}@example.com\r\nEND:VCARD\r\n")
    };
    let group = "BEGIN:VCARD\r\nVERSION:4.0\r\nUID:urn:uuid:g-1\r\nKIND:group\r\nFN:Choir\r\nMEMBER:urn:uuid:ZOE-1\r\nMEMBER:urn:uuid:bo-1\r\nMEMBER:mailto:ana@example.com\r\nEND:VCARD\r\n";
    let before = scratch.put("before.vcf", one("bo-1", "Bo Lind").as_bytes());
    let path = scratch.put("p.vcf", format!("{}{}{group}", one("zoe-1", "Zoe Lind"), one("bo-1", "Bo Lind")).as_bytes());
    for account in ["sample", home.as_str()] {
        s.run("file.add", &with(&before, account, None)).unwrap();
        s.run("file.add", &with(&path, account, None)).unwrap();
        let uid = s.pim_mut(account).cards.iter().find(|c| c.card.name == "Choir").map(|c| c.card.uid.clone()).unwrap();
        let mut people: Vec<String> = s.group_people(&uid).unwrap().rows.into_iter().map(|r| r.address).collect();
        people.sort();
        assert_eq!(people, ["ana@example.com", "bo.lind@example.com", "zoe.lind@example.com"], "{account}");
    }
    done(s);
}
