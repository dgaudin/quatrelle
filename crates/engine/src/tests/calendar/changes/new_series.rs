// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a series made here, with one occurrence changed before it first went, stored by
//! an Exchange server that names it by a uid of its own (it isn't given ours). The occurrence still
//! to send follows the series under that uid; under the old one it had no series any more, and
//! was never sent (adapted from upstream 00b1194c).

use super::*;

/// The account, a weekly series made here and its second occurrence moved, both still to send.
fn made_here(name: &str) -> (Session, String, CalEvent, CalEvent) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s
        .run("account.add", &json!({"email": "zoe@example.com", "password": "pw", "ews": "https://mail.example.com/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    let start = NOW - NOW.rem_euclid(3600) + 86_400;
    let made = CalEvent {
        uid: "made@example.com".into(),
        summary: "Stand-up".into(),
        start,
        end: start + 1800,
        rrule: Some("FREQ=WEEKLY".into()),
        ..Default::default()
    };
    let moved = CalEvent {
        rrule: None,
        recurrence_id: Some(start + 7 * 86_400),
        start: start + 7 * 86_400 + 3600,
        end: start + 7 * 86_400 + 5400,
        summary: "Moved".into(),
        ..made.clone()
    };
    let p = s.pim_mut(&id);
    p.calendars = vec![CalendarInfo { id: MINE.into(), name: "Calendar".into(), main: true, ..Default::default() }];
    p.events = vec![part(&made, "", true), part(&moved, "", true)];
    (s, id, made, moved)
}

fn part(event: &CalEvent, href: &str, dirty: bool) -> StoredEvent {
    StoredEvent { calendar: MINE.into(), href: href.into(), etag: "1".into(), event: event.clone(), dirty, ..Default::default() }
}

fn under<'a>(s: &'a Session, id: &str, uid: &str) -> Vec<&'a StoredEvent> {
    s.pim[id].events.iter().filter(|e| e.event.uid == uid).collect()
}

/// The series went, the occurrence didn't yet: the series read back under the server's uid takes
/// the occurrence with it, still to send, and the next sync is asked for at once.
#[test]
fn a_new_series_changed_occurrence_follows_the_uid_the_server_gives() {
    let (mut s, id, made, _) = made_here("new-series-renamed");
    let theirs = CalEvent { uid: "040000008200E00074C5B7101A82E0080000000050A1".into(), ..made.clone() };
    let sync = DavSync {
        synced_calendars: vec![MINE.into()],
        calendars: Some(s.pim[&id].calendars.clone()),
        pushed_events: vec![part(&made, "S2", false)],
        events: vec![part(&theirs, "S2", false)],
        checked: NOW,
        ..Default::default()
    };
    s.apply_dav(&id, &sync);
    let now: Vec<(&str, &str, bool)> =
        under(&s, &id, &theirs.uid).into_iter().map(|e| (e.event.summary.as_str(), e.href.as_str(), e.dirty)).collect();
    assert!(now.contains(&("Stand-up", "S2", false)) && now.contains(&("Moved", "", true)) && now.len() == 2, "{now:?}");
    assert!(under(&s, &id, &made.uid).is_empty(), "nothing left under the old uid");
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::SyncDav { .. })), "sent next");
    done(s);
}

/// A server that keeps our uid renames nothing; one whose read names another series at that item
/// changes nothing that wasn't waiting for it.
#[test]
fn a_series_the_server_keeps_under_our_uid_renames_nothing() {
    let (mut s, id, made, moved) = made_here("new-series-kept");
    let sync = DavSync {
        synced_calendars: vec![MINE.into()],
        calendars: Some(s.pim[&id].calendars.clone()),
        pushed_events: vec![part(&made, "S2", false)],
        events: vec![part(&made, "S2", false)],
        checked: NOW,
        ..Default::default()
    };
    s.apply_dav(&id, &sync);
    let now: Vec<(&str, bool)> = under(&s, &id, &made.uid).into_iter().map(|e| (e.href.as_str(), e.dirty)).collect();
    assert_eq!(now.len(), 2, "{now:?}");
    assert!(under(&s, &id, &made.uid).iter().any(|e| e.event == moved && e.dirty && e.href.is_empty()));
    done(s);
}

/// The series went, but the sync that sent it didn't read its calendar back: the next one that
/// reads it under the server's uid takes the occurrence with it all the same.
#[test]
fn the_occurrence_follows_when_the_series_is_read_back_later() {
    let (mut s, id, made, _) = made_here("new-series-later");
    let theirs = CalEvent { uid: "040000008200E00074C5B7101A82E0080000000050A2".into(), ..made.clone() };
    let calendars = Some(s.pim[&id].calendars.clone());
    let sent = DavSync { calendars: calendars.clone(), pushed_events: vec![part(&made, "S2", false)], checked: NOW, ..Default::default() };
    s.apply_dav(&id, &sent);
    let read =
        DavSync { synced_calendars: vec![MINE.into()], calendars, events: vec![part(&theirs, "S2", false)], checked: NOW + 60, ..Default::default() };
    s.take_jobs();
    s.apply_dav(&id, &read);
    let now: Vec<(&str, &str, bool)> =
        under(&s, &id, &theirs.uid).into_iter().map(|e| (e.event.summary.as_str(), e.href.as_str(), e.dirty)).collect();
    assert!(now.contains(&("Stand-up", "S2", false)) && now.contains(&("Moved", "", true)) && now.len() == 2, "{now:?}");
    assert!(under(&s, &id, &made.uid).is_empty(), "nothing left under the old uid");
    done(s);
}
