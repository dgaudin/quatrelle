// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A meeting's guests written from here keep those the server lists its own way: Exchange names a
//! colleague of the organisation by its own address (`EX`, without "@"), never read here, and a
//! list written from here took them off the meeting. A guest missing here is taken off only while
//! the server's copy is the one read; changed there since, one missing here may have been put in
//! there, and stays, which is said (adapted from upstream 9243904a).

use super::*;

/// Bob, a colleague, as Exchange names him inside the organisation.
pub(super) const BOB: &str = "/o=Example/ou=Exchange Administrative Group (FYDIBOHF23SPDLT)/cn=Recipients/cn=bob";

/// The meeting E1 on the server, the user its organizer, with these guests (name, address, kind).
pub(super) fn with_guests(server: &super::super::server::Server, guests: &[(&str, &str, &str)]) {
    let listed: String = guests
        .iter()
        .map(|(name, email, kind)| {
            format!("<t:Attendee><t:Mailbox><t:Name>{name}</t:Name><t:EmailAddress>{email}</t:EmailAddress><t:RoutingType>{kind}</t:RoutingType></t:Mailbox></t:Attendee>")
        })
        .collect();
    let more = parse(&format!(
        "<t:CalendarItem><t:Organizer><t:Mailbox><t:Name>Riley</t:Name><t:EmailAddress>{ME}</t:EmailAddress><t:RoutingType>SMTP</t:RoutingType>\
         </t:Mailbox></t:Organizer><t:RequiredAttendees>{listed}</t:RequiredAttendees></t:CalendarItem>"
    ));
    let mut data = server.data.lock().unwrap();
    if let Some((_, _, el)) = data.pim.iter_mut().find(|(i, _, _)| i == "E1") {
        el.kids.extend(more.kids[0].kids.clone());
    }
}

/// The addresses the server lists among the meeting's guests now.
pub(super) fn listed(server: &super::super::server::Server) -> Vec<String> {
    let data = server.data.lock().unwrap();
    let Some((_, _, el)) = data.pim.iter().find(|(i, _, _)| i == "E1") else { return Vec::new() };
    let guests = el.child("RequiredAttendees").map(|l| l.children("Attendee").collect::<Vec<_>>()).unwrap_or_default();
    guests.iter().filter_map(|a| a.find("EmailAddress")).map(|e| e.text.trim().to_string()).collect()
}

/// A guest put in here goes in beside Bob, whom the server names its own way: he stayed off the
/// meeting on the server as the list was written.
#[test]
fn a_colleague_exchange_names_its_own_way_stays_invited() {
    let (server, c, _) = calendar();
    with_guests(&server, &[("Ana", "ana@example.com", "SMTP"), ("Bob", BOB, "EX")]);
    let mut e = changed("E1", "test-1", vec![person("ana@example.com", "ACCEPTED"), person("carl@example.com", "NEEDS-ACTION")]);
    e.notify = false;
    let sync = crate::ews_pim::sync(&c, &Pim { events: vec![e], ..Default::default() }, 1_793_000_000).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    let now = listed(&server);
    assert!(now.iter().any(|g| g == BOB), "Bob stays: {now:?}");
    // As the server names him: written as an address of the internet's, Exchange refuses it.
    let data = server.data.lock().unwrap();
    let bob = data.pim.iter().find(|(i, _, _)| i == "E1").and_then(|(_, _, el)| {
        el.child("RequiredAttendees")?.children("Attendee").find(|a| a.find("EmailAddress").is_some_and(|x| x.text.trim() == BOB)).cloned()
    });
    assert_eq!(bob.and_then(|a| a.find("RoutingType").map(|r| r.text.trim().to_string())).as_deref(), Some("EX"));
    drop(data);
    assert!(now.iter().any(|g| g == "carl@example.com") && now.iter().any(|g| g == "ana@example.com"), "{now:?}");
}

/// Dan missing here, the server's copy as it was read: he's taken off. Changed on the server since
/// it was read (its change key isn't the one kept here), he may have been put in there: he stays,
/// and that's said.
#[test]
fn a_guest_missing_here_goes_only_from_the_copy_read() {
    for as_read in [true, false] {
        let (server, c, _) = calendar();
        with_guests(&server, &[("Ana", "ana@example.com", "SMTP"), ("Dan", "dan@example.com", "SMTP")]);
        let mut e = changed("E1", "test-1", vec![person("ana@example.com", "ACCEPTED")]);
        e.notify = false;
        if !as_read {
            e.etag = "ck-before".into();
        }
        let sync = crate::ews_pim::sync(&c, &Pim { events: vec![e], ..Default::default() }, 1_793_000_000).unwrap();
        let now = listed(&server);
        assert_eq!(now.iter().any(|g| g == "dan@example.com"), !as_read, "as read: {as_read}: {now:?}");
        assert_eq!(sync.errors.iter().any(|x| x.contains("changed on the server meanwhile")), !as_read, "{:?}", sync.errors);
    }
}

/// A meeting the server lists more guests of than are read here (500): those past them, never
/// shown here, stay as a guest taken off here goes.
#[test]
fn guests_past_those_read_stay() {
    let (server, c, _) = calendar();
    let all: Vec<String> = (0..502).map(|i| format!("guest{i}@example.com")).collect();
    let listed_there: Vec<(&str, &str, &str)> = all.iter().map(|g| ("", g.as_str(), "SMTP")).collect();
    with_guests(&server, &listed_there);
    // Read here: the first 500; the first of them taken off.
    let here = all.iter().take(500).skip(1).map(|g| person(g, "NEEDS-ACTION")).collect();
    let mut e = changed("E1", "test-1", here);
    e.notify = false;
    let sync = crate::ews_pim::sync(&c, &Pim { events: vec![e], ..Default::default() }, 1_793_000_000).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    let now = listed(&server);
    assert!(!now.iter().any(|g| g == "guest0@example.com"), "taken off");
    assert!(now.iter().any(|g| g == "guest500@example.com") && now.iter().any(|g| g == "guest501@example.com"), "{}", now.len());
    assert_eq!(now.len(), 501);
}
