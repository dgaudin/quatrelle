// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the rooms and equipment of an account whose calendars are on a CalDAV server,
//! asked of that server as Exchange's are; what it gave kept as any server's answer is; equipment
//! invited without being the place; and the rooms the server books not mailed as well.

use quatrelle_model::scheduling::{MAX_ROOMS, ROOM_NAME_MAX};

use super::*;

const HOME: &str = "https://dav.example.org/cal/";
const CAL: &str = "https://dav.example.org/cal/work/";

/// A password account; its calendars found on the CalDAV server when `found`.
fn caldav_account(name: &str, found: bool) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "zoe@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let calendars = vec![CalendarInfo { id: CAL.into(), name: "Work".into(), ..Default::default() }];
    let home = found.then(|| HOME.to_string());
    s.apply_dav(&id, &DavSync { caldav_home: home, calendars: Some(calendars), checked: NOW, ..Default::default() });
    s.take_jobs();
    (s, id)
}

fn listed(r: &Value) -> Vec<(String, bool)> {
    r["rooms"].as_array().unwrap().iter().map(|x| (x["name"].as_str().unwrap_or("").to_string(), x["equipment"].as_bool().unwrap_or(false))).collect()
}

/// Its server is asked once its calendars are found (not before): what it gave is kept capped,
/// each room once, with an address that is one, a name short and on one line; equipment says so.
#[test]
fn a_caldav_account_asks_its_server_for_rooms() {
    let (mut s, id) = caldav_account("rooms-caldav-none", false);
    let r = s.run("calendar.rooms", &json!({"account": id})).unwrap();
    assert_eq!((r["state"].as_str(), r["fromCalendar"].as_bool()), (Some("ready"), Some(true)));
    assert!(s.take_jobs().is_empty(), "no calendar server found: nothing asked");

    let (mut s, id) = caldav_account("rooms-caldav", true);
    assert_eq!(s.run("calendar.rooms", &json!({"account": id})).unwrap()["state"], "loading");
    assert!(matches!(s.take_jobs().as_slice(), [Job::GetRooms { account }] if *account == id));
    let mut rooms = vec![
        Room { email: "Harbour@Example.com".into(), name: "Harbour room".into(), ..Default::default() },
        Room { email: "beamer@example.com".into(), name: "Beamer".into(), equipment: true, ..Default::default() },
        Room { email: "harbour@example.com".into(), name: "Again".into(), ..Default::default() },
        Room { email: "not an address".into(), name: "Junk".into(), ..Default::default() },
        Room { email: "big@example.com".into(), name: "Big\nroom ".repeat(50_000), ..Default::default() },
    ];
    rooms.extend((0..5000).map(|n| Room { email: format!("r{n}@example.org"), name: format!("R{n}"), ..Default::default() }));
    s.apply(Event::Rooms { account: id.clone(), lists: Vec::new(), rooms, error: None });
    let r = s.run("calendar.rooms", &json!({"account": id})).unwrap();
    assert_eq!((r["state"].as_str(), r["fromCalendar"].as_bool()), (Some("ready"), Some(false)));
    let got = listed(&r);
    assert!(got.len() <= MAX_ROOMS, "{}", got.len());
    assert_eq!(got[..2], [("Harbour room".to_string(), false), ("Beamer".to_string(), true)]);
    assert!(got[2].0.chars().count() <= ROOM_NAME_MAX && !got[2].0.contains('\n'));
    assert!(!got.iter().any(|(n, _)| n == "Junk" || n == "Again"));
    assert_eq!(r["rooms"][0]["email"], "harbour@example.com");
    assert!(s.is_equipment(Some(&id), "Beamer@example.com") && !s.is_equipment(Some(&id), "harbour@example.com"));
    // A refusal leaves the room set the server gave as it was: rooms stay rooms.
    s.run("calendar.rooms", &json!({"account": id, "refresh": true})).unwrap();
    s.take_jobs();
    s.apply(Event::Rooms { account: id.clone(), lists: Vec::new(), rooms: Vec::new(), error: Some("refused".into()) });
    assert!(s.room_name(&id, "harbour@example.com").is_some() && s.is_equipment(Some(&id), "beamer@example.com"));
    // With nothing known, the refusal is said, on one line and short.
    let (mut s, id) = caldav_account("rooms-caldav-refused", true);
    s.run("calendar.rooms", &json!({"account": id})).unwrap();
    s.apply(Event::Rooms { account: id.clone(), lists: Vec::new(), rooms: Vec::new(), error: Some("refused\nby the server ".repeat(100)) });
    let r = s.run("calendar.rooms", &json!({"account": id})).unwrap();
    let said = r["error"].as_str().unwrap_or_default();
    assert!(r["state"] == "failed" && said.starts_with("refused by the server") && !said.contains('\n') && said.chars().count() <= 300, "{r}");
}

/// A room picked is invited as a `ROOM` and is the place; equipment the server listed is a
/// `RESOURCE` and no place. Mailing the invitations, the rooms and equipment the CalDAV server
/// books itself are left out; a room it didn't list is mailed as before.
#[test]
fn equipment_is_no_place_and_the_servers_rooms_are_not_mailed() {
    let (mut s, id) = caldav_account("rooms-caldav-invite", true);
    s.run("calendar.rooms", &json!({"account": id})).unwrap();
    s.take_jobs();
    let rooms = vec![
        Room { email: "harbour@example.com".into(), name: "Harbour room".into(), ..Default::default() },
        Room { email: "beamer@example.com".into(), name: "Beamer".into(), equipment: true, ..Default::default() },
    ];
    s.apply(Event::Rooms { account: id.clone(), lists: Vec::new(), rooms, error: None });
    let made = s
        .run(
            "event.create",
            &json!({
                "account": id, "calendar": CAL, "summary": "Planning", "start": "2026-10-16T14:00",
                "attendees": "Ann <ann@example.com>",
                "rooms": "Harbour room <harbour@example.com>, Beamer <beamer@example.com>, Loft <loft@example.org>",
            }),
        )
        .unwrap();
    let uid = made["uid"].as_str().unwrap().to_string();
    let e = s.find_event(&uid).unwrap().1.event.clone();
    assert_eq!(e.location, "Harbour room; Loft", "equipment is no place");
    let kinds: Vec<(&str, &str)> = e.attendees.iter().filter(|a| a.is_resource()).map(|a| (a.email.as_str(), a.cutype.as_str())).collect();
    assert_eq!(kinds, [("harbour@example.com", "ROOM"), ("beamer@example.com", "RESOURCE"), ("loft@example.org", "ROOM")]);
    let ics = quatrelle_model::ical::write(std::slice::from_ref(&e), None, NOW);
    assert!(ics.contains("CUTYPE=RESOURCE") && ics.contains("CUTYPE=ROOM"), "{ics}");
    let sent: Vec<String> = s
        .take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::Send { recipients, .. } => Some(recipients),
            _ => None,
        })
        .flatten()
        .collect();
    assert!(sent.iter().any(|r| r == "ann@example.com") && sent.iter().any(|r| r == "loft@example.org"), "{sent:?}");
    assert!(!sent.iter().any(|r| r == "harbour@example.com" || r == "beamer@example.com"), "booked by the server: {sent:?}");
}
