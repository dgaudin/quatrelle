// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: who a contact group held when it was last shown. The same people are no news;
//! someone who came in, or whose address isn't the one shown, is; and what's kept of it is read
//! as anyone's file.

use super::*;
use crate::GroupNews;

const DOC: &str = "groups-seen.json";

fn group(id: &str) -> Addressee {
    Addressee { item_id: id.into(), ..Addressee::new("Team", "", AddresseeKind::ContactGroup) }
}

fn people(list: &[&str]) -> Vec<Addressee> {
    list.iter().map(|a| Addressee::new("", *a, AddresseeKind::Person)).collect()
}

fn added(news: Option<GroupNews>) -> Vec<String> {
    match news {
        Some(GroupNews::Added(who)) => who.into_iter().map(|m| if m.address.is_empty() { m.item_id } else { m.address }).collect(),
        other => panic!("{other:?}"),
    }
}

/// Never shown, then shown: only who came in since is news, never who left; one who left and
/// came back is. All of it known again after a restart.
#[test]
fn only_who_came_in_since_is_news() {
    let (mut s, id) = plain("group-seen");
    let (g, ana_bo) = (group("AAA1="), people(&["ana@studio.example", "bo@studio.example"]));
    assert_eq!(s.group_news(&id, &g, &ana_bo), Some(GroupNews::First));
    s.group_shown(&id, &g, &ana_bo);
    assert_eq!(s.group_news(&id, &g, &people(&["BO@studio.example", "ana@Studio.example"])), None, "the same, in any order and case");
    assert_eq!(s.group_news(&id, &g, &people(&["ana@studio.example"])), None, "one left");
    assert_eq!(added(s.group_news(&id, &g, &people(&["ana@studio.example", "bo@other.example"]))), ["bo@other.example"], "another address");
    assert_eq!(s.group_news(&id, &group("AAA2="), &ana_bo), Some(GroupNews::First), "another group");
    // A group that came inside it is someone new too.
    let mut nested = ana_bo.clone();
    nested.push(group("AAA2="));
    assert_eq!(added(s.group_news(&id, &g, &nested)), ["AAA2="]);
    // One without an address is sent nothing: no news.
    nested.pop();
    nested.push(Addressee::new("Bare", "", AddresseeKind::Person));
    assert_eq!(s.group_news(&id, &g, &nested), None);
    s.group_shown(&id, &g, &people(&["ana@studio.example"]));
    let store = Store::open(s.store.as_ref().unwrap().root()).unwrap();
    drop(s);
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    assert_eq!(added(s.group_news(&id, &g, &ana_bo)), ["bo@studio.example"], "gone, then back");
    // Its account gone, nothing of it stays.
    s.run("account.remove", &json!({"account": id})).unwrap();
    s.group_shown(&id, &g, &ana_bo);
    assert!(s.people.seen_groups.is_empty());
    done(s);
}

/// An address that only looks like the one shown isn't it: the Kelvin sign is a `k` in lower
/// case, and no one's address here.
#[test]
fn an_address_that_looks_the_same_is_news() {
    let (mut s, id) = plain("group-seen-look");
    let g = group("AAA1=");
    s.group_shown(&id, &g, &people(&["kate@studio.example"]));
    for trap in ["\u{212A}ate@studio.example", "kate@studio\u{2024}example", "kate@studio.example.evil.example"] {
        assert_eq!(added(s.group_news(&id, &g, &people(&[trap]))), [trap]);
    }
    done(s);
}

/// The file damaged, or too long, or full of what isn't one of its entries: the people are shown
/// again, and what's kept stays within its bounds.
#[test]
fn a_damaged_file_shows_the_people_again() {
    let (mut s, id) = plain("group-seen-file");
    let (g, ana) = (group("AAA1="), people(&["ana@studio.example"]));
    s.group_shown(&id, &g, &ana);
    let print = s.people.seen_groups[&id].clone();
    let doc = serde_json::to_value(&print).unwrap();
    let print = doc["groups"][0]["people"][0].as_str().unwrap().to_string();
    assert!(!doc.to_string().contains("ana"), "no address in it: {doc}");
    let many = json!({"groups": (0..5000).map(|i| json!({"id": format!("G{i}"), "people": [print]})).collect::<Vec<_>>()});
    let wide = json!({"groups": [{"id": "AAA1=", "people": vec![print.clone(); 30_000]}]});
    let odd = json!({"groups": [{"id": "AAA1=", "people": ["ana@studio.example", "x", 0]}]});
    let odd_ids = json!({"groups": [{"id": "a b<>", "people": [print]}, {"id": "AAA1=", "people": ["zz", print.replace('a', "g")]}]});
    let dir = s.store.as_ref().unwrap().clone();
    for (what, text) in [
        ("damaged", "{\"groups\": [".to_string()),
        ("many", many.to_string()),
        ("wide", wide.to_string()),
        ("odd", odd.to_string()),
        ("ids", odd_ids.to_string()),
        ("long", format!("{}{}", " ".repeat(3 << 20), doc)),
        ("other", "[]".to_string()),
    ] {
        dir.write_account_files(&id, &[(DOC.to_string(), text.into_bytes())]).unwrap();
        s.people.seen_groups.clear();
        let news = s.group_news(&id, &g, &ana);
        assert!(news.is_some(), "{what}: shown again");
        let kept = &s.people.seen_groups[&id];
        let v = serde_json::to_value(kept).unwrap();
        let groups = v["groups"].as_array().unwrap();
        assert!(groups.len() <= 200 && groups.iter().map(|g| g["people"].as_array().unwrap().len()).sum::<usize>() <= 20_000, "{what}");
        s.group_shown(&id, &g, &ana);
        assert_eq!(s.group_news(&id, &g, &ana), None, "{what}: known from then on");
    }
    // The bounds hold as groups are shown, the latest kept.
    for i in 0..250 {
        s.group_shown(&id, &group(&format!("G{i}")), &ana);
    }
    assert_eq!(s.group_news(&id, &group("G249"), &ana), None);
    assert_eq!(s.group_news(&id, &group("G10"), &ana), Some(GroupNews::First));
    done(s);
}

/// Shown in its window as it was made here, a group put on its Exchange server since is still
/// known there, by its new reference.
#[test]
fn a_group_shown_is_known_once_on_its_server() {
    let (mut s, id) = exchange("group-seen-exchange");
    let uid = s.run("group.create", &json!({"name": "New", "members": ["ana@contoso.example"]})).unwrap()["uid"].as_str().unwrap().to_string();
    s.group_shown_with(&uid, &["ana@contoso.example".into()]);
    let sent = StoredCard { href: "contact:G7".into(), etag: "k".into(), dirty: false, ..card(&s, &id, &uid).clone() };
    let mut sync = DavSync { carddav_home: Some("ews".into()), ..Default::default() };
    sync.card_stored(card(&s, &id, &uid), sent);
    s.apply_dav(&id, &sync);
    let who = s.kept_group(&uid).unwrap().who;
    assert_eq!(who.item_id, "G7");
    assert_eq!(s.group_news(&id, &who, &people(&["ana@contoso.example"])), None);
    assert_eq!(added(s.group_news(&id, &who, &people(&["ana@contoso.example", "bo@contoso.example"]))), ["bo@contoso.example"]);
    done(s);
}
