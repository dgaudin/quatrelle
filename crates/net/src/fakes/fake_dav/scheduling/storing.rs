// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Storing a meeting a scheduling server already holds: who goes on sending its messages, and
//! what a refusal, a lost answer or a copy the server has already leaves.

use quatrelle_model::pim::{AnswerReply, Tombstone};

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

/// The user's new meeting stored, the answer lost on the way (the connection cut): at the next
/// sync the store goes again as new, and the server says something is there. It's that store:
/// the meeting is known stored, at that address, its version the server's, and nothing is sent
/// twice. Changed here since, it's stored over it.
#[test]
fn a_store_whose_answer_was_lost_is_known_at_the_next_sync() {
    for changed in [false, true] {
        let server = serve();
        {
            let mut d = server.data.lock().unwrap();
            d.schedules = true;
            d.cut_after_put = true;
        }
        let (mut pim, cal) = pim_at(&server);
        pim.auto_schedule = true;
        pim.events.push(StoredEvent { calendar: cal.clone(), event: meeting("lost", USER, "ACCEPTED"), dirty: true, ..Default::default() });
        let out = sync_at(&server, &pim);
        assert!(out.pushed_events.is_empty() && out.errors.len() == 1, "{:?}", out.errors);
        if changed {
            pim.events[0].event.summary = "Planning (moved)".into();
        }
        server.data.lock().unwrap().log.clear();
        let out = sync_at(&server, &pim);
        assert!(out.errors.is_empty() && out.set_aside.is_empty(), "{changed}: {:?}", out.errors);
        let d = server.data.lock().unwrap();
        let (href, data) = stored(&d, "lost");
        let pushed = &out.pushed_events;
        assert!(pushed.len() == 1 && pushed[0].href == format!("{}{href}", server.base), "{pushed:?}");
        assert_eq!(pushed[0].etag, d.items[&href].0, "the server's version");
        assert_eq!(data.contains("Planning (moved)"), changed, "{data}");
        assert_eq!(d.items.len(), 1);
        assert_eq!(d.log.iter().filter(|l| l.starts_with("PUT")).count(), if changed { 2 } else { 1 }, "{:?}", d.log);
        assert!(!d.would_mail.iter().any(|m| m.starts_with("REQUEST")), "{:?}", d.would_mail);
    }
}

/// The user moved their meeting while someone else's program changed it on the server (a newer
/// version): the server's copy wins, as in Outlook's cached mode. The change made here is set
/// aside for the engine to keep and say, never sent again, and the calendar is read again though
/// its version didn't move since the last read, so the server's copy comes back.
#[test]
fn a_change_the_server_wont_take_is_set_aside_and_its_copy_read_again() {
    let server = serve();
    let href = format!("{CAL}m.ics");
    let base = meeting("m", USER, "ACCEPTED");
    let etag = server.data.lock().unwrap().put(&href, &ical::write(std::slice::from_ref(&base), None, 0));
    let mut theirs = base.clone();
    theirs.sequence = 1;
    theirs.location = "Room 4".into();
    server.data.lock().unwrap().put(&href, &ical::write(std::slice::from_ref(&theirs), None, 0));
    let (mut pim, cal) = pim_at(&server);
    // The last read saw the calendar at its version now (the change there came while the
    // user's copy waited to go).
    let ctag = server.data.lock().unwrap().ctag.to_string();
    pim.calendars = vec![quatrelle_model::pim::CalendarInfo { id: cal.clone(), name: "Work".into(), ctag, ..Default::default() }];
    let mut mine = base.clone();
    mine.start += 3600;
    mine.end += 3600;
    pim.events.push(StoredEvent {
        calendar: cal.clone(),
        href: format!("{}{href}", server.base),
        etag,
        event: mine,
        dirty: true,
        ..Default::default()
    });
    let out = sync_at(&server, &pim);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(out.set_aside, [quatrelle_model::pim::RefusedChange { uid: "m".into(), recurrence_id: None, calendar: cal.clone() }]);
    assert_eq!(out.refused_changes, out.set_aside);
    assert!(out.synced_calendars.contains(&cal), "read again");
    let back = out.events.iter().find(|e| e.event.uid == "m").expect("the server's copy");
    assert_eq!((back.event.location.as_str(), back.event.start), ("Room 4", base.start));
    assert_eq!(server.data.lock().unwrap().log.iter().filter(|l| l.starts_with("PUT")).count(), 1);
}

/// A server refuses one item for itself alone (403, naming its condition, as RFC 6638 servers
/// refuse a scheduling change): that item's change is refused and set aside, said with the
/// condition; the rest of the sync goes on (another item stored, the calendars read). Deleting a
/// refused item is an error of its own as well. Only a 401 is the password's.
#[test]
fn an_item_refused_alone_leaves_the_sync_going() {
    let server = serve();
    let (mut pim, cal) = pim_at(&server);
    let href = format!("{CAL}kept.ics");
    let etag = server.data.lock().unwrap().put(&href, &ical::write(&[meeting("kept", "ann@studio.example", "NEEDS-ACTION")], None, 0));
    {
        let mut d = server.data.lock().unwrap();
        d.forbidden = vec![format!("{CAL}refused.ics"), href.clone()];
    }
    pim.events.push(StoredEvent { calendar: cal.clone(), event: meeting("refused", USER, "ACCEPTED"), dirty: true, ..Default::default() });
    pim.events.push(StoredEvent { calendar: cal.clone(), event: meeting("fine", USER, "ACCEPTED"), dirty: true, ..Default::default() });
    pim.deleted.push(quatrelle_model::pim::Tombstone { href: format!("{}{href}", server.base), etag, ..Default::default() });
    let out = sync_at(&server, &pim);
    assert_eq!(out.errors.len(), 2, "{:?}", out.errors);
    assert!(out.errors.iter().any(|e| e.contains("Planning") && e.contains("HTTP 403: unique-scheduling-object-resource")), "{:?}", out.errors);
    assert!(out.errors.iter().any(|e| e.contains("won't let it be deleted")), "{:?}", out.errors);
    assert_eq!(out.set_aside, [quatrelle_model::pim::RefusedChange { uid: "refused".into(), recurrence_id: None, calendar: cal.clone() }]);
    assert!(out.pushed_events.iter().any(|e| e.event.uid == "fine"));
    assert!(out.calendars.is_some() && out.events.iter().any(|e| e.event.uid == "kept"), "the calendars read");
    assert!(out.deleted.is_empty(), "tried again next time");
}

/// A colleague's invitation on the same server came by mail before the sync that brings the
/// server's copy: Quatrelle put a copy of its own in the calendar, and the user answered it. The
/// server has the meeting already (under a name of its own): the answer goes on that item, as
/// it is, and the server takes it to the organizer; no second item with that UID (Nextcloud
/// refuses one).
#[test]
fn a_guests_copy_the_server_has_is_answered_over_its_own() {
    let server = serve();
    server.data.lock().unwrap().schedules = true;
    let href = format!("{CAL}sabredav-1234.ics");
    server.data.lock().unwrap().put(&href, &ical::write(&[meeting("theirs", "ann@studio.example", "NEEDS-ACTION")], None, 0));
    let (mut pim, cal) = pim_at(&server);
    pim.auto_schedule = true;
    pim.guest_copies.push("theirs".into());
    let mine = meeting("theirs", "ann@studio.example", "ACCEPTED");
    pim.events.push(StoredEvent { calendar: cal, event: mine.clone(), dirty: true, ..Default::default() });
    pim.notices.push(Notice {
        uid: "theirs".into(),
        method: "REPLY".into(),
        answer: "ACCEPTED".into(),
        event: mine,
        by_mail: true,
        ..Default::default()
    });
    let out = sync_at(&server, &pim);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let d = server.data.lock().unwrap();
    assert_eq!(d.items.len(), 1, "{:?}", d.items.keys().collect::<Vec<_>>());
    let (at, data) = stored(&d, "theirs");
    assert_eq!(at, href);
    assert!(data.contains("PARTSTAT=ACCEPTED:mailto:me@studio.example"), "{data}");
    assert!(!data.contains("SCHEDULE-AGENT") && !data.contains(ical::GUEST_COPY), "{data}");
    assert_eq!(d.would_mail, ["REPLY theirs"], "the server takes the answer");
    assert_eq!(out.servers_copies, ["theirs"], "not mailed from here");
    assert!(out.pushed_events.iter().all(|e| e.href == format!("{}{href}", server.base)));
}

/// An invitation sent to another of the user's addresses (another account's, forwarded here),
/// answered: the engine notes the answer on that address, which this account doesn't know. It's
/// answered all the same (its message waits), so the copy is stored, as the guest's own.
#[test]
fn a_guests_copy_answered_on_another_address_is_stored() {
    let server = serve();
    server.data.lock().unwrap().schedules = true;
    let (mut pim, cal) = pim_at(&server);
    pim.auto_schedule = true;
    let mut mine = meeting("forwarded", "zoe@elsewhere.example", "ACCEPTED");
    mine.attendees[0].email = "me@other.example".into();
    pim.events.push(StoredEvent { calendar: cal, event: mine.clone(), dirty: true, ..Default::default() });
    pim.notices.push(Notice { uid: "forwarded".into(), method: "REPLY".into(), answer: "ACCEPTED".into(), event: mine, ..Default::default() });
    let out = sync_at(&server, &pim);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let d = server.data.lock().unwrap();
    let (_, data) = stored(&d, "forwarded");
    assert!(data.contains(ical::GUEST_COPY) && data.contains("PARTSTAT=ACCEPTED;SCHEDULE-AGENT=CLIENT:mailto:me@other.example"), "{data}");
    assert!(out.pushed_events.iter().any(|e| e.event.uid == "forwarded"));
}

/// A meeting the server put in the calendar, answered without telling its organizer: the copy
/// becomes the guest's own (`SCHEDULE-AGENT=CLIENT` on the organizer, and its mark), the server
/// has the answer and tells nobody, changed there meanwhile or not. Declined, its copy deleted,
/// the server is asked to tell nobody either; declined as ever, it tells the organizer.
#[test]
fn an_answer_kept_quiet_is_stored_and_the_server_tells_nobody() {
    for crossed in [false, true] {
        let server = serve();
        server.data.lock().unwrap().schedules = true;
        let href = format!("{CAL}theirs.ics");
        let base = meeting("theirs", "ann@studio.example", "NEEDS-ACTION");
        let mut etag = server.data.lock().unwrap().put(&href, &ical::write(std::slice::from_ref(&base), None, 0));
        if crossed {
            etag = "\"old\"".into();
        }
        let (mut pim, cal) = pim_at(&server);
        pim.auto_schedule = true;
        pim.guest_copies.push("theirs".into());
        pim.events.push(StoredEvent {
            calendar: cal,
            href: format!("{}{href}", server.base),
            etag,
            event: meeting("theirs", "ann@studio.example", "ACCEPTED"),
            dirty: true,
            reply: AnswerReply { quiet: true, answer: "ACCEPTED".into(), ..Default::default() },
            ..Default::default()
        });
        let out = sync_at(&server, &pim);
        assert!(out.errors.is_empty() && out.set_aside.is_empty(), "{crossed}: {:?} {:?}", out.errors, out.set_aside);
        let d = server.data.lock().unwrap();
        let (_, data) = stored(&d, "theirs");
        assert!(data.contains("PARTSTAT=ACCEPTED;SCHEDULE-AGENT=CLIENT:mailto:me@studio.example") && data.contains(ical::GUEST_COPY), "{data}");
        assert!(d.would_mail.is_empty(), "{crossed}: {:?}", d.would_mail);
    }
    for quiet in [true, false] {
        let server = serve();
        server.data.lock().unwrap().schedules = true;
        let href = format!("{CAL}theirs.ics");
        let base = meeting("theirs", "ann@studio.example", "NEEDS-ACTION");
        let etag = server.data.lock().unwrap().put(&href, &ical::write(std::slice::from_ref(&base), None, 0));
        let (mut pim, _) = pim_at(&server);
        pim.deleted.push(Tombstone { href: format!("{}{href}", server.base), etag, quiet, ..Default::default() });
        let out = sync_at(&server, &pim);
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        let d = server.data.lock().unwrap();
        assert!(d.items.is_empty());
        assert_eq!(d.would_mail.len(), usize::from(!quiet), "{quiet}: {:?}", d.would_mail);
    }
}

/// An invitation the server put in the calendar meanwhile, answered here from its mail without
/// telling the organizer, before the sync that brings that copy: answered over it, quietly.
#[test]
fn a_quiet_answer_over_the_servers_own_copy_tells_nobody() {
    let server = serve();
    let href = format!("{CAL}colleagues-name.ics");
    {
        let mut d = server.data.lock().unwrap();
        d.schedules = true;
        d.put(&href, &ical::write(&[meeting("theirs", "ann@studio.example", "NEEDS-ACTION")], None, 0));
    }
    let (mut pim, cal) = pim_at(&server);
    pim.auto_schedule = true;
    pim.guest_copies.push("theirs".into());
    pim.events.push(StoredEvent {
        calendar: cal,
        event: meeting("theirs", "ann@studio.example", "TENTATIVE"),
        dirty: true,
        reply: AnswerReply { quiet: true, answer: "TENTATIVE".into(), ..Default::default() },
        ..Default::default()
    });
    let out = sync_at(&server, &pim);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let d = server.data.lock().unwrap();
    let (at, data) = stored(&d, "theirs");
    assert_eq!((at, d.items.len()), (href, 1));
    assert!(data.contains("PARTSTAT=TENTATIVE;SCHEDULE-AGENT=CLIENT:mailto:me@studio.example") && data.contains(ical::GUEST_COPY), "{data}");
    assert!(d.would_mail.is_empty() && out.servers_copies.is_empty(), "{:?} {:?}", d.would_mail, out.servers_copies);
}

/// A series someone else organizes, one of its days taken out here without telling them (called
/// off alone, removed from the calendar): the series is stored without it as the guest's own copy,
/// nothing said of an answer, and the server tells nobody.
#[test]
fn a_day_removed_quietly_tells_nobody() {
    let server = serve();
    server.data.lock().unwrap().schedules = true;
    let href = format!("{CAL}theirs.ics");
    let series = CalEvent { rrule: Some("FREQ=DAILY;COUNT=3".into()), ..meeting("theirs", "ann@studio.example", "ACCEPTED") };
    let etag = server.data.lock().unwrap().put(&href, &ical::write(std::slice::from_ref(&series), None, 0));
    let (mut pim, cal) = pim_at(&server);
    pim.auto_schedule = true;
    pim.guest_copies.push("theirs".into());
    pim.events.push(StoredEvent {
        calendar: cal,
        href: format!("{}{href}", server.base),
        etag,
        event: CalEvent { exdates: vec![series.start + 86_400], ..series },
        dirty: true,
        reply: AnswerReply { quiet: true, ..Default::default() },
        ..Default::default()
    });
    let out = sync_at(&server, &pim);
    assert!(out.errors.is_empty() && out.set_aside.is_empty(), "{:?} {:?}", out.errors, out.set_aside);
    let d = server.data.lock().unwrap();
    let (_, data) = stored(&d, "theirs");
    assert!(data.contains("EXDATE") && data.contains("PARTSTAT=ACCEPTED;SCHEDULE-AGENT=CLIENT:mailto:me@studio.example"), "{data}");
    assert!(d.would_mail.is_empty(), "{:?}", d.would_mail);
}
