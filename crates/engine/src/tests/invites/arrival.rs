// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a meeting invitation coming into an IMAP account's Inbox goes into the calendar
//! at once, unanswered and with nothing sent; the organizer's updates and cancellations change that
//! copy, someone else's don't; Exchange's are left to the server; what a stranger can send at
//! once is bounded (adapted from upstream 497a480a).

use quatrelle_model::pim::LOCAL;
use quatrelle_model::{Flags, MessageKind, ical};

use super::*;

mod checks;
mod own_accounts;

pub(super) const RILEY: &str = "riley@studio.example";
pub(super) const OWN: &str = "https://dav.example.org/cal/riley/personal/";
const MALLORY: &str = "mallory@elsewhere.example";

/// An IMAP account, its Inbox looked at once (so what comes next arrives). `found`: its
/// calendars found already (none on a server: they're on this computer).
pub(super) fn imap_session(name: &str, found: bool) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": RILEY, "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let f = |p: &str, role| quatrelle_model::Folder { account: id.clone(), path: p.into(), role, selectable: true, ..Default::default() };
    s.apply(Event::Folders { account: id.clone(), folders: vec![f("INBOX", FolderRole::Inbox), f("Trash", FolderRole::Trash)] });
    let inbox: quatrelle_store::FolderState = quatrelle_store::FolderState { validity: 7, uid_next: 1000, ..Default::default() };
    s.store.as_ref().unwrap().save_folder(&id, "INBOX", &inbox).unwrap();
    s.apply(Event::FolderChanged { account: id.clone(), folder: "INBOX".into() });
    if found {
        dav_synced(&mut s, &id, None);
    }
    s.take_jobs();
    (s, id)
}

/// A sync of the account's calendars: on the server at `OWN` (which doesn't schedule), or none
/// there.
fn dav_synced(s: &mut Session, id: &str, server: Option<&str>) {
    on_server(s, id, server, false, Vec::new());
}

/// A sync of the account's calendars, on the server at `cal` when there is one: whether it
/// schedules, and the copies it holds.
pub(super) fn on_server(s: &mut Session, id: &str, server: Option<&str>, schedules: bool, events: Vec<StoredEvent>) {
    let sync = match server {
        Some(cal) => DavSync {
            caldav_home: Some("https://dav.example.org/cal/riley/".into()),
            calendars: Some(vec![CalendarInfo { id: cal.into(), name: "Personal".into(), ctag: "1".into(), ..Default::default() }]),
            synced_calendars: vec![cal.into()],
            events,
            auto_schedule: Some(schedules),
            checked: NOW,
            ..Default::default()
        },
        None => DavSync { checked: NOW, ..Default::default() },
    };
    s.apply(Event::DavSynced { account: id.into(), sync: Box::new(sync) });
}

/// Ana's meeting `uid`, the user among its guests, at version `sequence`.
fn meeting(uid: &str, sequence: u32, summary: &str) -> CalEvent {
    CalEvent {
        uid: uid.into(),
        summary: summary.into(),
        start: NOW + 86_400,
        end: NOW + 90_000,
        sequence,
        organizer: Some(Attendee { email: ANA.1.into(), name: ANA.0.into(), ..Default::default() }),
        attendees: vec![Attendee { email: RILEY.into(), partstat: "NEEDS-ACTION".into(), rsvp: true, ..Default::default() }],
        ..Default::default()
    }
}

/// A message from `from` carrying a calendar (`method`), as it comes from the server.
pub(super) fn message(n: u32, from: &str, method: &str, events: &[CalEvent]) -> Vec<u8> {
    let ics = ical::write(events, Some(method), NOW);
    let d = quatrelle_mime::Draft {
        to: vec![EmailAddress::new("Riley", RILEY)],
        subject: format!("{method} {n}"),
        body: "See the calendar.".into(),
        attachments: vec![quatrelle_mime::OutAttachment {
            name: "invite.ics".into(),
            mime: format!("text/calendar; method={method}"),
            data: ics.into_bytes(),
            ..Default::default()
        }],
        ..Default::default()
    };
    quatrelle_mime::build(&d, &EmailAddress::new("", from), NOW, &format!("<a{n}@x>")).unwrap()
}

/// Messages come into the account's Inbox at once, each as `(uid, source)`. `kept`: their sources
/// are here (downloaded with the list); else only their header was read, their kind `kind`.
pub(super) fn arrive_all(s: &mut Session, id: &str, messages: &[(u32, Vec<u8>)], kept: bool, kind: MessageKind) -> Vec<MessageKey> {
    let store = s.store.clone().unwrap();
    let mut inbox = store.load_folder(id, "INBOX").unwrap();
    let mut keys = Vec::new();
    for (n, raw) in messages {
        let key = MessageKey { account: id.into(), folder: "INBOX".into(), validity: 7, uid: *n };
        let mut sum = quatrelle_mime::summary_from_full(raw, key.clone(), Flags::default(), 0, NOW);
        if kept {
            store.write_body(&key, raw).unwrap();
        } else {
            sum.kind = kind;
        }
        inbox.messages.push(sum);
        keys.push(key);
    }
    store.save_folder(id, "INBOX", &inbox).unwrap();
    s.forget_echoes(id);
    s.apply(Event::FolderChanged { account: id.into(), folder: "INBOX".into() });
    keys
}

/// One message comes into the Inbox, its source with it.
pub(super) fn arrive(s: &mut Session, id: &str, n: u32, raw: Vec<u8>) -> MessageKey {
    arrive_all(s, id, &[(n, raw)], true, MessageKind::Unknown).remove(0)
}

/// A message's source comes later, as the network brings it: kept, then told.
pub(super) fn body_comes(s: &mut Session, key: &MessageKey, raw: &[u8]) {
    s.store.as_ref().unwrap().write_body(key, raw).unwrap();
    s.apply(Event::Body { key: key.clone(), raw: raw.to_vec() });
}

/// The Inbox looked at again (a sync's pass over it), nothing new in it.
pub(super) fn look_again(s: &mut Session, id: &str) {
    s.apply(Event::FolderChanged { account: id.into(), folder: "INBOX".into() });
}

/// The meeting's copies in the account.
fn copies(s: &Session, id: &str, uid: &str) -> Vec<StoredEvent> {
    s.pim.get(id).map(|p| p.events.iter().filter(|e| e.event.uid == uid).cloned().collect()).unwrap_or_default()
}

/// The user's answer on a copy.
fn answer(e: &StoredEvent) -> String {
    e.event.attendees.iter().find(|a| a.email.eq_ignore_ascii_case(RILEY)).map(|a| a.partstat.clone()).unwrap_or_default()
}

/// The messages sent since last looked at.
pub(super) fn sent(s: &mut Session) -> usize {
    s.take_jobs().iter().filter(|j| matches!(j, Job::Send { .. })).count()
}

/// The user answers the invitation in message `key`.
fn answers(s: &mut Session, id: &str, key: &MessageKey, answer: &str) {
    s.run("folder.open", &json!({"account": id, "folder": "INBOX"})).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.run("invite.respond", &json!({"answer": answer})).unwrap();
}

#[test]
fn an_invitation_arriving_is_in_the_calendar_unanswered() {
    let (mut s, id) = imap_session("arrival-new", true);
    let key = arrive(&mut s, &id, 1001, message(1, ANA.1, "REQUEST", &[meeting("m1@soundlab.example", 0, "Grade review")]));
    let c = copies(&s, &id, "m1@soundlab.example");
    assert_eq!(c.len(), 1, "in the calendar");
    assert_eq!(c[0].calendar, LOCAL, "no calendar server: on this computer");
    assert_eq!(answer(&c[0]), "NEEDS-ACTION");
    assert!(ical::is_guest_copy(&c[0].event), "the user's own copy as a guest");
    assert_eq!(sent(&mut s), 0, "nothing is sent as it arrives");
    // Still the user's to answer, from the invitation.
    s.run("folder.open", &json!({"account": id, "folder": "INBOX"})).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    let inv = s.invite().unwrap();
    assert!(inv.in_calendar && inv.problem.is_none() && inv.answer == "NEEDS-ACTION", "{inv:?}");

    // Sent by a calendar service for its organizer: there too, and answered from its message.
    let key = arrive(&mut s, &id, 1002, message(2, "calendar@service.example", "REQUEST", &[meeting("m2@soundlab.example", 0, "Mixing")]));
    assert_eq!(copies(&s, &id, "m2@soundlab.example").len(), 1);
    s.take_jobs();
    answers(&mut s, &id, &key, "accepted");
    let c = copies(&s, &id, "m2@soundlab.example");
    assert_eq!((c.len(), answer(&c[0]).as_str()), (1, "ACCEPTED"));
    assert_eq!(sent(&mut s), 1, "the answer goes to the organizer");
    done(s);
}

#[test]
fn the_first_sync_takes_nothing() {
    let mut s = Session::open(Some(temp("arrival-first")), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": RILEY, "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    dav_synced(&mut s, &id, None);
    let f = |p: &str, role| quatrelle_model::Folder { account: id.clone(), path: p.into(), role, selectable: true, ..Default::default() };
    s.apply(Event::Folders { account: id.clone(), folders: vec![f("INBOX", FolderRole::Inbox), f("Trash", FolderRole::Trash)] });
    // The Inbox's first look finds an invitation there already.
    let store = s.store.clone().unwrap();
    let raw = message(1, ANA.1, "REQUEST", &[meeting("old@soundlab.example", 0, "Old")]);
    let key = MessageKey { account: id.clone(), folder: "INBOX".into(), validity: 7, uid: 10 };
    let mut inbox: quatrelle_store::FolderState = quatrelle_store::FolderState { validity: 7, uid_next: 11, ..Default::default() };
    inbox.messages.push(quatrelle_mime::summary_from_full(&raw, key.clone(), Flags::default(), 0, NOW));
    store.save_folder(&id, "INBOX", &inbox).unwrap();
    store.write_body(&key, &raw).unwrap();
    s.apply(Event::FolderChanged { account: id.clone(), folder: "INBOX".into() });
    look_again(&mut s, &id);
    assert!(copies(&s, &id, "old@soundlab.example").is_empty(), "what was there before isn't new");
    assert!(s.arrived_invites.is_empty());
    done(s);
}

#[test]
fn an_update_replaces_an_unanswered_copy() {
    let (mut s, id) = imap_session("arrival-update", true);
    let uid = "up@soundlab.example";
    arrive(&mut s, &id, 1001, message(1, ANA.1, "REQUEST", &[meeting(uid, 0, "Grade review")]));
    let mut moved = meeting(uid, 1, "Grade review, moved");
    moved.start += 3600;
    moved.end += 3600;
    arrive(&mut s, &id, 1002, message(2, ANA.1, "REQUEST", &[moved]));
    let c = copies(&s, &id, uid);
    assert_eq!(c.len(), 1);
    assert_eq!((c[0].event.summary.as_str(), c[0].event.start, c[0].event.sequence), ("Grade review, moved", NOW + 86_400 + 3600, 1));
    assert_eq!(answer(&c[0]), "NEEDS-ACTION");
    assert!(ical::is_guest_copy(&c[0].event), "still the user's own copy");
    // An older version coming late changes nothing.
    arrive(&mut s, &id, 1003, message(3, ANA.1, "REQUEST", &[meeting(uid, 0, "Grade review")]));
    assert_eq!(copies(&s, &id, uid)[0].event.summary, "Grade review, moved");
    assert_eq!(sent(&mut s), 0);
    done(s);
}

#[test]
fn an_update_keeps_the_answer_given() {
    let (mut s, id) = imap_session("arrival-keeps", true);
    let uid = "keep@soundlab.example";
    let key = arrive(&mut s, &id, 1001, message(1, ANA.1, "REQUEST", &[meeting(uid, 0, "Grade review")]));
    answers(&mut s, &id, &key, "tentative");
    s.take_jobs();
    arrive(&mut s, &id, 1002, message(2, ANA.1, "REQUEST", &[meeting(uid, 1, "Grade review, room 4")]));
    let c = copies(&s, &id, uid);
    assert_eq!(c.len(), 1);
    assert_eq!((c[0].event.summary.as_str(), answer(&c[0]).as_str()), ("Grade review, room 4", "TENTATIVE"));
    assert_eq!(sent(&mut s), 0, "nothing is sent for an update");
    done(s);
}

#[test]
fn an_update_from_someone_else_leaves_an_answered_copy() {
    let (mut s, id) = imap_session("arrival-else", true);
    let uid = "else@soundlab.example";
    let key = arrive(&mut s, &id, 1001, message(1, ANA.1, "REQUEST", &[meeting(uid, 0, "Grade review")]));
    answers(&mut s, &id, &key, "accepted");
    s.take_jobs();
    let mut changed = meeting(uid, 1, "Come to my office instead");
    changed.location = "Elsewhere".into();
    arrive(&mut s, &id, 1002, message(2, MALLORY, "REQUEST", &[changed.clone()]));
    let c = copies(&s, &id, uid);
    assert_eq!((c.len(), c[0].event.summary.as_str(), c[0].event.sequence, answer(&c[0]).as_str()), (1, "Grade review", 0, "ACCEPTED"));
    // Nor one not answered yet.
    let other = "else2@soundlab.example";
    arrive(&mut s, &id, 1003, message(3, ANA.1, "REQUEST", &[meeting(other, 0, "Mixing")]));
    arrive(&mut s, &id, 1004, message(4, MALLORY, "REQUEST", &[CalEvent { uid: other.into(), ..changed }]));
    let c = copies(&s, &id, other);
    assert_eq!((c.len(), c[0].event.summary.as_str(), answer(&c[0]).as_str()), (1, "Mixing", "NEEDS-ACTION"));
    // Nor a cancellation.
    arrive(&mut s, &id, 1005, message(5, MALLORY, "CANCEL", &[meeting(other, 1, "Mixing")]));
    assert_eq!(copies(&s, &id, other).len(), 1);
    assert_eq!(sent(&mut s), 0);
    done(s);
}

#[test]
fn a_cancel_removes_an_unanswered_copy_and_marks_an_answered_one() {
    let (mut s, id) = imap_session("arrival-cancel", true);
    let (never, answered) = ("never@soundlab.example", "answered@soundlab.example");
    arrive(&mut s, &id, 1001, message(1, ANA.1, "REQUEST", &[meeting(never, 0, "Grade review")]));
    arrive(&mut s, &id, 1002, message(2, ANA.1, "CANCEL", &[meeting(never, 1, "Grade review")]));
    assert!(copies(&s, &id, never).is_empty(), "never answered: gone, as if it hadn't come");

    let key = arrive(&mut s, &id, 1003, message(3, ANA.1, "REQUEST", &[meeting(answered, 0, "Mixing")]));
    answers(&mut s, &id, &key, "accepted");
    s.take_jobs();
    arrive(&mut s, &id, 1004, message(4, ANA.1, "CANCEL", &[meeting(answered, 1, "Mixing")]));
    let c = copies(&s, &id, answered);
    assert_eq!(c.len(), 1, "answered: kept, marked cancelled");
    assert_eq!((c[0].event.status.as_str(), answer(&c[0]).as_str()), ("CANCELLED", "ACCEPTED"));
    assert!(ical::occurrences(&[c[0].event.clone()], NOW, NOW + 7 * 86_400).is_empty(), "out of the calendar's view");
    assert_eq!(sent(&mut s), 0, "nothing is sent for a cancellation");
    done(s);
}

#[test]
fn the_same_invitation_twice_makes_one_copy() {
    let (mut s, id) = imap_session("arrival-twice", true);
    let uid = "twice@soundlab.example";
    let raw = message(1, ANA.1, "REQUEST", &[meeting(uid, 0, "Grade review")]);
    arrive(&mut s, &id, 1001, raw.clone());
    look_again(&mut s, &id);
    // The same message again (sent twice, or copied back in), and both at once.
    arrive(&mut s, &id, 1002, raw.clone());
    arrive_all(&mut s, &id, &[(1003, raw.clone()), (1004, raw.clone())], true, MessageKind::Unknown);
    assert_eq!(copies(&s, &id, uid).len(), 1);
    // Once answered, the same invitation coming again leaves the answer.
    let key = MessageKey { account: id.clone(), folder: "INBOX".into(), validity: 7, uid: 1001 };
    answers(&mut s, &id, &key, "accepted");
    arrive(&mut s, &id, 1005, raw);
    let c = copies(&s, &id, uid);
    assert_eq!((c.len(), answer(&c[0]).as_str()), (1, "ACCEPTED"));
    done(s);
}

#[test]
fn exchange_accounts_are_left_to_the_server() {
    for graph in [false, true] {
        let (mut s, id) = imap_session(&format!("arrival-exchange-{graph}"), true);
        if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == id) {
            if graph {
                a.config.graph = Some("https://graph.microsoft.com/v1.0".into());
            } else {
                a.config.ews = Some("https://mail.studio.example/EWS/Exchange.asmx".into());
            }
        }
        let uid = "ex@soundlab.example";
        arrive(&mut s, &id, 1001, message(1, ANA.1, "REQUEST", &[meeting(uid, 0, "Grade review")]));
        let raw = message(2, ANA.1, "REQUEST", &[meeting("ex2@soundlab.example", 0, "Mixing")]);
        arrive_all(&mut s, &id, &[(1002, raw)], false, MessageKind::MeetingRequest);
        assert!(copies(&s, &id, uid).is_empty() && copies(&s, &id, "ex2@soundlab.example").is_empty(), "the server puts it there");
        assert!(s.arrived_invites.is_empty());
        assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::FetchBody { .. } | Job::Send { .. })), "nothing asked for, nothing sent");
        done(s);
    }
}

#[test]
fn the_option_off_takes_nothing_and_back_on_replays_nothing() {
    let (mut s, id) = imap_session("arrival-option", true);
    assert!(s.prefs.process_meetings, "on by default");
    // Something waiting for its source when the option goes off.
    let waiting = message(1, ANA.1, "REQUEST", &[meeting("w@soundlab.example", 0, "Waiting")]);
    let key = arrive_all(&mut s, &id, &[(1001, waiting.clone())], false, MessageKind::Unknown).remove(0);
    assert_eq!(s.arrived_invites.len(), 1);
    let off = s.run("calendar.processMeetings", &json!({"on": false})).unwrap();
    assert_eq!(off["on"], json!(false));
    assert!(s.arrived_invites.is_empty());
    arrive(&mut s, &id, 1002, message(2, ANA.1, "REQUEST", &[meeting("off@soundlab.example", 0, "Off")]));
    assert!(copies(&s, &id, "off@soundlab.example").is_empty(), "off: nothing taken");
    assert!(s.arrived_invites.is_empty(), "nor kept for later");
    // Back on: what came meanwhile isn't taken, the source coming late neither.
    assert_eq!(s.run("calendar.processMeetings", &json!({})).unwrap()["on"], json!(true));
    look_again(&mut s, &id);
    body_comes(&mut s, &key, &waiting);
    assert!(copies(&s, &id, "off@soundlab.example").is_empty() && copies(&s, &id, "w@soundlab.example").is_empty());
    // What arrives now is.
    arrive(&mut s, &id, 1003, message(3, ANA.1, "REQUEST", &[meeting("on@soundlab.example", 0, "On")]));
    assert_eq!(copies(&s, &id, "on@soundlab.example").len(), 1);
    done(s);
}

#[test]
fn its_text_coming_later_is_still_taken() {
    let (mut s, id) = imap_session("arrival-later", true);
    // Its header only read: its kind isn't known, its source is waited for (not asked).
    let raw = message(1, ANA.1, "REQUEST", &[meeting("late@soundlab.example", 0, "Late")]);
    let key = arrive_all(&mut s, &id, &[(1001, raw.clone())], false, MessageKind::Unknown).remove(0);
    assert!(copies(&s, &id, "late@soundlab.example").is_empty());
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::FetchBody { .. })));
    body_comes(&mut s, &key, &raw);
    assert_eq!(copies(&s, &id, "late@soundlab.example").len(), 1);
    assert!(s.arrived_invites.is_empty());
    // Known as a meeting's message by its header (a calendar alone): its source asked for.
    let raw = message(2, ANA.1, "REQUEST", &[meeting("asked@soundlab.example", 0, "Asked")]);
    let key = arrive_all(&mut s, &id, &[(1002, raw.clone())], false, MessageKind::MeetingRequest).remove(0);
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::FetchBody { key: k } if *k == key)));
    assert!(copies(&s, &id, "asked@soundlab.example").is_empty());
    body_comes(&mut s, &key, &raw);
    assert_eq!(copies(&s, &id, "asked@soundlab.example").len(), 1);
    assert_eq!(sent(&mut s), 0);
    done(s);
}

/// What an IMAP account's queue holds, its list read as its sync reads it (the headers alone, and
/// no source downloaded ahead): a message of words alone never waits; one with parts, which may
/// hold an invitation, waits for its source and isn't asked for; one that is a calendar and
/// nothing else says so in its header, and its source is asked for, unless it's too big to be
/// taken.
#[test]
fn an_imap_accounts_queue_holds_what_its_headers_leave_open() {
    let (mut s, id) = imap_session("arrival-headers", true);
    let read = |raw: &[u8]| quatrelle_mime::summary_from_header(raw, MessageKey::default(), Flags::default(), 0, NOW).kind;
    let ordinary: &[u8] = b"From: a@b.example\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nhi";
    let many: Vec<(u32, Vec<u8>)> = (1001..=1150).map(|n| (n, ordinary.to_vec())).collect();
    arrive_all(&mut s, &id, &many, false, read(ordinary));
    assert_eq!(s.arrived_invites.len(), 0, "words alone aren't kept waiting");
    // With parts (as most invitations and much other mail come): it waits, nothing asked.
    let parts = message(1, ANA.1, "REQUEST", &[meeting("parts@soundlab.example", 0, "Parts")]);
    assert_eq!(read(&parts), MessageKind::Unknown);
    let waiting = arrive_all(&mut s, &id, &[(1201, parts.clone())], false, read(&parts)).remove(0);
    assert_eq!(s.arrived_invites.iter().collect::<Vec<_>>(), [&waiting]);
    let asked = |s: &mut Session| -> Vec<MessageKey> {
        s.take_jobs().into_iter().filter_map(|j| if let Job::FetchBody { key } = j { Some(key) } else { None }).collect()
    };
    assert_eq!(asked(&mut s), [], "a message with parts isn't downloaded to be looked at");
    // A calendar and nothing else: known by its header, downloaded, then in the calendar.
    let alone = |uid: &str| {
        let ics = ical::write(&[meeting(uid, 0, "Alone")], Some("REQUEST"), NOW);
        format!("From: {}\r\nTo: {RILEY}\r\nMessage-ID: <{uid}>\r\nContent-Type: text/calendar; charset=utf-8; method=REQUEST\r\n\r\n{ics}", ANA.1)
            .into_bytes()
    };
    let raw = alone("alone@soundlab.example");
    let key = arrive_all(&mut s, &id, &[(1202, raw.clone())], false, read(&raw)).remove(0);
    assert_eq!(asked(&mut s), std::slice::from_ref(&key));
    look_again(&mut s, &id);
    assert_eq!(asked(&mut s), [], "asked for once");
    body_comes(&mut s, &key, &raw);
    assert_eq!(copies(&s, &id, "alone@soundlab.example").len(), 1);
    // Past the size a meeting's message is taken at: neither downloaded nor kept waiting.
    let mut inbox = s.store.as_ref().unwrap().load_folder(&id, "INBOX").unwrap();
    let mut big = quatrelle_mime::summary_from_header(&raw, MessageKey { uid: 1203, ..key }, Flags::default(), u32::MAX, NOW);
    big.message_id = "big@x".into();
    inbox.messages.push(big);
    s.store.as_ref().unwrap().save_folder(&id, "INBOX", &inbox).unwrap();
    s.forget_echoes(&id);
    look_again(&mut s, &id);
    assert_eq!(asked(&mut s), []);
    // The one with parts still waits, and is taken once its source comes.
    assert_eq!(s.arrived_invites.iter().collect::<Vec<_>>(), [&waiting]);
    body_comes(&mut s, &waiting, &parts);
    assert_eq!(copies(&s, &id, "parts@soundlab.example").len(), 1);
    assert!(s.arrived_invites.is_empty());
    done(s);
}

#[test]
fn an_invitation_waits_for_the_caldav_calendars() {
    let (mut s, id) = imap_session("arrival-caldav", false);
    let uid = "dav@soundlab.example";
    arrive(&mut s, &id, 1001, message(1, ANA.1, "REQUEST", &[meeting(uid, 0, "Grade review")]));
    assert!(copies(&s, &id, uid).is_empty(), "not on this computer while the server's calendars aren't known");
    assert_eq!(s.waiting_calendars.len(), 1);
    dav_synced(&mut s, &id, Some(OWN));
    let c = copies(&s, &id, uid);
    assert_eq!(c.len(), 1);
    assert_eq!((c[0].calendar.as_str(), answer(&c[0]).as_str()), (OWN, "NEEDS-ACTION"));
    assert!(ical::is_guest_copy(&c[0].event) && c[0].dirty && c[0].href.is_empty(), "to put on the server");
    assert!(s.pim[&id].guest_copies.iter().any(|u| u == uid));
    assert!(s.waiting_calendars.is_empty());
    assert_eq!(sent(&mut s), 0);
    done(s);
}

/// On a CalDAV server that schedules, a colleague's meeting is put in the calendar by the server:
/// an invitation waits for the next sync of the calendars, which tells. One the server has stays
/// its own (its answer the server's to send); one from elsewhere gets the user's own copy.
#[test]
fn on_a_server_that_schedules_the_next_sync_tells() {
    let (mut s, id) = imap_session("arrival-scheduling", false);
    on_server(&mut s, &id, Some(OWN), true, Vec::new());
    s.take_jobs();
    let (colleague, outside) = ("col@studio.example", "out@soundlab.example");
    arrive(&mut s, &id, 1001, message(1, ANA.1, "REQUEST", &[meeting(colleague, 0, "Review")]));
    arrive(&mut s, &id, 1002, message(2, ANA.1, "REQUEST", &[meeting(outside, 0, "Grade review")]));
    assert!(copies(&s, &id, colleague).is_empty() && copies(&s, &id, outside).is_empty(), "the server may have it");
    assert_eq!(s.waiting_calendars.len(), 2);
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::SyncDav { .. })), "the calendars read again");
    let servers = StoredEvent {
        calendar: OWN.into(),
        href: format!("{OWN}col.ics"),
        etag: "\"1\"".into(),
        event: meeting(colleague, 0, "Review"),
        ..Default::default()
    };
    on_server(&mut s, &id, Some(OWN), true, vec![servers]);
    let c = copies(&s, &id, colleague);
    assert_eq!(c.len(), 1, "the server's, alone");
    assert!(!ical::is_guest_copy(&c[0].event) && !c[0].dirty && !s.pim[&id].guest_copies.iter().any(|u| u == colleague));
    let c = copies(&s, &id, outside);
    assert_eq!(c.len(), 1, "the user's own copy");
    assert!(ical::is_guest_copy(&c[0].event) && c[0].calendar == OWN && answer(&c[0]) == "NEEDS-ACTION");
    assert!(s.waiting_calendars.is_empty());
    assert_eq!(sent(&mut s), 0);
    done(s);
}

#[test]
fn arrivals_beyond_the_bounds_wait_or_are_dropped() {
    let (mut s, id) = imap_session("arrival-bounds", true);
    // The bounds a tenth of what they are (200 a pass, 1000 waiting), and the burst with them.
    assert_eq!((s.arrival_bounds.pass, s.arrival_bounds.kept), (200, 1000));
    s.set_arrival_bounds(20, 100);
    let invitation = |n: u32| (n, message(n, ANA.1, "REQUEST", &[meeting(&format!("b{n}@soundlab.example"), 0, "Burst")]));
    let burst: Vec<(u32, Vec<u8>)> = (1001..=1120).map(invitation).collect();
    arrive_all(&mut s, &id, &burst, true, MessageKind::Unknown);
    let taken = |s: &Session| s.pim[&id].events.len();
    assert_eq!(taken(&s), 20, "20 a pass");
    assert_eq!(s.arrived_invites.len(), 100, "the rest wait");
    look_again(&mut s, &id);
    assert_eq!((taken(&s), s.arrived_invites.len()), (40, 80));
    // More than can wait: the oldest go, the newest wait.
    let more: Vec<(u32, Vec<u8>)> = (3001..=3120).map(|n| (n, b"From: a@b.example\r\n\r\nhi".to_vec())).collect();
    arrive_all(&mut s, &id, &more, false, MessageKind::Unknown);
    assert_eq!(taken(&s), 60);
    assert_eq!(s.arrived_invites.len(), 100);
    assert_eq!(s.arrived_invites.back().map(|k| k.uid), Some(3120));
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::FetchBody { .. } | Job::Send { .. })));
    done(s);
}
