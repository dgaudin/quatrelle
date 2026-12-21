// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A meeting refused on a CalDAV server for having changed there (412) while an answer crossed
//! it, merged as a sync merges it (`dav::merge_crossing`): the user's copy and the server's, read
//! again, as hostile calendars. The first byte says whether the user signs in with a second
//! address of theirs and which answer of theirs waits to go; then the user's copy, a form feed,
//! the server's copy. Merged,
//! it's that meeting only, its guests within their cap; no answer the server has from someone
//! else is put back to an older one; and nothing changed here (title, place, notes, times,
//! repeats) is lost. Never a panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::ical::{self, CalEvent};
use quatrelle_model::pim::{Notice, Pim, StoredEvent};
use quatrelle_model::zone::Zone;
use quatrelle_net::dav::{Me, merge_crossing};

const ME: &str = "me@example.com";

/// An answer that says nothing yet.
fn unanswered(partstat: &str) -> bool {
    let p = partstat.trim();
    p.is_empty() || p.eq_ignore_ascii_case("NEEDS-ACTION")
}

fuzz_target!(|data: &[u8]| {
    let Some((&flags, rest)) = data.split_first() else { return };
    let text = String::from_utf8_lossy(rest);
    let (ours, theirs) = text.split_once('\x0c').unwrap_or((&text, ""));
    let ours: Vec<CalEvent> = ical::parse_in(ours, Zone::UTC).events;
    let theirs: Vec<CalEvent> = ical::parse_in(theirs, Zone::UTC).events;
    let me = Me { email: ME, username: if flags & 1 == 0 { "" } else { "me@contoso.example" } };
    let parts: Vec<StoredEvent> = ours
        .iter()
        .map(|e| StoredEvent { calendar: "c".into(), href: "h".into(), etag: "e".into(), event: e.clone(), dirty: true, ..Default::default() })
        .collect();
    let refs: Vec<&StoredEvent> = parts.iter().collect();
    let mut pim = Pim::default();
    let answer = ["", "ACCEPTED", "TENTATIVE", "DECLINED"][usize::from((flags >> 1) & 3)];
    if let Some(first) = ours.first().filter(|_| !answer.is_empty()) {
        pim.notices.push(Notice {
            uid: first.uid.clone(),
            method: "REPLY".into(),
            answer: answer.into(),
            event: first.clone(),
            ..Default::default()
        });
    }
    let Some(merged) = merge_crossing(me, &pim, &refs, &theirs) else { return };
    let master = refs.iter().find(|p| p.event.recurrence_id.is_none()).or_else(|| refs.first()).expect("a part");
    let uid = ical::stored_uid(&master.event.uid);
    // One event for each of the server's, in its order.
    assert_eq!(merged.len(), theirs.len());
    for (m, t) in merged.iter().zip(&theirs) {
        // That meeting only, its guests within their cap.
        assert_eq!(ical::stored_uid(&m.uid), uid, "another meeting");
        assert_eq!(m.recurrence_id, t.recurrence_id);
        assert!(m.attendees.len() <= 500, "{} guests", m.attendees.len());
        // Someone else's answer the server has stays as the server has it.
        assert!(m.attendees.len() >= t.attendees.len());
        for (a, x) in m.attendees.iter().zip(&t.attendees) {
            if !me.is(&x.email) && !unanswered(&x.partstat) {
                assert!(a.partstat.trim().eq_ignore_ascii_case(x.partstat.trim()), "{} answered {}, made {}", x.email, x.partstat, a.partstat);
            }
        }
    }
    // Nothing changed here is lost.
    for p in &refs {
        let m = merged.iter().find(|m| m.recurrence_id == p.event.recurrence_id).expect("each part merged");
        let what = |e: &CalEvent| {
            (
                e.summary.trim().to_string(),
                e.location.trim().to_string(),
                e.description.trim_end().to_string(),
                e.start,
                e.end,
                e.all_day,
                e.rrule.clone(),
            )
        };
        assert_eq!(what(m), what(&p.event), "a change made here lost");
    }
});
