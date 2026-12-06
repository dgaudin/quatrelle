// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A calendar file (an invitation, a CalDAV event) read, written back and read again (a guest's
//! kind kept on its own line); and the WebDAV answers CalDAV and CardDAV servers send: the rooms
//! and equipment among principals, each within its caps, and a booking turned down in the
//! server's words; a task's link to its message (`mid:`) read and written back.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::ical;
use quatrelle_net::dav;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let cal = ical::parse(&text, 3600);
    for e in cal.events.iter().take(16) {
        let _ = ical::reminder_minutes(e);
        let _ = e.links();
        let _ = e.join_link();
        // Its rule as an Exchange account sends it (Graph's recurrence, which EWS's is made from).
        if let Some(rule) = &e.rrule {
            let _ = quatrelle_net::graph_pim::recurrence_of(rule, e.start);
        }
        // Its files (R23), as the appointment's window lists and opens them.
        for i in 0..quatrelle_model::pim::files::event_files(e).len().min(4) {
            let _ = quatrelle_model::pim::files::event_file_data(e, i);
        }
    }
    let written = ical::write(&cal.events, cal.method.as_deref(), 0);
    let again = ical::parse(&written, 3600);
    // A guest's kind (CUTYPE) goes back as it came: letters, digits and `-`, short.
    for a in again.events.iter().take(16).flat_map(|e| e.attendees.iter()) {
        assert!(a.cutype.len() <= 30 && a.cutype.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'), "{:?}", a.cutype);
    }
    let _ = ical::cutype_kept(&text);
    let _ = ical::duration(&text);
    let _ = ical::unescape(&text);
    let _ = ical::split_text_list(&text);
    // A link's shape for the log (the Teams pages the window opens).
    let _ = ical::link_shape(&text);
    // A task's link to the message it was made from (`URL:mid:…`): an id at most a line long,
    // without a control character, written back the same.
    if let Some(id) = quatrelle_model::pim::tasks::mid_id(&text) {
        assert!(!id.is_empty() && id.len() <= quatrelle_model::pim::tasks::MESSAGE_ID_MAX && !id.chars().any(char::is_control), "{id:?}");
        let again = quatrelle_model::pim::tasks::mid_id(&quatrelle_model::pim::tasks::mid_url(&id));
        assert_eq!(again.as_deref(), Some(id.as_str()));
    }
    let items = dav::multistatus(&text);
    let rooms = dav::rooms_in(&items);
    assert!(rooms.len() <= quatrelle_model::scheduling::MAX_ROOMS);
    for r in &rooms {
        assert!(r.email.contains('@') && r.email.len() <= quatrelle_model::scheduling::ROOM_ADDRESS_MAX, "{:?}", r.email);
        assert!(r.name.chars().count() <= quatrelle_model::scheduling::ROOM_NAME_MAX && !r.name.contains('\n'));
    }
    if let Some(why) = dav::refusal_in(409, data) {
        assert!(!why.is_empty() && why.chars().count() <= quatrelle_model::scheduling::REFUSAL_MAX && !why.contains('\n'));
    }
});
