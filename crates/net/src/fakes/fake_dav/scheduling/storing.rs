// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Storing a meeting a scheduling server already holds: who goes on sending its messages, and
//! what a refusal or a lost answer leaves.

use super::*;

/// The user's meeting stored by another program (or by Quatrelle before it said who sends): the
/// server mailed its guests. Changed here, it's stored as it was, without saying Quatrelle sends
/// its messages: the server tells the guests of the change. Said then, the server would call the
/// meeting off for each guest it no longer mails.
#[test]
fn a_meeting_the_server_schedules_stays_its_own() {
    let server = serve();
    server.data.lock().unwrap().schedules = true;
    let href = format!("{CAL}served.ics");
    let base = meeting("served", USER, "ACCEPTED");
    let etag = server.data.lock().unwrap().put(&href, &ical::write(std::slice::from_ref(&base), None, 0));
    let (mut pim, cal) = pim_at(&server);
    pim.auto_schedule = true;
    let mut changed = base.clone();
    changed.summary = "Planning (moved)".into();
    changed.start += 3600;
    changed.end += 3600;
    pim.events.push(StoredEvent { calendar: cal, href: format!("{}{href}", server.base), etag, event: changed, dirty: true, ..Default::default() });
    let out = sync_at(&server, &pim);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let d = server.data.lock().unwrap();
    let (_, data) = stored(&d, "served");
    assert!(data.contains("Planning (moved)") && !data.contains("SCHEDULE-AGENT"), "{data}");
    assert_eq!(d.would_mail, ["REQUEST served"], "the server tells the guests, and calls nothing off");
    let back = out.events.iter().find(|e| e.event.uid == "served").expect("read back");
    assert!(!back.event.client_scheduled);
}
