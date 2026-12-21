// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The work hours document an Exchange mailbox keeps (MS-OXOCFG), as hostile XML: read only
//! within its caps (one period that can be worked, a zone that can place it), changed in place
//! only into a document that reads back as written (in the zone it had, or in another one given),
//! and one made again for what was read reading back the same. And a Microsoft 365 mailbox's (Graph's `workingHours`), as hostile
//! JSON: read within the same caps, written back in the zone it gave, reading back the same; its
//! zone (by name, or one of the user's own with its changes of clocks) given back to Graph as
//! Quatrelle writes one, placing hours the same.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::pim::work_hours::{WorkHours, WorkPeriod, WorkZone};
use quatrelle_model::zone::Zone;
use quatrelle_net::work_time::{from_graph, from_xml, graph_hours, graph_zone, graph_zone_value, new_xml, with_work, with_work_in};

/// What any reader keeps: one period that can be worked, a zone's name within its cap.
fn kept(h: &WorkHours) {
    assert_eq!(h.periods.len(), 1, "{h:?}");
    assert!(h.periods.iter().all(|q| q.days & 0b111_1111 != 0 && q.start < q.end && q.end <= 24 * 60), "{h:?}");
    assert!(h.zone.name.as_deref().is_none_or(|n| n.chars().count() <= 100), "{h:?}");
}

/// A period that can be worked, from four bytes of the input.
fn period(b: &[u8]) -> WorkPeriod {
    let at = |i: usize| u16::from(b.get(i).copied().unwrap_or(0));
    let start = (at(1) * 6) % (24 * 60);
    WorkPeriod { days: (b.first().copied().unwrap_or(1) & 0b111_1111).max(1), start, end: (start + 1 + at(2) * 6).min(24 * 60) }
}

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let p = period(data);
    // A zone of the input's choosing, by its bias alone (whatever its numbers); and one with its
    // name and changes of clocks.
    let zone = WorkZone { bias: i32::from(data.get(3).copied().unwrap_or(0)) * 13 - 1440, ..WorkZone::default() };
    let sydney = Zone::named("Australia/Sydney").map(|z| WorkZone::of_zone(&z, 2026)).unwrap_or_default();
    if let Some(h) = from_xml(&text) {
        kept(&h);
        // Made again for what was read: read back the same.
        let again = new_xml(h.periods[0], &h.zone);
        assert_eq!(from_xml(&again).map(|g| g.periods), Some(h.periods.clone()), "{again}");
        // Changed in place: only into one that reads back as written, in the zone it had.
        if let Some(changed) = with_work(&text, p) {
            let back = from_xml(&changed).expect("a changed document reads back");
            assert_eq!((back.periods, back.zone), (vec![p], h.zone.clone()));
        }
        // Changed in place into another zone: only into one that reads back as written, in it.
        for other in [&zone, &sydney] {
            if let Some(changed) = with_work_in(&text, p, other) {
                let back = from_xml(&changed).expect("a document changed into another zone reads back");
                assert_eq!((&back.periods, &back.zone), (&vec![p], other), "{changed}");
            }
        }
    } else {
        assert_eq!(with_work(&text, p), None);
        assert_eq!(with_work_in(&text, p, &sydney), None);
    }
    // A document made for any zone, whatever its numbers, is never a panic; one for a zone
    // that can place hours reads back as written.
    let made = new_xml(p, &zone);
    assert_eq!(from_xml(&made).map(|h| h.periods), Some(vec![p]), "{made}");
    // Graph's, as JSON: written back for what was read, in the zone it gave, read back the same;
    // written over with any period, read back as that period.
    let json = serde_json::from_slice::<serde_json::Value>(data).ok();
    if let Some((h, v)) = json.as_ref().and_then(|v| Some((from_graph(v)?, v))) {
        kept(&h);
        let zone = v.get("timeZone").cloned().unwrap_or_default();
        let written = graph_hours(h.periods[0], zone.clone());
        assert_eq!(from_graph(&written).as_ref(), Some(&h), "{written}");
        let over = graph_hours(p, zone);
        assert_eq!(from_graph(&over).map(|g| g.periods), Some(vec![p]), "{over}");
        // Its zone as Quatrelle gives one to Graph: read back, it places hours the same, at an
        // instant of the input's choosing (to 2100) as in summer and winter.
        let given = graph_zone_value(&h.zone);
        let back = graph_zone(&given);
        let t = data.iter().take(8).fold(0i64, |a, &b| a.wrapping_mul(256).wrapping_add(i64::from(b))).rem_euclid(4_102_444_800);
        for at in [t, 1_782_864_000, 1_767_225_600] {
            assert_eq!(back.as_ref().map(|z| z.offset_at(at)), Some(h.zone.offset_at(at)), "{given} at {at}");
        }
    }
});
