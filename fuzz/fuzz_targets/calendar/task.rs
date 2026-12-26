// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A task of a CalDAV server's (`VTODO`, RFC 5545) as hostile text: read within its caps, changed
//! in place (only what changed, every line Quatrelle doesn't know kept), and read back with what
//! was written; how it repeats, followed from one occurrence to the next, always further and never
//! without end.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::dates::Clock;
use quatrelle_model::ical::{patch_task, read_task, task_uid_in};
use quatrelle_model::pim::tasks::{CH_ALL, CH_SUBJECT, TaskStatus};
use quatrelle_model::zone::Zone;

const NOW: i64 = 1_792_000_000;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let zone = Zone::default();
    let _ = task_uid_in(&text);
    let Some(read) = read_task(&text, zone) else { return };
    let t = &read.task;
    assert!(t.categories.len() <= 20 && t.percent <= 100 && t.uid.len() <= 4_000);
    assert!(t.due_time.is_none_or(|m| m < 24 * 60));

    // Its subject alone: the rest reads as it did, and an unknown line is still there.
    let mut renamed = t.clone();
    renamed.subject = "Renamed".into();
    if let Some(out) = patch_task(&text, &renamed, CH_SUBJECT, NOW, zone) {
        let back = read_task(&out, zone).expect("read back").task;
        assert_eq!(back.subject, "Renamed");
        assert_eq!((back.uid, back.due, back.due_time, back.start), (t.uid.clone(), t.due, t.due_time, t.start));
        assert_eq!((back.rrule, back.after_done, back.parent), (t.rrule.clone(), t.after_done, t.parent.clone()));
        let kept = |s: &str| s.replace('\r', "").replace("\n ", "").replace("\n\t", "").lines().filter(|l| l.trim_start().starts_with("X-KEPT")).count();
        assert_eq!(kept(&out), kept(&text));
    }
    if let Some(out) = patch_task(&text, t, CH_ALL, NOW, zone) {
        assert!(read_task(&out, zone).is_some());
    }

    // From one to the next, further each time.
    let clock = Clock::new(NOW, 3600);
    let mut at = t.clone();
    for _ in 0..8 {
        let day = at.first_day();
        let Some(next) = at.next_occurrence(day.unwrap_or(0), &clock) else { break };
        assert!(next.first_day() > day, "{day:?} then {:?}", next.first_day());
        assert!(next.status != TaskStatus::Completed && at.done_copy(day.unwrap_or(0)).rrule.is_none());
        at = next;
    }
});
