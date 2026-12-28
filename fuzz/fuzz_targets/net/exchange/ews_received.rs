// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A meeting's message as Exchange gives it (`GetItem`), read as hostile XML for whom it was
//! received for, and a meeting in someone's calendar set beside what a message shows: someone is
//! named on one line with an address that is one, or not at all; a meeting can be answered only
//! when it's the very one shown (its organizer, its times, its version), not called off, with the
//! right to change it.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::ical::CalEvent;
use quatrelle_model::job::{PERMISSION_ADDRESS_BYTES, PERMISSION_NAME_CHARS, TheirMeeting, Whose, shows_the_same};
use quatrelle_net::ews::{El, parse};
use quatrelle_net::ews_sharing::{identifier_of, received_by_someone_else, set_beside};
use quatrelle_net::{event_of, exception_of};

const ME: &str = "riley@contoso.example";

fn items<'a>(e: &'a El, out: &mut Vec<&'a El>) {
    for k in &e.kids {
        if out.len() < 20 {
            out.push(k);
            items(k, out);
        }
    }
}

fuzz_target!(|data: &[u8]| {
    let doc = parse(&String::from_utf8_lossy(data));
    let mut all = Vec::new();
    items(&doc, &mut all);
    for item in all {
        assert!(identifier_of(item).len() <= 4096);
        // A directory that answers with what it was asked: as hostile as the rest.
        for directory in [None, Some(())] {
            match received_by_someone_else(item, ME, |dn| Ok(directory.map(|()| dn.to_string()))) {
                Ok(Whose::For(p)) => {
                    assert!(p.address.contains('@') && p.address.len() <= PERMISSION_ADDRESS_BYTES, "{p:?}");
                    assert!(!p.address.eq_ignore_ascii_case(ME) || item.child("ReceivedBy").is_some(), "{p:?}");
                    assert!(p.name.chars().count() <= PERMISSION_NAME_CHARS && !p.name.chars().any(char::is_control), "{p:?}");
                    assert!(p.said().contains(&p.address));
                }
                Ok(Whose::Own | Whose::Unnamed) | Err(_) => {}
            }
        }
        let Some(there) = event_of(item).or_else(|| exception_of(item)) else {
            assert_eq!(set_beside(item, &CalEvent::default(), true, None), TheirMeeting::Another);
            continue;
        };
        let shown = CalEvent { uid: there.uid.split('#').next().unwrap_or("").to_string(), ..there.clone() };
        for (shown, may) in [
            (shown.clone(), true),
            (shown.clone(), false),
            (CalEvent { start: shown.start.wrapping_add(60), ..shown.clone() }, true),
            (CalEvent { organizer: None, ..shown.clone() }, true),
            (CalEvent { uid: format!("x{}", shown.uid), ..shown }, true),
        ] {
            if let TheirMeeting::There { answer, overlaps } = set_beside(item, &shown, may, None) {
                assert!(shows_the_same(&there, &shown) && there.status != "CANCELLED", "{shown:?}");
                assert!(["NEEDS-ACTION", "ACCEPTED", "TENTATIVE", "DECLINED"].contains(&answer.as_str()) && overlaps.is_none_or(|n| n <= 99));
                assert!(shown.uid.eq_ignore_ascii_case(there.uid.split('#').next().unwrap_or("")) || !shown.uid.starts_with('x'), "{shown:?}");
            }
        }
    }
});
