// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The work hours document an Exchange mailbox keeps (MS-OXOCFG), as hostile XML: read only
//! within its caps (one period that can be worked, a zone that can place it), changed in place
//! only into a document that reads back as written, and one made again for what was read
//! reading back the same.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::pim::work_hours::{WorkPeriod, WorkZone};
use quatrelle_net::work_time::{from_xml, new_xml, with_work};

/// A period that can be worked, from four bytes of the input.
fn period(b: &[u8]) -> WorkPeriod {
    let at = |i: usize| u16::from(b.get(i).copied().unwrap_or(0));
    let start = (at(1) * 6) % (24 * 60);
    WorkPeriod { days: (b.first().copied().unwrap_or(1) & 0b111_1111).max(1), start, end: (start + 1 + at(2) * 6).min(24 * 60) }
}

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let p = period(data);
    if let Some(h) = from_xml(&text) {
        assert_eq!(h.periods.len(), 1, "{h:?}");
        assert!(h.periods.iter().all(|q| q.days & 0b111_1111 != 0 && q.start < q.end && q.end <= 24 * 60), "{h:?}");
        assert!(h.zone.name.as_deref().is_none_or(|n| n.chars().count() <= 100), "{h:?}");
        // Made again for what was read: read back the same.
        let again = new_xml(h.periods[0], &h.zone);
        assert_eq!(from_xml(&again).map(|g| g.periods), Some(h.periods.clone()), "{again}");
        // Changed in place: only into one that reads back as written, in the zone it had.
        if let Some(changed) = with_work(&text, p) {
            let back = from_xml(&changed).expect("a changed document reads back");
            assert_eq!((back.periods, back.zone), (vec![p], h.zone));
        }
    } else {
        assert_eq!(with_work(&text, p), None);
    }
    // A document made for any zone, whatever its numbers, is never a panic; one for a zone
    // that can place hours reads back as written.
    let zone = WorkZone { bias: i32::from(data.get(3).copied().unwrap_or(0)) * 13 - 1440, ..WorkZone::default() };
    let made = new_xml(p, &zone);
    assert_eq!(from_xml(&made).map(|h| h.periods), Some(vec![p]), "{made}");
});
