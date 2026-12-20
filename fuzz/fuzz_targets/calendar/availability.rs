// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A work time as a CalDAV server keeps it (RFC 7953's `VAVAILABILITY`, a scheduling inbox's
//! `calendar-availability`), as hostile text: read whole within its caps, as each weekday's
//! hours within the day (no day twice) in a zone that can place them, or none, or a reason in a
//! few words; written back under its own `UID`, read back as the same week; its `UID` on one line
//! within its cap. Read again at an instant of the input's choosing, never a panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::ical::{AVAILABILITY_MAX, availability_uid, read_availability, write_availability};

/// 2026-12-10, 00:00 UTC.
const NOW: i64 = 1_796_860_800;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let uid = availability_uid(&text);
    if let Some(u) = &uid {
        assert!(!u.is_empty() && u.chars().count() <= 255 && !u.chars().any(|c| c.is_ascii_control() && c != '\t'), "{u:?}");
    }
    match read_availability(&text, NOW) {
        Ok(Some(work)) => {
            assert!(text.len() <= AVAILABILITY_MAX);
            let mut seen = 0u8;
            for p in &work.periods {
                assert!(p.days & 0x7f != 0 && p.days & 0x80 == 0 && p.start < p.end && p.end <= 24 * 60, "{work:?}");
                assert_eq!(seen & p.days, 0, "a day twice: {work:?}");
                seen |= p.days;
            }
            assert_eq!(work.clone().kept().as_ref(), Some(&work));
            // Written back under its own UID, read back as the same week.
            let written = write_availability(&work, uid.as_deref().unwrap_or("u"), NOW);
            match read_availability(&written, NOW) {
                Ok(Some(back)) => assert!(back.periods == work.periods && back.same(&work), "{back:?} for {work:?}\n{written}"),
                other => panic!("{other:?} for {work:?}\n{written}"),
            }
            if let Some(u) = &uid {
                assert_eq!(availability_uid(&written).as_ref(), Some(u), "{written}");
            }
        }
        Ok(None) => {}
        Err(why) => assert!(!why.is_empty() && why.chars().count() <= 200 && !why.contains('\n'), "{why}"),
    }
    // As the clocks stand at any instant: never a panic, a written week read back the same.
    let at = data.iter().take(8).fold(0i64, |a, &b| a.wrapping_mul(256).wrapping_add(i64::from(b)));
    if let Ok(Some(work)) = read_availability(&text, at) {
        let back = read_availability(&write_availability(&work, "u", at), at);
        assert!(matches!(&back, Ok(Some(b)) if b.same(&work)), "{back:?} for {work:?} at {at}");
    }
});
