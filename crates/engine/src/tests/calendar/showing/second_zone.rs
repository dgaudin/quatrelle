// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the calendar's second time zone (File › Options › Calendar): what its clocks show
//! beside the hours here, on ordinary days and on those either zone's clocks change.

use super::*;
use crate::{ahead_on, time_in};
use quatrelle_model::dates::{Clock, days_from_civil};
use quatrelle_model::zone::Zone;

fn in_zone(id: &str) -> Clock {
    Clock::new(NOW, 3600).in_zone(Zone::named(id))
}

/// `HH:MM` in `zone` when the clocks of `here` show `hour` on the day given.
fn shows(here: &str, zone: &str, (y, m, d): (i64, u32, u32), hour: i64) -> Option<String> {
    let t = time_in(&in_zone(here), Zone::named(zone).unwrap(), days_from_civil(y, m, d), hour * 3600)?;
    Some(format!("{:02}:{:02}", t / 3600, t % 3600 / 60))
}

/// Half and quarter hours, a day ahead or behind, the south's summer.
#[test]
fn hours_are_those_of_the_instant() {
    let day = (2026, 1, 14);
    for (zone, want) in [
        ("Asia/Kolkata", "13:30"),
        ("Asia/Kathmandu", "13:45"),
        ("America/St_Johns", "04:30"),
        ("Australia/Eucla", "16:45"),
        ("Pacific/Auckland", "21:00"),
        ("Pacific/Honolulu", "22:00"),
        ("UTC", "08:00"),
    ] {
        assert_eq!(shows("Europe/Paris", zone, day, 9).as_deref(), Some(want), "{zone}");
    }
    assert_eq!(shows("Europe/Paris", "Pacific/Auckland", (2026, 7, 14), 9).as_deref(), Some("19:00"));
    assert_eq!(shows("Asia/Kolkata", "Europe/Paris", (2026, 7, 14), 9).as_deref(), Some("05:30"));
}

/// The days the clocks here change: the hour passed over has no time there, the rest go on from the
/// new offset; an hour shown twice is the first.
#[test]
fn hours_follow_the_clocks_here() {
    let spring = (2026, 3, 29);
    let read = |h| shows("Europe/Paris", "Asia/Tokyo", spring, h);
    assert_eq!((read(1).as_deref(), read(2), read(3).as_deref(), read(9).as_deref()), (Some("09:00"), None, Some("10:00"), Some("16:00")));
    let autumn = (2026, 10, 25);
    let read = |h| shows("Europe/Paris", "UTC", autumn, h).unwrap();
    assert_eq!([read(1), read(2), read(3), read(23)], ["23:00", "00:00", "02:00", "22:00"]);
}

/// The days the other zone's clocks change, and the weeks in between the two changes.
#[test]
fn hours_follow_the_clocks_there() {
    // New York goes back at 2 on 1 November 2026: 07:00 in Paris.
    let read = |d, h| shows("Europe/Paris", "America/New_York", d, h).unwrap();
    assert_eq!([read((2026, 11, 1), 6), read((2026, 11, 1), 7), read((2026, 11, 1), 8)], ["01:00", "01:00", "02:00"]);
    // Between the two (25 October to 1 November), an hour closer.
    let ny = Zone::named("America/New_York").unwrap();
    let ahead = |m, d| ahead_on(&in_zone("Europe/Paris"), ny, days_from_civil(2026, m, d));
    let h = |a: [i64; 3]| a.map(|s| s / 3600);
    assert_eq!([h(ahead(10, 24)), h(ahead(10, 28)), h(ahead(11, 4))], [[-6; 3], [-5; 3], [-6; 3]]);
    assert_eq!([h(ahead(10, 25)), h(ahead(11, 1))], [[-6, -5, -5], [-5, -6, -6]], "not the same all day");
    // Half an hour of summer time: Lord Howe.
    let howe = Zone::named("Australia/Lord_Howe").unwrap();
    let ahead = |m, d| ahead_on(&in_zone("UTC"), howe, days_from_civil(2026, m, d))[1];
    assert_eq!((ahead(1, 14), ahead(7, 14)), (11 * 3600, 10 * 3600 + 1800));
}

/// The command and the settings: a zone by any of its names; what isn't one is refused, or read as
/// none; a hostile name is one short line; switched off, it's kept.
#[test]
fn a_zone_is_chosen_named_and_kept() {
    let mut s = sample_session("second-zone");
    assert!(s.run("calendar.secondZone", &json!({"on": true})).is_err(), "none chosen yet");
    for bad in [json!({"zone": "Mars/Olympus"}), json!({"zone": ""}), json!({"zone": 9}), json!({"label": 3})] {
        assert!(s.run("calendar.secondZone", &bad).is_err(), "{bad}");
    }
    assert_eq!(s.prefs.defaults, Default::default());
    let out = s.run("calendar.secondZone", &json!({"zone": "India Standard Time"})).unwrap();
    assert_eq!(out, json!({"on": true, "zone": "Asia/Kolkata", "label": "Kolkata"}));
    let long = format!("Pune\n\u{202e}{}", "x".repeat(500));
    let label = s.run("calendar.secondZone", &json!({"label": long})).unwrap()["label"].as_str().unwrap().to_string();
    assert!(label.starts_with("Pune") && label.chars().count() <= crate::ZONE_LABEL_MAX, "{label:?}");
    assert!(!label.chars().any(|c| c.is_control() || c == '\u{202e}'), "{label:?}");
    s.run("calendar.secondZone", &json!({"on": false})).unwrap();
    let z = &s.prefs.defaults.second_zone;
    assert_eq!((z.shown(), z.zone.as_str()), (None, "Asia/Kolkata"));
    let (p, _) = crate::Prefs::from_saved(&serde_json::to_value(&s.prefs).unwrap()).unwrap();
    assert_eq!(p.defaults, s.prefs.defaults);
    for odd in [json!({"on": true, "zone": "nowhere"}), json!([1]), json!("Asia/Tokyo"), json!({"on": "yes", "zone": 1})] {
        let (p, unread) = crate::Prefs::from_saved(&json!({"defaults": {"secondZone": odd, "font": "Arial"}})).unwrap();
        assert!(unread.is_empty());
        assert_eq!((p.defaults.second_zone.shown(), p.defaults.font.as_deref()), (None, Some("Arial")), "{odd}");
    }
    // Hostile days and hours never panic.
    for (day, secs) in [(i64::MIN, 0), (i64::MAX, i64::MAX), (0, i64::MIN)] {
        let _ = (time_in(&s.clock, Zone::UTC, day, secs), ahead_on(&s.clock, Zone::UTC, day));
    }
    done(s);
}
