// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: what a meeting message arriving can't do, whoever wrote it. The user's own
//! meeting doesn't change from the mail; an update or a cancellation its sender's domain doesn't
//! vouch for changes nothing; a copy in a calendar that isn't the user's is left alone; one
//! message brings in so many parts at most, and a message or a calendar too big isn't read; a
//! cancellation come before its invitation isn't lost; an update that moves the meeting asks for
//! the answer again, one that doesn't keeps the occurrences changed on their own.

use super::*;

/// What a receiving server writes when the sender's domain doesn't vouch for the message.
const DMARC_FAILED: &str = "Authentication-Results: mx.studio.example; dmarc=fail header.from=soundlab.example\r\n";

/// [`message`], with `head` (whole header lines) before its own header.
fn message_with(n: u32, from: &str, method: &str, events: &[CalEvent], head: &str) -> Vec<u8> {
    [head.as_bytes(), message(n, from, method, events).as_slice()].concat()
}

/// The message `key` opened: its card.
fn card(s: &mut Session, id: &str, key: &MessageKey) -> crate::Invite {
    s.run("folder.open", &json!({"account": id, "folder": "INBOX"})).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.invite().expect("its card")
}

/// Ana's weekly meeting `uid` at version `sequence`, with its first `changed` occurrences after
/// the first moved an hour later on their own.
fn weekly(uid: &str, sequence: u32, changed: i64) -> Vec<CalEvent> {
    let series = CalEvent { rrule: Some("FREQ=WEEKLY".into()), ..meeting(uid, sequence, "Weekly") };
    let len = series.end - series.start;
    let mut all = vec![series.clone()];
    for i in 1..=changed {
        let at = series.start + i * WEEK;
        all.push(CalEvent { recurrence_id: Some(at), rrule: None, start: at + 3600, end: at + 3600 + len, ..series.clone() });
    }
    all
}

/// Someone writing the user's own address as the sender, with a newer version naming another
/// organizer, neither changes nor calls off a meeting the user organizes: not as it arrives, nor
/// by hand.
#[test]
fn the_users_own_meeting_doesnt_change_from_the_mail() {
    let (mut s, id) = imap_session("arrival-own-meeting", true);
    let made = s.run(
        "event.create",
        &json!({"account": id, "summary": "Mix", "start": NOW + 86_400, "end": NOW + 90_000, "attendees": format!("Ana Exemple <{}>", ANA.1)}),
    );
    let uid = made.unwrap()["uid"].as_str().unwrap().to_string();
    s.take_jobs();
    let own = copies(&s, &id, &uid);
    assert_eq!(own[0].event.organizer.as_ref().map(|o| o.email.as_str()), Some(RILEY), "the user organizes it");
    let mut forged = own[0].event.clone();
    forged.sequence += 5;
    (forged.start, forged.end) = (forged.start + 3600, forged.end + 3600);
    forged.organizer = Some(Attendee { email: MALLORY.into(), ..Default::default() });
    forged.attendees.push(Attendee { email: RILEY.into(), partstat: "NEEDS-ACTION".into(), rsvp: true, ..Default::default() });
    let update = arrive(&mut s, &id, 1001, message(1, RILEY, "REQUEST", &[forged.clone()]));
    assert_eq!(copies(&s, &id, &uid), own, "not changed");
    let cancel = arrive(&mut s, &id, 1002, message(2, RILEY, "CANCEL", &[CalEvent { sequence: forged.sequence + 1, ..forged }]));
    assert_eq!(copies(&s, &id, &uid), own, "not called off");
    assert_eq!(card(&mut s, &id, &update).problem, Some(InviteProblem::NotFromOrganizer));
    assert!(s.run("invite.respond", &json!({"answer": "accepted"})).is_err());
    assert_eq!(card(&mut s, &id, &cancel).problem, Some(InviteProblem::NotFromOrganizer));
    assert!(s.run("invite.apply", &json!({})).is_err());
    assert_eq!(copies(&s, &id, &uid), own, "nor by hand");
    assert_eq!(sent(&mut s), 0);
    done(s);
}

/// An update or a cancellation from the organizer's address that their domain disowns changes
/// nothing as it arrives; its card stays, to take it by hand. A new invitation still comes in.
#[test]
fn an_update_or_cancellation_its_domain_disowns_changes_nothing() {
    let (mut s, id) = imap_session("arrival-doubtful", true);
    let uid = "doubt@soundlab.example";
    let key = arrive(&mut s, &id, 1001, message(1, ANA.1, "REQUEST", &[meeting(uid, 0, "Grade review")]));
    answers(&mut s, &id, &key, "accepted");
    s.take_jobs();
    let before = copies(&s, &id, uid);
    let mut moved = meeting(uid, 1, "Grade review, elsewhere");
    (moved.start, moved.end) = (moved.start + 3600, moved.end + 3600);
    let update = arrive(&mut s, &id, 1002, message_with(2, ANA.1, "REQUEST", &[moved], DMARC_FAILED));
    assert_eq!(copies(&s, &id, uid), before, "not moved");
    arrive(&mut s, &id, 1003, message_with(3, ANA.1, "CANCEL", &[meeting(uid, 2, "Grade review")], DMARC_FAILED));
    assert_eq!(copies(&s, &id, uid), before, "not called off");
    let inv = card(&mut s, &id, &update);
    assert!(inv.in_calendar && inv.problem.is_none(), "still the user's to take: {inv:?}");
    let new = "new@soundlab.example";
    arrive(&mut s, &id, 1004, message_with(4, ANA.1, "REQUEST", &[meeting(new, 0, "Mixing")], DMARC_FAILED));
    assert_eq!(copies(&s, &id, new).len(), 1, "a new one replaces nothing");
    assert_eq!(sent(&mut s), 0);
    done(s);
}

/// A meeting published in a calendar the user subscribes to (not theirs): the invitation still
/// makes the user's own copy, its update and its cancellation change that one, and the published
/// one stays as it was.
#[test]
fn a_copy_in_a_calendar_not_the_users_is_left_alone() {
    let (mut s, id) = imap_session("arrival-web", true);
    let uid = "web@soundlab.example";
    let web = quatrelle_model::pim::web_calendar_id("https://team.example/calendar.ics");
    let published = StoredEvent { calendar: web, href: "w1".into(), event: meeting(uid, 0, "Grade review"), ..Default::default() };
    s.pim_mut(&id).events.push(published.clone());
    let mine = |s: &Session| copies(s, &id, uid).into_iter().filter(|e| e.calendar == LOCAL).collect::<Vec<_>>();
    arrive(&mut s, &id, 1001, message(1, ANA.1, "REQUEST", &[meeting(uid, 0, "Grade review")]));
    assert_eq!(mine(&s).len(), 1, "the user's own copy");
    assert!(ical::is_guest_copy(&mine(&s)[0].event));
    arrive(&mut s, &id, 1002, message(2, ANA.1, "REQUEST", &[meeting(uid, 1, "Grade review, room 4")]));
    assert_eq!(mine(&s)[0].event.summary, "Grade review, room 4");
    assert!(copies(&s, &id, uid).contains(&published), "the published one as it was");
    arrive(&mut s, &id, 1003, message(3, ANA.1, "CANCEL", &[meeting(uid, 2, "Grade review")]));
    assert!(mine(&s).is_empty(), "never answered: gone");
    assert_eq!(copies(&s, &id, uid), std::slice::from_ref(&published));
    assert!(s.pim[&id].deleted.is_empty());
    done(s);
}

/// One message names thousands of occurrences: nothing is taken, as it arrives or by hand. Fifty
/// are.
#[test]
fn one_message_brings_so_many_parts_at_most() {
    let (mut s, id) = imap_session("arrival-parts", true);
    let many = arrive(&mut s, &id, 1001, message(1, ANA.1, "REQUEST", &weekly("many@soundlab.example", 0, 5000)));
    assert!(copies(&s, &id, "many@soundlab.example").is_empty(), "too many: nothing taken");
    card(&mut s, &id, &many);
    assert!(s.run("invite.respond", &json!({"answer": "accepted"})).is_err());
    assert!(copies(&s, &id, "many@soundlab.example").is_empty(), "nor by hand");
    arrive(&mut s, &id, 1002, message(2, ANA.1, "REQUEST", &weekly("some@soundlab.example", 0, 50)));
    assert_eq!(copies(&s, &id, "some@soundlab.example").len(), 51);
    done(s);
}

/// A message too big to look through as it arrives, and a calendar too big to read: neither is
/// taken.
#[test]
fn a_message_or_a_calendar_too_big_is_not_read() {
    let (mut s, id) = imap_session("arrival-big", true);
    let mut wordy = meeting("wordy@soundlab.example", 0, "Wordy");
    wordy.description = "Notes. ".repeat(700_000);
    arrive(&mut s, &id, 1001, message(1, ANA.1, "REQUEST", &[wordy]));
    assert!(copies(&s, &id, "wordy@soundlab.example").is_empty(), "a calendar of more than 4 MiB");
    let ics = ical::write(&[meeting("heavy@soundlab.example", 0, "Heavy")], Some("REQUEST"), NOW);
    let file =
        |name: &str, mime: &str, data: Vec<u8>| quatrelle_mime::OutAttachment { name: name.into(), mime: mime.into(), data, ..Default::default() };
    let d = quatrelle_mime::Draft {
        to: vec![EmailAddress::new("Riley", RILEY)],
        subject: "Heavy".into(),
        body: "See the calendar.".into(),
        attachments: vec![file("invite.ics", "text/calendar; method=REQUEST", ics.into_bytes()), file("take.wav", "audio/wav", vec![7; 9 << 20])],
        ..Default::default()
    };
    let raw = quatrelle_mime::build(&d, &EmailAddress::new("", ANA.1), NOW, "<heavy@x>").unwrap();
    arrive(&mut s, &id, 1002, raw);
    assert!(copies(&s, &id, "heavy@soundlab.example").is_empty(), "a message of more than 8 MiB");
    done(s);
}

/// On a server that schedules, an invitation waits for the next sync of the calendars: its
/// cancellation coming meanwhile still calls it off.
#[test]
fn a_cancellation_come_while_its_invitation_waits_counts() {
    let (mut s, id) = imap_session("arrival-cancel-waiting", false);
    on_server(&mut s, &id, Some(OWN), true, Vec::new());
    s.take_jobs();
    let uid = "off@soundlab.example";
    arrive(&mut s, &id, 1001, message(1, ANA.1, "REQUEST", &[meeting(uid, 0, "Review")]));
    arrive(&mut s, &id, 1002, message(2, ANA.1, "CANCEL", &[meeting(uid, 1, "Review")]));
    assert_eq!(s.waiting_calendars.len(), 1);
    on_server(&mut s, &id, Some(OWN), true, Vec::new());
    assert!(copies(&s, &id, uid).is_empty(), "called off before it was put there");
    assert!(s.waiting_calendars.is_empty());
    assert_eq!(sent(&mut s), 0);
    done(s);
}

/// A cancellation read before its invitation (their sources downloaded the other way round): the
/// invitation isn't put in the calendar, nor the occurrence called off. One sent again since, newer,
/// is; a stranger's or a disowned cancellation keeps nothing out.
#[test]
fn a_cancellation_read_before_its_invitation_counts() {
    let (mut s, id) = imap_session("arrival-cancel-first", true);
    let uid = "first@soundlab.example";
    let (invite, cancel) = (message(1, ANA.1, "REQUEST", &[meeting(uid, 0, "Mixing")]), message(2, ANA.1, "CANCEL", &[meeting(uid, 1, "Mixing")]));
    let keys = arrive_all(&mut s, &id, &[(1001, invite.clone()), (1002, cancel.clone())], false, MessageKind::Unknown);
    body_comes(&mut s, &keys[1], &cancel);
    body_comes(&mut s, &keys[0], &invite);
    assert!(copies(&s, &id, uid).is_empty(), "the cancellation read first still counts");
    arrive(&mut s, &id, 1003, message(3, ANA.1, "REQUEST", &[meeting(uid, 2, "Mixing again")]));
    assert_eq!(copies(&s, &id, uid).len(), 1, "invited again since");

    let series = weekly("series@soundlab.example", 0, 0);
    let second = series[0].start + WEEK;
    let off = CalEvent { recurrence_id: Some(second), rrule: None, start: second, end: second + 3600, sequence: 1, ..series[0].clone() };
    arrive(&mut s, &id, 1004, message(4, ANA.1, "CANCEL", &[off]));
    arrive(&mut s, &id, 1005, message(5, ANA.1, "REQUEST", &series));
    let c = copies(&s, &id, "series@soundlab.example");
    assert!(c.len() == 1 && c[0].event.exdates.contains(&second), "the second called off: {c:?}");

    let kept = "kept@soundlab.example";
    arrive(&mut s, &id, 1006, message(6, MALLORY, "CANCEL", &[meeting(kept, 1, "Kept")]));
    arrive(&mut s, &id, 1007, message_with(7, ANA.1, "CANCEL", &[meeting(kept, 1, "Kept")], DMARC_FAILED));
    arrive(&mut s, &id, 1008, message(8, ANA.1, "REQUEST", &[meeting(kept, 0, "Kept")]));
    assert_eq!(copies(&s, &id, kept).len(), 1, "neither counts");
    done(s);
}

/// An update that moves the meeting asks the user to answer again, as Outlook has it.
#[test]
fn an_update_moving_the_meeting_asks_for_the_answer_again() {
    let (mut s, id) = imap_session("arrival-moved", true);
    let uid = "moved@soundlab.example";
    let key = arrive(&mut s, &id, 1001, message(1, ANA.1, "REQUEST", &[meeting(uid, 0, "Grade review")]));
    answers(&mut s, &id, &key, "accepted");
    s.take_jobs();
    let mut moved = meeting(uid, 1, "Grade review");
    (moved.start, moved.end) = (moved.start + 3600, moved.end + 3600);
    arrive(&mut s, &id, 1002, message(2, ANA.1, "REQUEST", &[moved]));
    let c = copies(&s, &id, uid);
    assert_eq!((c.len(), c[0].event.start, answer(&c[0]).as_str()), (1, NOW + 86_400 + 3600, "NEEDS-ACTION"));
    assert_eq!(sent(&mut s), 0);
    done(s);
}

/// A series sent again with a new title only, without its changed occurrence: that one stays. The
/// series moved, its days are others: it goes.
#[test]
fn an_update_keeps_the_occurrences_changed_unless_the_series_moves() {
    let (mut s, id) = imap_session("arrival-exceptions", true);
    let uid = "series@soundlab.example";
    let parts = weekly(uid, 0, 1);
    arrive(&mut s, &id, 1001, message(1, ANA.1, "REQUEST", &parts));
    assert_eq!(copies(&s, &id, uid).len(), 2);
    let renamed = CalEvent { sequence: 1, summary: "Weekly sync".into(), ..parts[0].clone() };
    arrive(&mut s, &id, 1002, message(2, ANA.1, "REQUEST", std::slice::from_ref(&renamed)));
    let c = copies(&s, &id, uid);
    assert_eq!(c.len(), 2, "the changed occurrence stays: {c:?}");
    assert!(c.iter().any(|e| e.event.recurrence_id.is_none() && e.event.summary == "Weekly sync"));
    let moved = CalEvent { sequence: 2, start: renamed.start + 1800, end: renamed.end + 1800, ..renamed };
    arrive(&mut s, &id, 1003, message(3, ANA.1, "REQUEST", &[moved]));
    assert_eq!(copies(&s, &id, uid).len(), 1, "moved with its series: gone");
    done(s);
}
