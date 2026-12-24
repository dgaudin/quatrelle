// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Webex's answers read when they mean harm: ids, names, dates, texts and files.

use quatrelle_model::pim::teams::{Attachment, NAME_CHARS, Sender};
use quatrelle_model::pim::webex::{MAX_WRITTEN, is_internal};

use super::*;
use crate::webex::chat::read::{member_of, message_of, page_of, person_of, space_of, within};

const NOW: i64 = 1_793_000_000_000;

/// An id that would be another address, or none, isn't one: the row is let go, not its page.
#[test]
fn an_id_that_isnt_one_is_let_go() {
    for bad in [json!("a/b"), json!(".."), json!("a?b"), json!(""), json!("a b"), json!("é"), json!("x".repeat(257)), json!(3), json!(null)] {
        assert_eq!(space_of(&json!({"id": bad, "title": "x"})), None, "{bad}");
        assert_eq!(message_of(&json!({"id": bad, "text": "x"})), None);
        assert_eq!(member_of(&json!({"personId": bad})), None);
        assert_eq!(person_of(&json!({"id": bad, "displayName": "x"}), "o"), None);
        let (page, proof) = page_of(&[json!({"id": bad}), message("ok", "karim", NOW, "Hello")], "R", NOW);
        assert_eq!((page.len(), proof.whole, proof.strict), (1, false, false));
        let m = message_of(&json!({"id": "M", "personId": bad, "parentId": bad, "mentionedPeople": [bad]})).unwrap();
        assert_eq!((m.sender, m.quoted, m.mentions), (Sender::Nobody, None, vec![]));
    }
    // Of another space than the one asked for.
    let (page, proof) = page_of(&[json!({"id": "M", "roomId": "OTHER"})], "R", NOW);
    assert_eq!((page, proof.whole), (vec![], false));
}

/// Titles, names and addresses are one line that reads as it is written.
#[test]
fn names_are_one_plain_line() {
    let odd = format!("Ro\u{202E}of\r\n\u{0}plan {}", "x".repeat(5_000));
    let s = space_of(&json!({"id": "R", "title": odd, "type": "group"})).unwrap();
    let m = member_of(&json!({"personId": "P", "personDisplayName": odd, "personEmail": odd})).unwrap();
    let p = person_of(&json!({"id": "P", "displayName": odd, "emails": [odd]}), "o").unwrap();
    for name in [s.title.as_deref().unwrap(), &m.name, &m.address, &p.name, &p.address] {
        assert!(name.starts_with("Roof plan x") && name.chars().count() <= NAME_CHARS, "{name}");
    }
    // Nothing says of which organisation they are: outside.
    assert!(!is_internal(&m, "o") && p.guest);
    let title = |t: &str| space_of(&json!({"id": "R", "title": t})).map(|s| (s.title, s.broken)).unwrap();
    assert_eq!(
        (title("\u{200B} "), title("eyJhbGciOiJkaXIi"), title("eyJ and more")),
        ((None, false), (None, true), (Some("eyJ and more".into()), false))
    );
}

/// The year 9999, a year before time, no date: a message takes the place its page gives it.
#[test]
fn a_date_that_cant_be_is_none() {
    let dated = |name: &str, at: &str| json!({"id": name, "text": "x", "created": at, "updated": "9999-12-31T23:59:59Z"});
    let items = [
        dated("a", "9999-12-31T23:59:59.999Z"),
        dated("b", &rfc3339(NOW - 5_000)),
        dated("c", "1969-01-01T00:00:00Z"),
        dated("d", "+275760-09-13T00:00:00Z"),
        json!({"id": "e", "text": "x"}),
        dated("f", &rfc3339(NOW - 9_000)),
    ];
    let (page, proof) = page_of(&items, "R", NOW);
    assert!(proof.whole && !proof.strict, "without its time, where it is proves nothing");
    let places: Vec<(&str, i64)> = page.iter().map(|m| (m.id.as_str(), NOW - m.created)).collect();
    assert_eq!(places, [("f", 9_000), ("b", 5_000), ("c", 5_000), ("d", 5_000), ("e", 5_000), ("a", 0)]);
    assert!(page.iter().all(|m| m.edited.is_none()));
    let s = |at: i64| within(space_of(&json!({"id": "R", "lastActivity": rfc3339(at)})).unwrap(), NOW).activity;
    assert_eq!((s(NOW + 3_600_000), s(NOW + 3_600_001), s(253_402_300_799_999)), (NOW + 3_600_000, 0, 0));
}

/// Five megabytes, and a message Webex couldn't open.
#[test]
fn a_text_is_cut_and_a_sealed_one_says_nothing() {
    let m = message_of(&json!({"id": "M", "text": "é".repeat(2_500_000)})).unwrap();
    assert!(m.body.plain().len() <= MAX_WRITTEN && !m.body.plain().is_empty());
    for v in [json!({"id": "M", "text": "Secret", "errors": {"text": {"code": "kms_failure"}}}), json!({"id": "M", "text": "eyJhbGciOiJkaXIi.x"})] {
        let m = message_of(&v).unwrap();
        assert!(m.unshowable && m.body.blocks.is_empty() && !m.replyable, "{v}");
    }
    assert!(!message_of(&json!({"id": "M", "text": "eyJ is how a token begins"})).unwrap().unshowable);
}

/// A file is known by its id when its address is one of Webex's files; the address is kept for what fetches
/// it to judge, and is never a link. Twenty at most; a card says so.
#[test]
fn files_are_ids_and_never_links() {
    let files =
        ["https://webexapis.com/v1/contents/Rk9P", "https://evil.example/v1/contents/../x", "javascript:alert(1)", "https://x.example/a\r\nb"];
    let m = message_of(&json!({"id": "M", "files": files, "attachments": [{"contentType": "x"}]})).unwrap();
    let all: Vec<(String, Option<String>)> = m
        .attachments
        .iter()
        .filter_map(|a| {
            if let Attachment::Shared { id, path, link: None, name, .. } = a {
                assert!(name.is_empty());
                Some((id.clone(), path.clone()))
            } else {
                None
            }
        })
        .collect();
    assert_eq!((all.len(), all[0].0.as_str(), all[0].1.as_deref()), (4, "Rk9P", Some(files[0])));
    assert!(all.iter().skip(1).all(|(id, _)| id.len() == 16) && all[3].1.is_none());
    assert_eq!(m.attachments.last(), Some(&Attachment::Card));
    let many: Vec<String> = (0..500).map(|n| format!("https://webexapis.com/v1/contents/F{n}")).collect();
    assert_eq!(message_of(&json!({"id": "M", "files": many})).unwrap().attachments.len(), 20);
}

/// Whom a message mentions is Webex's word, not its text's.
#[test]
fn a_mention_webex_doesnt_say_is_none() {
    let tag = |who: &str| format!("<p>Ask <spark-mention data-object-type=\"person\" data-object-id=\"{who}\">Ana Exemple</spark-mention></p>");
    let mentions = |v: Value| message_of(&v).unwrap().mentions.iter().map(|x| x.user_id.clone().unwrap()).collect::<Vec<_>>();
    let me = id("PEOPLE", "ana");
    assert_eq!(mentions(json!({"id": "M", "html": tag(&me)})), [""; 0]);
    assert_eq!(mentions(json!({"id": "M", "html": tag(&me), "mentionedPeople": [id("PEOPLE", "bruno")]})), [id("PEOPLE", "bruno")]);
    assert_eq!(mentions(json!({"id": "M", "html": tag(&me), "mentionedPeople": [me]})), [id("PEOPLE", "ana")]);
}

/// The seeds of the fuzz target, and shapes it wouldn't find soon.
#[test]
fn what_is_read_of_an_answer_holds() {
    let long: Vec<Value> = (0..3_000).map(|n| json!({"id": format!("M{n}"), "created": rfc3339(NOW - n * 7), "mentionedGroups": ["all"]})).collect();
    for v in [json!({"items": long}), json!({"items": [[], {}, 3, null, {"id": "R", "errors": []}]}), json!({"items": {"id": "R"}}), json!([])] {
        crate::webex::fuzz_webex_answers(v.to_string().as_bytes()).unwrap();
    }
}
