// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a distribution group opened as a colleague's calendar (issue #320). The server
//! finds it's a group's (it has no calendar: "No mailbox with such guid"): its people's calendars
//! are opened instead, read on their own; the group's own address is open no more, and nothing is
//! said to have been refused.

use quatrelle_model::pim::{DavSync, FoundGroup};

use super::*;

fn exchange(name: &str) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s
        .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    (s, id)
}

fn found(address: &str, name: &str, people: &[&str]) -> FoundGroup {
    FoundGroup { address: address.into(), name: name.into(), people: people.iter().map(ToString::to_string).collect() }
}

#[test]
fn a_group_opened_as_a_calendar_opens_its_peoples() {
    let (mut s, id) = exchange("cal-group-found");
    s.run("calendar.openShared", &json!({"email": "post@contoso.example"})).unwrap();
    s.take_jobs();
    let people = ["Ana@contoso.example", "ben@contoso.example", "zoe@contoso.example", "not an address", "ana@contoso.example"];
    let sync = DavSync {
        partial: true,
        calendars: Some(Vec::new()),
        groups: vec![found("post@contoso.example", "Post production", &people)],
        ..Default::default()
    };
    let said = s.notices.len();
    s.apply_dav(&id, &sync);
    let p = &s.pim[&id];
    assert_eq!(p.shared, ["ana@contoso.example", "ben@contoso.example"], "its people open, once; the user and a non-address left out");
    assert_eq!(s.notices.len(), said, "nothing refused");
    let (ana, ben) =
        (quatrelle_model::pim::shared_calendar_id("ana@contoso.example"), quatrelle_model::pim::shared_calendar_id("ben@contoso.example"));
    let jobs = s.take_jobs();
    assert!(
        jobs.iter().any(|j| matches!(j, Job::SyncCalendars { calendars, .. } if *calendars == [ana.clone(), ben.clone()])),
        "their calendars are read at once, on their own: {jobs:?}"
    );

    // Closed meanwhile: nothing opens in its place.
    let before = s.pim[&id].shared.clone();
    s.apply_dav(&id, &DavSync { partial: true, groups: vec![found("gone@contoso.example", "", &["eve@contoso.example"])], ..Default::default() });
    assert_eq!(s.pim[&id].shared, before, "a group no longer open opens no one");

    // A group with no one in it, and one too big: said.
    s.run("calendar.openShared", &json!({"email": "empty@contoso.example"})).unwrap();
    s.apply_dav(&id, &DavSync { partial: true, groups: vec![found("empty@contoso.example", "Empty", &[])], ..Default::default() });
    assert!(s.notices.last().is_some_and(|n| n.text.contains("Empty") && n.text.contains("no one")), "{:?}", s.notices.last());
    assert!(!s.pim[&id].shared.contains(&"empty@contoso.example".to_string()));
    s.run("calendar.openShared", &json!({"email": "big@contoso.example"})).unwrap();
    let many: Vec<String> = (0..80).map(|i| format!("p{i}@contoso.example")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    s.apply_dav(&id, &DavSync { partial: true, groups: vec![found("big@contoso.example", "Big", &many)], ..Default::default() });
    assert_eq!(s.pim[&id].shared.len(), 50, "as many as can be open");
    assert!(s.notices.last().is_some_and(|n| n.text.contains("Big") && n.text.contains("80")), "{:?}", s.notices.last());
}
