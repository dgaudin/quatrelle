// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: guests' answers to the user's meetings recorded as they arrive (adapted from
//! upstream ab1c3c16 and 51e27618). One from the guest it names, on the meeting's list, for the
//! meeting as it is, from a sender nothing is said about, is in the calendar at once, its message
//! left in the Inbox and nothing sent; any other waits for Record the answer; one to a meeting or
//! an occurrence gone changes nothing; Exchange's are its server's.

use quatrelle_model::pim::LOCAL;
use quatrelle_model::{MessageKind, ical};

use super::arrival::{OWN, RILEY, arrive, arrive_all, body_comes, imap_session, look_again, on_server, sent};
use super::*;
use crate::Invite;

const ZOE: (&str, &str) = ("Zoe Park", "zoe@studio.example");
const SAM: (&str, &str) = ("Sam", "sam@studio.example");
/// A guest from outside the user's organisation.
const LEE: (&str, &str) = ("Lee", "lee@outside.example");
const MALLORY: (&str, &str) = ("Mallory", "mallory@elsewhere.example");
/// What a receiving server writes when the sender's domain doesn't vouch for the message.
const DMARC_FAILED: &str = "Authentication-Results: mx.studio.example; dmarc=fail header.from=studio.example\r\n";

/// The user's meeting in account `id` a day out, Zoe, Sam and Lee its guests (`weekly`: every
/// week, eight times); the meeting as kept. The invitations sent are let go.
fn meeting(s: &mut Session, id: &str, weekly: bool) -> CalEvent {
    let mut p = json!({"account": id, "summary": "Mix", "start": NOW + 86_400, "end": NOW + 90_000,
        "attendees": "Zoe Park <zoe@studio.example>, sam@studio.example, Lee <lee@outside.example>"});
    if weekly {
        p["repeat"] = json!("FREQ=WEEKLY;COUNT=8");
    }
    let uid = s.run("event.create", &p).unwrap()["uid"].as_str().unwrap().to_string();
    s.take_jobs();
    let own = master(s, id, &uid);
    assert_eq!(own.organizer.as_ref().map(|o| o.email.as_str()), Some(RILEY), "the user organizes it");
    own
}

/// The series of the meeting `uid` as kept in account `id`.
fn master(s: &Session, id: &str, uid: &str) -> CalEvent {
    s.pim[id].events.iter().find(|e| e.event.uid == uid && e.event.recurrence_id.is_none()).unwrap().event.clone()
}

/// `from`'s answer `stat` to `own`, as their program writes it: them alone among its guests.
fn reply(own: &CalEvent, from: (&str, &str), stat: &str) -> CalEvent {
    CalEvent {
        organizer: Some(Attendee { email: RILEY.into(), name: "Riley".into(), ..Default::default() }),
        attendees: vec![Attendee { email: from.1.into(), name: from.0.into(), partstat: stat.into(), ..Default::default() }],
        ..own.clone()
    }
}

/// `reply`, for the occurrence starting at `at` alone.
fn for_occurrence(reply: CalEvent, at: i64) -> CalEvent {
    let len = reply.end - reply.start;
    CalEvent { recurrence_id: Some(at), start: at, end: at + len, rrule: None, ..reply }
}

/// A message from `from` carrying `events` as an answer (`REPLY`), with `head` (whole header
/// lines) before its own header.
fn answer_mail(n: u32, from: (&str, &str), events: &[CalEvent], head: &str) -> Vec<u8> {
    answer_mail_at(n, from, events, head, NOW)
}

/// [`answer_mail`], written at `stamp` (its `DTSTAMP`).
fn answer_mail_at(n: u32, from: (&str, &str), events: &[CalEvent], head: &str, stamp: i64) -> Vec<u8> {
    let ics = ical::write(events, Some("REPLY"), stamp);
    let d = quatrelle_mime::Draft {
        to: vec![EmailAddress::new("Riley", RILEY)],
        subject: format!("Answer {n}"),
        body: "See the calendar.".into(),
        attachments: vec![quatrelle_mime::OutAttachment {
            name: "invite.ics".into(),
            mime: "text/calendar; method=REPLY".into(),
            data: ics.into_bytes(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let raw = quatrelle_mime::build(&d, &EmailAddress::new(from.0, from.1), NOW, &format!("<r{n}@x>")).unwrap();
    [head.as_bytes(), raw.as_slice()].concat()
}

/// What the meeting `uid` in account `id` says of `email`'s answer: on the series, or on the
/// occurrence at `at` (`None` when it has no copy of its own).
fn answer_of(s: &Session, id: &str, uid: &str, at: Option<i64>, email: &str) -> Option<String> {
    let part = s.pim[id].events.iter().find(|e| e.event.uid == uid && e.event.recurrence_id == at)?;
    part.event.attendees.iter().find(|a| a.email.eq_ignore_ascii_case(email)).map(|a| a.partstat.clone())
}

/// The message `key` opened, and its card.
fn card(s: &mut Session, key: &MessageKey) -> Invite {
    s.run("folder.open", &json!({"account": key.account, "folder": "INBOX"})).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.settle_whose();
    s.invite().expect("the answer's card")
}

fn in_inbox(s: &mut Session, key: &MessageKey) -> bool {
    s.folder_state(&key.account, "INBOX").messages.iter().any(|m| m.key == *key)
}

#[test]
fn a_guests_answer_is_recorded_as_it_arrives() {
    let (mut s, id) = imap_session("recorded-arrives", true);
    let own = meeting(&mut s, &id, false);
    let key = arrive(&mut s, &id, 1001, answer_mail(1, ZOE, &[reply(&own, ZOE, "ACCEPTED")], ""));
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("ACCEPTED"), "recorded without asking");
    assert_eq!(answer_of(&s, &id, &own.uid, None, SAM.1).as_deref(), Some("NEEDS-ACTION"), "Sam's left as it was");
    assert!(in_inbox(&mut s, &key), "the answer stays in the Inbox");
    assert_eq!(sent(&mut s), 0);
    // Its card says so, and Record the answer has nothing more to do.
    let inv = card(&mut s, &key);
    assert!(inv.recorded && inv.in_calendar && inv.problem.is_none(), "{inv:?}");
    assert_eq!(s.run("invite.apply", &json!({})).unwrap()["recorded"], "ACCEPTED");
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("ACCEPTED"));
    // She changes her mind; Sam answers too, in capitals.
    arrive(&mut s, &id, 1002, answer_mail(2, ZOE, &[reply(&own, ZOE, "DECLINED")], ""));
    arrive(&mut s, &id, 1003, answer_mail(3, ("Sam", "SAM@studio.example"), &[reply(&own, SAM, "tentative")], ""));
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("DECLINED"));
    assert_eq!(answer_of(&s, &id, &own.uid, None, SAM.1).as_deref(), Some("TENTATIVE"));
    // With the option off, an answer waits for Record the answer.
    s.run("calendar.processMeetings", &json!({"on": false})).unwrap();
    let key = arrive(&mut s, &id, 1004, answer_mail(4, ZOE, &[reply(&own, ZOE, "ACCEPTED")], ""));
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("DECLINED"), "off");
    assert!(!card(&mut s, &key).recorded);
    done(s);
}

#[test]
fn an_answer_from_someone_else_waits() {
    let (mut s, id) = imap_session("recorded-else", true);
    let own = meeting(&mut s, &id, false);
    // Mallory's message saying Zoe declines.
    let key = arrive(&mut s, &id, 1001, answer_mail(1, MALLORY, &[reply(&own, ZOE, "DECLINED")], ""));
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("NEEDS-ACTION"), "not from Zoe");
    assert_eq!(card(&mut s, &key).problem, Some(InviteProblem::NotFromGuest));
    // Nor from another address of hers (an alias, a list): it waits.
    arrive(&mut s, &id, 1002, answer_mail(2, ("Zoe Park", "zoe.park@studio.example"), &[reply(&own, ZOE, "DECLINED")], ""));
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("NEEDS-ACTION"), "not from her address");
    // Mallory named as a guest in one part, Zoe in the series': Zoe's answer isn't taken from
    // him, as it arrives nor by Record the answer.
    let decoy = for_occurrence(reply(&own, MALLORY, "ACCEPTED"), own.start);
    let key = arrive(&mut s, &id, 1003, answer_mail(3, MALLORY, &[decoy, reply(&own, ZOE, "DECLINED")], ""));
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("NEEDS-ACTION"));
    let inv = card(&mut s, &key);
    assert!(!inv.recorded && inv.replier.is_none(), "{inv:?}");
    assert!(s.run("invite.apply", &json!({})).is_err());
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("NEEDS-ACTION"), "not by the button either");
    assert_eq!(sent(&mut s), 0);
    done(s);
}

#[test]
fn an_answer_to_an_older_version_waits() {
    let (mut s, id) = imap_session("recorded-older", true);
    let own = meeting(&mut s, &id, false);
    // The meeting changed since the version Zoe answers.
    if let Some(e) = s.pim_mut(&id).events.iter_mut().find(|e| e.event.uid == own.uid) {
        e.event.sequence = own.sequence + 2;
    }
    let older = CalEvent { sequence: own.sequence + 1, ..own.clone() };
    let key = arrive(&mut s, &id, 1001, answer_mail(1, ZOE, &[reply(&older, ZOE, "ACCEPTED")], ""));
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("NEEDS-ACTION"), "to an older version");
    let inv = card(&mut s, &key);
    assert!(!inv.recorded && inv.in_calendar && inv.problem.is_none(), "Record the answer offered: {inv:?}");
    // The same version is recorded.
    let now = CalEvent { sequence: own.sequence + 2, ..own.clone() };
    arrive(&mut s, &id, 1002, answer_mail(2, ZOE, &[reply(&now, ZOE, "TENTATIVE")], ""));
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("TENTATIVE"));
    done(s);
}

#[test]
fn an_answer_from_someone_not_invited_waits() {
    let (mut s, id) = imap_session("recorded-not-invited", true);
    let own = meeting(&mut s, &id, false);
    // Bo, the meeting forwarded to him: his answer waits.
    let bo = ("Bo", "bo@elsewhere.example");
    let key = arrive(&mut s, &id, 1001, answer_mail(1, bo, &[reply(&own, bo, "ACCEPTED")], ""));
    assert_eq!(answer_of(&s, &id, &own.uid, None, bo.1), None, "not added without asking");
    let inv = card(&mut s, &key);
    assert!(!inv.recorded && inv.in_calendar && inv.problem.is_none(), "{inv:?}");
    // Added when the user records it.
    s.run("invite.apply", &json!({})).unwrap();
    assert_eq!(answer_of(&s, &id, &own.uid, None, bo.1).as_deref(), Some("ACCEPTED"));
    assert!(card(&mut s, &key).recorded);
    done(s);
}

#[test]
fn a_delegated_answer_waits() {
    let (mut s, id) = imap_session("recorded-delegated", true);
    let own = meeting(&mut s, &id, false);
    arrive(&mut s, &id, 1001, answer_mail(1, ZOE, &[reply(&own, ZOE, "DELEGATED")], ""));
    arrive(&mut s, &id, 1002, answer_mail(2, ZOE, &[reply(&own, ZOE, "")], ""));
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("NEEDS-ACTION"), "not a plain answer");
    done(s);
}

#[test]
fn a_doubtful_sender_waits() {
    let (mut s, id) = imap_session("recorded-doubtful", true);
    let own = meeting(&mut s, &id, false);
    // Her name shows another address than the one it came from.
    let shown = ("ana@soundlab.example", ZOE.1);
    arrive(&mut s, &id, 1001, answer_mail(1, shown, &[reply(&own, ZOE, "DECLINED")], ""));
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("NEEDS-ACTION"), "the name shows another address");
    // Her domain doesn't vouch for it: someone else may have written her address.
    arrive(&mut s, &id, 1002, answer_mail(2, ZOE, &[reply(&own, ZOE, "DECLINED")], DMARC_FAILED));
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("NEEDS-ACTION"), "not confirmed");
    // Nor a stranger's, the sender check knowing nothing of them.
    let key = arrive(&mut s, &id, 1003, answer_mail(3, LEE, &[reply(&own, LEE, "DECLINED")], DMARC_FAILED));
    assert_eq!(answer_of(&s, &id, &own.uid, None, LEE.1).as_deref(), Some("NEEDS-ACTION"), "not confirmed either");
    assert!(!card(&mut s, &key).recorded);
    // Lee's own, confirmed, is recorded.
    arrive(&mut s, &id, 1004, answer_mail(4, LEE, &[reply(&own, LEE, "ACCEPTED")], ""));
    assert_eq!(answer_of(&s, &id, &own.uid, None, LEE.1).as_deref(), Some("ACCEPTED"));
    done(s);
}

#[test]
fn an_answer_for_one_occurrence_changes_that_one() {
    let (mut s, id) = imap_session("recorded-occurrence", true);
    let own = meeting(&mut s, &id, true);
    let week2 = own.start + 2 * WEEK;
    let key = arrive(&mut s, &id, 1001, answer_mail(1, ZOE, &[for_occurrence(reply(&own, ZOE, "DECLINED"), week2)], ""));
    assert_eq!(answer_of(&s, &id, &own.uid, Some(week2), ZOE.1).as_deref(), Some("DECLINED"), "that occurrence");
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("NEEDS-ACTION"), "the series as it was");
    let parts: Vec<&StoredEvent> = s.pim[&id].events.iter().filter(|e| e.event.uid == own.uid).collect();
    assert_eq!(parts.len(), 2, "the series and that occurrence");
    let week = parts.iter().find(|e| e.event.recurrence_id == Some(week2)).unwrap();
    assert_eq!((week.event.start, week.event.rrule.as_deref(), week.calendar.as_str()), (week2, None, LOCAL));
    assert!(card(&mut s, &key).recorded);
    // Her next answer to it changes that copy.
    arrive(&mut s, &id, 1002, answer_mail(2, ZOE, &[for_occurrence(reply(&own, ZOE, "ACCEPTED"), week2)], ""));
    assert_eq!(answer_of(&s, &id, &own.uid, Some(week2), ZOE.1).as_deref(), Some("ACCEPTED"));
    assert_eq!(s.pim[&id].events.iter().filter(|e| e.event.uid == own.uid).count(), 2);
    assert_eq!(sent(&mut s), 0);
    done(s);
}

#[test]
fn an_answer_to_a_meeting_gone_changes_nothing() {
    let (mut s, id) = imap_session("recorded-gone", true);
    // An occurrence taken out of the series, and one the series never had.
    let own = meeting(&mut s, &id, true);
    let week3 = own.start + 3 * WEEK;
    s.run("event.delete", &json!({"uid": own.uid, "occurrence": week3})).unwrap();
    s.take_jobs();
    let key = arrive(&mut s, &id, 1001, answer_mail(1, ZOE, &[for_occurrence(reply(&own, ZOE, "ACCEPTED"), week3)], ""));
    let odd = own.start + 86_400;
    arrive(&mut s, &id, 1002, answer_mail(2, ZOE, &[for_occurrence(reply(&own, ZOE, "ACCEPTED"), odd)], ""));
    assert_eq!(s.pim[&id].events.iter().filter(|e| e.event.uid == own.uid).count(), 1, "no occurrence made");
    assert!(!master(&s, &id, &own.uid).exdates.is_empty(), "still taken out");
    let inv = card(&mut s, &key);
    assert!(!inv.in_calendar && !inv.recorded, "nothing to do: {inv:?}");
    assert!(s.run("invite.apply", &json!({})).is_err());
    assert_eq!(s.pim[&id].events.iter().filter(|e| e.event.uid == own.uid).count(), 1);
    // The meeting deleted: an answer to it doesn't bring it back.
    let gone = meeting(&mut s, &id, false);
    s.run("event.delete", &json!({"uid": gone.uid})).unwrap();
    s.take_jobs();
    let key = arrive(&mut s, &id, 1003, answer_mail(3, ZOE, &[reply(&gone, ZOE, "ACCEPTED")], ""));
    assert!(!s.pim[&id].events.iter().any(|e| e.event.uid == gone.uid), "not back");
    let inv = card(&mut s, &key);
    assert!(!inv.in_calendar && !inv.recorded, "{inv:?}");
    assert_eq!(sent(&mut s), 0);
    done(s);
}

#[test]
fn an_answer_to_someone_elses_meeting_changes_nothing() {
    let (mut s, id) = imap_session("recorded-theirs", true);
    // Ana's meeting, the user and Zoe her guests, in the calendar as it arrived.
    let theirs = CalEvent {
        uid: "theirs@soundlab.example".into(),
        summary: "Grade review".into(),
        start: NOW + 86_400,
        end: NOW + 90_000,
        organizer: Some(Attendee { email: ANA.1.into(), name: ANA.0.into(), ..Default::default() }),
        attendees: vec![
            Attendee { email: RILEY.into(), partstat: "NEEDS-ACTION".into(), rsvp: true, ..Default::default() },
            Attendee { email: ZOE.1.into(), name: ZOE.0.into(), partstat: "NEEDS-ACTION".into(), rsvp: true, ..Default::default() },
        ],
        ..Default::default()
    };
    s.pim_mut(&id).events.push(StoredEvent { calendar: LOCAL.into(), event: theirs.clone(), ..Default::default() });
    // Zoe's answer, copied to the user: Ana's to record.
    let answer = CalEvent { organizer: theirs.organizer.clone(), ..reply(&theirs, ZOE, "ACCEPTED") };
    arrive(&mut s, &id, 1001, answer_mail(2, ZOE, &[answer], ""));
    assert_eq!(answer_of(&s, &id, &theirs.uid, None, ZOE.1).as_deref(), Some("NEEDS-ACTION"), "not the user's meeting");
    done(s);
}

#[test]
fn answers_on_exchange_are_left_to_the_server() {
    for graph in [false, true] {
        let (mut s, id) = imap_session(&format!("recorded-exchange-{graph}"), true);
        let own = meeting(&mut s, &id, false);
        if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == id) {
            if graph {
                a.config.graph = Some("https://graph.microsoft.com/v1.0".into());
            } else {
                a.config.ews = Some("https://mail.studio.example/EWS/Exchange.asmx".into());
            }
        }
        arrive(&mut s, &id, 1001, answer_mail(1, ZOE, &[reply(&own, ZOE, "ACCEPTED")], ""));
        let raw = answer_mail(2, SAM, &[reply(&own, SAM, "DECLINED")], "");
        arrive_all(&mut s, &id, &[(1002, raw)], false, MessageKind::MeetingDeclined);
        assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("NEEDS-ACTION"), "the server records it");
        assert_eq!(answer_of(&s, &id, &own.uid, None, SAM.1).as_deref(), Some("NEEDS-ACTION"));
        assert!(s.arrived_invites.is_empty());
        assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::FetchBody { .. } | Job::Send { .. })), "nothing asked for, nothing sent");
        done(s);
    }
}

/// What a sync of the calendars on the server at `OWN` (which schedules) said: what it stored, and
/// its copies read again.
fn synced(s: &mut Session, id: &str, pushed: Vec<StoredEvent>, events: Vec<StoredEvent>) {
    let sync = DavSync {
        caldav_home: Some("https://dav.example.org/cal/riley/".into()),
        calendars: Some(vec![CalendarInfo { id: OWN.into(), name: "Personal".into(), ctag: "1".into(), ..Default::default() }]),
        synced_calendars: vec![OWN.into()],
        events,
        pushed_events: pushed,
        auto_schedule: Some(true),
        checked: NOW,
        ..Default::default()
    };
    s.apply(Event::DavSynced { account: id.into(), sync: Box::new(sync) });
}

/// The server stored the meeting `uid` as it was sent, and its copy is read again.
fn stored(s: &mut Session, id: &str, uid: &str) {
    let href = format!("{OWN}{uid}.ics");
    let mine: Vec<StoredEvent> = s.pim[id].events.iter().filter(|e| e.event.uid == uid).cloned().collect();
    let pushed: Vec<StoredEvent> = mine.iter().map(|e| StoredEvent { href: href.clone(), etag: "\"2\"".into(), dirty: false, ..e.clone() }).collect();
    let read = pushed.iter().map(|e| StoredEvent { calendar: OWN.into(), ..e.clone() }).collect();
    synced(s, id, pushed, read);
}

#[test]
fn nothing_is_sent_when_an_answer_is_recorded() {
    // On this computer's calendar: recorded, nothing sent, nothing to sync.
    let (mut s, id) = imap_session("recorded-quiet-local", true);
    let own = meeting(&mut s, &id, false);
    arrive(&mut s, &id, 1001, answer_mail(1, ZOE, &[reply(&own, ZOE, "ACCEPTED")], ""));
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("ACCEPTED"));
    assert!(s.take_jobs().iter().all(|j| !matches!(j, Job::Send { .. } | Job::SyncDav { .. })), "nothing to send or sync");
    done(s);

    // On a calendar server that schedules: the meeting stored there, its invitations gone.
    let (mut s, id) = imap_session("recorded-quiet-server", false);
    on_server(&mut s, &id, Some(OWN), true, Vec::new());
    let own = meeting(&mut s, &id, false);
    stored(&mut s, &id, &own.uid);
    assert!(sent(&mut s) > 0, "the invitations, once the server has the meeting");
    arrive(&mut s, &id, 1001, answer_mail(1, ZOE, &[reply(&own, ZOE, "ACCEPTED")], ""));
    let part = s.pim[&id].events.iter().find(|e| e.event.uid == own.uid).unwrap().clone();
    assert!(part.dirty && part.calendar == OWN, "to write on the server");
    let jobs = s.take_jobs();
    assert!(jobs.iter().any(|j| matches!(j, Job::SyncDav { .. })), "written on the server");
    assert!(!jobs.iter().any(|j| matches!(j, Job::Send { .. })), "nothing mailed: {jobs:?}");
    // The server took it: still nothing sent.
    stored(&mut s, &id, &own.uid);
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("ACCEPTED"));
    assert_eq!(sent(&mut s), 0);
    done(s);
}

/// Upstream #473: an IMAP sync lists a folder's new mail before it downloads the newest messages'
/// text, and says nothing of each one it downloads, only that the folder changed again. An answer
/// listed before its text came is recorded once the folder changes with its text there.
#[test]
fn an_answer_whose_body_comes_after_it_is_recorded() {
    let (mut s, id) = imap_session("recorded-body-later", true);
    let own = meeting(&mut s, &id, true);
    let raw = answer_mail(1, ZOE, &[reply(&own, ZOE, "ACCEPTED")], "");
    let key = arrive_all(&mut s, &id, &[(1001, raw.clone())], false, MessageKind::Unknown).remove(0);
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("NEEDS-ACTION"), "nothing to read yet");
    // A plain message's text first: the folder changes, the answer still waits.
    arrive(&mut s, &id, 1002, b"From: Sam <sam@studio.example>\r\nSubject: Lunch\r\n\r\nNoon?\r\n".to_vec());
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("NEEDS-ACTION"));
    // Then its own, written by the sync as it downloads the newest: the folder changes again.
    s.store.as_ref().unwrap().write_body(&key, &raw).unwrap();
    look_again(&mut s, &id);
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("ACCEPTED"), "recorded");
    done(s);
}

/// Zoe accepts, then declines a minute later; their sources come the other way round: her
/// decline stands. Her acceptance sent again later changes nothing; a newer answer does.
#[test]
fn an_older_answer_coming_later_changes_nothing() {
    let (mut s, id) = imap_session("recorded-order", true);
    let own = meeting(&mut s, &id, false);
    let accept = answer_mail_at(1, ZOE, &[reply(&own, ZOE, "ACCEPTED")], "", NOW + 60);
    let decline = answer_mail_at(2, ZOE, &[reply(&own, ZOE, "DECLINED")], "", NOW + 120);
    let keys = arrive_all(&mut s, &id, &[(1001, accept.clone()), (1002, decline.clone())], false, MessageKind::Unknown);
    body_comes(&mut s, &keys[1], &decline);
    body_comes(&mut s, &keys[0], &accept);
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("DECLINED"), "her latest");
    arrive(&mut s, &id, 1003, accept);
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("DECLINED"), "an old one sent again");
    arrive(&mut s, &id, 1004, answer_mail_at(4, ZOE, &[reply(&own, ZOE, "TENTATIVE")], "", NOW + 180));
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("TENTATIVE"), "a newer one");
    assert_eq!(sent(&mut s), 0);
    done(s);
}

/// The user's meeting published as well in a calendar they subscribe to: a guest's answer is
/// recorded in the user's own copy, the published one left as it was.
#[test]
fn an_answer_leaves_a_calendar_not_the_users_alone() {
    let (mut s, id) = imap_session("recorded-web", true);
    let own = meeting(&mut s, &id, false);
    let web = quatrelle_model::pim::web_calendar_id("https://team.example/calendar.ics");
    let published = StoredEvent { calendar: web, href: "w1".into(), event: own.clone(), ..Default::default() };
    s.pim_mut(&id).events.push(published.clone());
    let key = arrive(&mut s, &id, 1001, answer_mail(1, ZOE, &[reply(&own, ZOE, "ACCEPTED")], ""));
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("ACCEPTED"));
    assert!(s.pim[&id].events.contains(&published), "the published one as it was");
    card(&mut s, &key);
    s.run("invite.apply", &json!({})).unwrap();
    assert!(s.pim[&id].events.contains(&published), "by hand too");
    done(s);
}

/// On Exchange, Record the answer leaves the answer to the server: the calendar is read again,
/// nothing is made here. And by hand, only a plain answer is recorded.
#[test]
fn recording_by_hand_is_the_servers_on_exchange_and_plain_answers_only() {
    let (mut s, id) = imap_session("recorded-hand-exchange", true);
    let own = meeting(&mut s, &id, true);
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == id) {
        a.config.ews = Some("https://mail.studio.example/EWS/Exchange.asmx".into());
    }
    let week2 = own.start + 2 * WEEK;
    let key = arrive(&mut s, &id, 1001, answer_mail(1, ZOE, &[for_occurrence(reply(&own, ZOE, "DECLINED"), week2)], ""));
    card(&mut s, &key);
    s.take_jobs();
    let before = s.pim[&id].events.clone();
    s.run("invite.apply", &json!({})).unwrap();
    assert_eq!(s.pim[&id].events, before, "nothing made here");
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::SyncDav { .. })), "the calendar read again");
    done(s);

    let (mut s, id) = imap_session("recorded-hand-plain", true);
    let own = meeting(&mut s, &id, false);
    let key = arrive(&mut s, &id, 1001, answer_mail(1, ZOE, &[reply(&own, ZOE, "DELEGATED")], ""));
    card(&mut s, &key);
    assert!(s.run("invite.apply", &json!({})).is_err());
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("NEEDS-ACTION"), "not a plain answer");
    done(s);
}

/// A new title makes no new version of the meeting: an answer to the one before is recorded. A
/// move does: one to the version before waits.
#[test]
fn an_answer_to_the_version_before_a_new_title_is_recorded() {
    let (mut s, id) = imap_session("recorded-title", true);
    let own = meeting(&mut s, &id, false);
    s.run("event.update", &json!({"uid": own.uid, "summary": "Mix, room 4"})).unwrap();
    assert_eq!(master(&s, &id, &own.uid).sequence, own.sequence, "the same version");
    s.take_jobs();
    arrive(&mut s, &id, 1001, answer_mail(1, ZOE, &[reply(&own, ZOE, "ACCEPTED")], ""));
    assert_eq!(answer_of(&s, &id, &own.uid, None, ZOE.1).as_deref(), Some("ACCEPTED"));
    s.run("event.update", &json!({"uid": own.uid, "start": NOW + 2 * 86_400, "end": NOW + 2 * 86_400 + 3600})).unwrap();
    assert_eq!(master(&s, &id, &own.uid).sequence, own.sequence + 1, "a new version");
    s.take_jobs();
    arrive(&mut s, &id, 1002, answer_mail(2, SAM, &[reply(&own, SAM, "ACCEPTED")], ""));
    assert_eq!(answer_of(&s, &id, &own.uid, None, SAM.1).as_deref(), Some("NEEDS-ACTION"), "for the time before");
    done(s);
}
