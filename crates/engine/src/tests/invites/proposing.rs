// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a new time proposed for a meeting the user is invited to (issue #238, iTIP's
//! `COUNTER`), with a tentative answer or a decline. Mailed to the organizer from IMAP, CalDAV
//! and calendars kept here, with no answer mailed besides; on Exchange the server keeps the
//! answer quiet and the proposal is mailed; Microsoft 365 takes it with the answer. Every refusal
//! (an organizer who takes none, one's own meeting, an end before the start, a time out of what a
//! calendar holds) comes before anything is answered or sent (adapted from upstream 99f5be2f,
//! 662a46ba). The servers' halves are in `net` (`fake_ews/tests/answers.rs`,
//! `fake_graph/tests/answers.rs`).

use quatrelle_model::ical::{self, ICalendar};
use quatrelle_model::pim::{Proposed, same_meeting};

use super::arrival::{OWN, RILEY, imap_session};
use super::forwarding::{UID, keep, mailed, mix_review, nothing_went, on_exchange, with_meeting};
use super::*;

/// Two hours after Ana's meeting starts (`mix_review`: tomorrow, an hour long).
const LATER: i64 = NOW + 86_400 + 7200;

fn propose(s: &mut Session, args: Value) -> Result<Value, CmdError> {
    s.run("invite.propose", &args)
}

/// The meeting Ana invites the user to, as her invitation has it: not answered yet.
fn invitation() -> CalEvent {
    let mut e = mix_review(RILEY);
    e.attendees = vec![me("NEEDS-ACTION")];
    e
}

/// The calendar of the message filed in the sample's Sent folder with `subject`.
fn filed(s: &Session, subject: &str) -> Option<ICalendar> {
    let st = s.store.as_ref()?.load_folder("sample", "Sent").ok()?;
    let m = st.messages.iter().find(|m| m.subject == subject)?;
    s.message_calendar(&m.key)
}

/// Whether the sample's Sent folder holds a message whose subject starts so.
fn filed_starting(s: &Session, head: &str) -> bool {
    s.store.as_ref().and_then(|st| st.load_folder("sample", "Sent").ok()).is_some_and(|st| st.messages.iter().any(|m| m.subject.starts_with(head)))
}

/// The user's answer in the account's copy of the meeting.
fn answer_kept(s: &Session, id: &str) -> String {
    s.pim[id]
        .events
        .iter()
        .find(|e| same_meeting(&e.event.uid, UID))
        .and_then(|e| e.event.attendees.first())
        .map(|a| a.partstat.clone())
        .unwrap_or_default()
}

/// Proposed from the calendar of an IMAP account: the organizer is mailed one `COUNTER` (the time
/// proposed, the user alone with their answer, her own organizer and version, no alarm, no
/// notes), and no `REPLY`; the answer is in the calendar, the meeting where she has it. Proposed
/// from her invitation open in a calendar kept here: the same, filed in Sent.
#[test]
fn a_new_time_is_proposed_by_mail() {
    let (mut s, id) = with_meeting("propose-mail");
    let r = propose(&mut s, json!({"uid": UID, "start": LATER, "end": LATER + 1800})).unwrap();
    assert_eq!((r["answer"].as_str(), r["mailed"].as_bool(), r["byServer"].as_bool()), (Some("TENTATIVE"), Some(true), Some(false)));
    let jobs = s.take_jobs();
    assert_eq!(jobs.iter().filter(|j| matches!(j, Job::Send { .. })).count(), 1, "the proposal alone, no answer besides");
    let sent = mailed(&jobs);
    let c = &sent[0];
    assert_eq!((c.account.as_str(), c.from.as_str()), (id.as_str(), RILEY));
    assert_eq!(c.recipients, [ANA.1]);
    assert_eq!(c.subject, "New time proposed: Mix review");
    assert!(c.text.contains("proposes a new time for Mix review"), "{}", c.text);
    assert_eq!(c.calendar.method.as_deref(), Some("COUNTER"));
    let [e] = c.calendar.events.as_slice() else { panic!("one part: {}", c.ics) };
    assert_eq!((e.uid.as_str(), e.start, e.end, e.sequence), (UID, LATER, LATER + 1800, 2));
    assert_eq!(e.organizer.as_ref().map(|o| o.email.as_str()), Some(ANA.1));
    let guests: Vec<(&str, &str)> = e.attendees.iter().map(|a| (a.email.as_str(), a.partstat.as_str())).collect();
    assert_eq!(guests, [(RILEY, "TENTATIVE")]);
    assert!(e.description.is_empty() && !c.ics.contains("VALARM") && !c.ics.contains("METHOD:REPLY"), "{}", c.ics);
    let kept = &s.pim[&id].events[0];
    assert_eq!(answer_kept(&s, &id), "TENTATIVE");
    assert_eq!((kept.event.start, kept.event.end), (NOW + 86_400, NOW + 86_400 + 3600), "the meeting doesn't move");
    assert!(kept.respond.is_none() && kept.proposed.is_none(), "no server answers for it");
    done(s);

    let mut s = sample_session("propose-open");
    deliver(&mut s, 1, ANA, "REQUEST", &[invitation()], NOW);
    let r = propose(&mut s, json!({"start": LATER})).unwrap();
    assert_eq!((r["uid"].as_str(), r["mailed"].as_bool()), (Some(UID), Some(true)));
    let cal = filed(&s, "New time proposed: Mix review").expect("the proposal, filed in Sent");
    assert_eq!(cal.method.as_deref(), Some("COUNTER"));
    assert_eq!((cal.events[0].start, cal.events[0].attendees[0].partstat.as_str()), (LATER, "TENTATIVE"));
    assert!(!filed_starting(&s, "Tentative:"), "no answer mailed besides");
    assert_eq!(parts(&s, UID).first().map(|e| e.event.attendees.iter().any(|a| a.partstat == "TENTATIVE")), Some(true), "answered here");
    done(s);
}

/// The proposal goes to the organizer of the meeting kept in the calendar, never to an address a
/// message gives: a stranger's "update" of Ana's meeting kept here (from them, naming themselves
/// organizer, newer) open when the new time is proposed is not taken; the proposal goes to Ana.
#[test]
fn the_proposal_goes_to_the_organizer_kept() {
    const MALLORY: (&str, &str) = ("Mallory", "mallory@elsewhere.example");
    let mut s = sample_session("propose-forged");
    let kept = StoredEvent { calendar: quatrelle_model::pim::LOCAL.into(), event: mix_review(RILEY), ..Default::default() };
    s.pim_mut("sample").events.push(kept);
    let forged =
        CalEvent { sequence: 5, organizer: Some(Attendee { email: MALLORY.1.into(), name: MALLORY.0.into(), ..Default::default() }), ..invitation() };
    deliver(&mut s, 2, MALLORY, "REQUEST", &[forged], NOW + 60);
    propose(&mut s, json!({"start": LATER})).unwrap();
    let cal = filed(&s, "New time proposed: Mix review").expect("the proposal, filed in Sent");
    let st = s.store.as_ref().and_then(|st| st.load_folder("sample", "Sent").ok()).expect("Sent");
    let m = st.messages.iter().find(|m| m.subject == "New time proposed: Mix review").expect("the proposal");
    assert_eq!(m.to.iter().map(|a| a.email.as_str()).collect::<Vec<_>>(), [ANA.1], "to Ana alone");
    let e = &cal.events[0];
    assert_eq!((e.organizer.as_ref().map(|o| o.email.as_str()), e.sequence), (Some(ANA.1), 2), "Ana's meeting, as kept");
    done(s);

    // An update from Ana's address naming another organizer: answered from it, the proposal still
    // goes to the organizer kept.
    let mut s = sample_session("propose-other-organizer");
    let kept = StoredEvent { calendar: quatrelle_model::pim::LOCAL.into(), event: mix_review(RILEY), ..Default::default() };
    s.pim_mut("sample").events.push(kept);
    let renamed =
        CalEvent { sequence: 5, organizer: Some(Attendee { email: MALLORY.1.into(), name: MALLORY.0.into(), ..Default::default() }), ..invitation() };
    deliver(&mut s, 2, ANA, "REQUEST", &[renamed], NOW + 60);
    propose(&mut s, json!({"start": LATER})).unwrap();
    let st = s.store.as_ref().and_then(|st| st.load_folder("sample", "Sent").ok()).expect("Sent");
    let m = st.messages.iter().find(|m| m.subject == "New time proposed: Mix review").expect("the proposal");
    assert_eq!(m.to.iter().map(|a| a.email.as_str()).collect::<Vec<_>>(), [ANA.1], "to Ana alone");
    let cal = filed(&s, "New time proposed: Mix review").expect("its calendar");
    assert_eq!(cal.events[0].organizer.as_ref().map(|o| o.email.as_str()), Some(ANA.1));
    done(s);
}

/// Declined with a new time: the proposal says so. Neither an acceptance nor an answer that isn't
/// one goes with a new time.
#[test]
fn declining_with_a_new_time() {
    let (mut s, id) = with_meeting("propose-decline");
    for answer in ["accepted", "maybe", "", "needs-action"] {
        let r = propose(&mut s, json!({"uid": UID, "start": LATER, "answer": answer}));
        assert!(matches!(&r, Err(CmdError::Params(_))), "{answer:?}: {r:?}");
    }
    assert!(nothing_went(&s.take_jobs()));
    assert_eq!(answer_kept(&s, &id), "ACCEPTED", "unchanged");
    let r = propose(&mut s, json!({"uid": UID, "start": LATER, "answer": "declined"})).unwrap();
    assert_eq!(r["answer"], "DECLINED");
    let sent = mailed(&s.take_jobs());
    assert_eq!(sent.len(), 1, "the proposal alone");
    assert_eq!(sent[0].calendar.method.as_deref(), Some("COUNTER"));
    assert_eq!(sent[0].calendar.events[0].attendees[0].partstat, "DECLINED");
    assert!(!s.pim[&id].events.iter().any(|e| same_meeting(&e.event.uid, UID)), "declined, out of the calendar");
    done(s);
}

/// On Exchange (and grommunio): the answer waits on the server's copy with the time proposed, for
/// the server to keep it without telling the organizer (`SaveOnly`, `net`'s half), and the
/// proposal is mailed through it, under the meeting's own UID (not the `UID#start` its single
/// appointment is kept under here). Given, nothing waits any more. From the invitation open, the
/// same, on the server's copy.
#[test]
fn on_ews_the_answer_stays_quiet_and_the_proposal_is_mailed() {
    let mut s = on_exchange("propose-ews", false, "AAMk-E1", mix_review(RILEY));
    let kept_uid = format!("{UID}#{}", NOW + 86_400);
    let r = propose(&mut s, json!({"uid": UID, "start": LATER})).unwrap();
    assert_eq!((r["uid"].as_str(), r["byServer"].as_bool(), r["mailed"].as_bool()), (Some(UID), Some(true), Some(true)));
    let jobs = s.take_jobs();
    let sent = mailed(&jobs);
    assert_eq!(sent.len(), 1);
    assert_eq!((sent[0].calendar.method.as_deref(), sent[0].recipients.as_slice()), (Some("COUNTER"), [ANA.1.to_string()].as_slice()));
    let e = &sent[0].calendar.events[0];
    assert_eq!((e.uid.as_str(), e.start, e.end), (UID, LATER, LATER + 3600), "the meeting's own UID");
    assert!(jobs.iter().any(|j| matches!(j, Job::SyncDav { .. })), "the server is asked");
    let waiting = &s.pim["sample"].events[0];
    assert_eq!(waiting.event.uid, kept_uid);
    assert_eq!(
        (waiting.respond.as_deref(), waiting.proposed, waiting.dirty),
        (Some("TENTATIVE"), Some(Proposed { start: LATER, end: LATER + 3600 }), true)
    );
    // The sync gives the answer.
    let read =
        StoredEvent { calendar: "calendar".into(), href: "AAMk-E1".into(), etag: "ck2".into(), event: waiting.event.clone(), ..Default::default() };
    let sync = DavSync {
        calendars: Some(vec![CalendarInfo { id: "calendar".into(), name: "Calendar".into(), main: true, ..Default::default() }]),
        synced_calendars: vec!["calendar".into()],
        events: vec![read],
        responded: vec![(kept_uid.clone(), "TENTATIVE".into())],
        ..Default::default()
    };
    s.apply_dav("sample", &sync);
    let given = &s.pim["sample"].events[0];
    assert!(given.respond.is_none() && given.proposed.is_none(), "{given:?}");
    done(s);

    let mut s = on_exchange("propose-ews-open", false, "AAMk-E1", mix_review(RILEY));
    deliver(&mut s, 1, ANA, "REQUEST", &[invitation()], NOW);
    s.take_jobs();
    propose(&mut s, json!({"start": LATER, "end": LATER + 900, "answer": "declined"})).unwrap();
    let sent = mailed(&s.take_jobs());
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].calendar.events[0].attendees[0].partstat, "DECLINED");
    let events = &s.pim["sample"].events;
    assert_eq!(events.len(), 1, "on the server's copy, no other made: {events:?}");
    assert_eq!((events[0].respond.as_deref(), events[0].proposed), (Some("DECLINED"), Some(Proposed { start: LATER, end: LATER + 900 })));
    done(s);
}

/// On Exchange, an appointment kept on its own (`UID#start`) beside others of the same meeting
/// (a series that reached the server as so many appointments) is one occurrence of it: the
/// proposal names that occurrence alone (`RECURRENCE-ID`), never the whole series.
#[test]
fn on_ews_an_occurrence_kept_alone_is_named() {
    let mut s = on_exchange("propose-ews-occurrence", false, "AAMk-E1", mix_review(RILEY));
    let week = NOW + 8 * 86_400;
    let mut other = s.pim["sample"].events[0].clone();
    (other.href, other.event.uid, other.event.start, other.event.end) = ("AAMk-E2".into(), format!("{UID}#{week}"), week, week + 3600);
    s.pim_mut("sample").events.push(other);
    let r = propose(&mut s, json!({"uid": format!("{UID}#{week}"), "start": week + 7200})).unwrap();
    assert_eq!(r["occurrence"].as_i64(), Some(week));
    let sent = mailed(&s.take_jobs());
    assert_eq!(sent.len(), 1);
    let e = &sent[0].calendar.events[0];
    assert_eq!((e.uid.as_str(), e.recurrence_id, e.start, e.end), (UID, Some(week), week + 7200, week + 10_800), "that occurrence alone");
    done(s);
}

/// On Microsoft 365, the answer waits on the server's copy with the time proposed, for Graph to
/// take both (`proposedNewTime`, `net`'s half); nothing is mailed from here. An answer given
/// after it, without one, takes the proposal back.
#[test]
fn on_graph_the_api_takes_the_new_time() {
    let mut s = on_exchange("propose-graph", true, "EV-1", mix_review(RILEY));
    let r = propose(&mut s, json!({"uid": UID, "start": LATER, "end": LATER + 1800, "answer": "declined"})).unwrap();
    assert_eq!((r["byServer"].as_bool(), r["mailed"].as_bool()), (Some(true), Some(false)));
    let jobs = s.take_jobs();
    assert!(!jobs.iter().any(|j| matches!(j, Job::Send { .. })), "nothing mailed from here");
    assert!(jobs.iter().any(|j| matches!(j, Job::SyncDav { .. })), "the server is asked");
    let e = &s.pim["sample"].events[0];
    assert_eq!((e.respond.as_deref(), e.proposed), (Some("DECLINED"), Some(Proposed { start: LATER, end: LATER + 1800 })));
    s.run("event.respond", &json!({"uid": UID, "answer": "tentative"})).unwrap();
    let e = &s.pim["sample"].events[0];
    assert_eq!((e.respond.as_deref(), e.proposed), (Some("TENTATIVE"), None));
    done(s);
}

/// Microsoft 365 refusing the time (the organizer takes no proposals there): nothing is sent
/// (`net`'s half, the answer refused), what it said is told once however many syncs say it, and
/// the answer, refused again at the next sync, is let go with the time proposed.
#[test]
fn graph_refusing_proposals_is_said_once() {
    let mut s = on_exchange("propose-graph-refused", true, "EV-1", mix_review(RILEY));
    propose(&mut s, json!({"uid": UID, "start": LATER})).unwrap();
    s.take_jobs();
    let said = "Mix review: the organizer takes no new time; your answer wasn't sent";
    // The server's copy, unchanged: nothing was taken.
    let read = StoredEvent { calendar: "calendar".into(), href: "EV-1".into(), etag: "ck".into(), event: mix_review(RILEY), ..Default::default() };
    let sync = DavSync {
        calendars: Some(vec![CalendarInfo { id: "calendar".into(), name: "Calendar".into(), main: true, ..Default::default() }]),
        synced_calendars: vec!["calendar".into()],
        events: vec![read],
        refused_answers: vec![(UID.into(), "the organizer takes no new time proposals".into())],
        errors: vec![said.into()],
        ..Default::default()
    };
    s.apply_dav("sample", &sync);
    let e = &s.pim["sample"].events[0];
    assert!(e.respond.is_some() && e.proposed.is_some(), "refused once: sent again at the next sync: {e:?}");
    s.apply_dav("sample", &sync);
    let told = s.notices.iter().filter(|n| n.text.contains(said)).count();
    assert_eq!(told, 1, "{:?}", s.notices.iter().map(|n| &n.text).collect::<Vec<_>>());
    let e = &s.pim["sample"].events[0];
    assert!(e.respond.is_none() && e.proposed.is_none(), "refused again: let go, the time with it: {e:?}");
    done(s);
}

/// An organizer who takes no proposals (`X-MICROSOFT-DISALLOW-COUNTER:TRUE`, Exchange's
/// `AllowNewTimeProposal` false) is sent none: said on the copy kept, or on the invitation open.
/// Nor is the user's own meeting. Nothing is answered or sent.
#[test]
fn no_proposal_when_the_organizer_forbids_it() {
    let line = |l: &str| {
        ical::parse(&format!("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:x\r\nDTSTART:20261020T090000Z\r\n{l}END:VEVENT\r\nEND:VCALENDAR\r\n"), 0)
    };
    assert!(!crate::proposals_allowed(&line("X-MICROSOFT-DISALLOW-COUNTER:TRUE\r\n").events[0]));
    assert!(crate::proposals_allowed(&line("X-MICROSOFT-DISALLOW-COUNTER:FALSE\r\n").events[0]));
    assert!(crate::proposals_allowed(&line("").events[0]));

    let (mut s, id) = imap_session("propose-forbidden", false);
    keep(&mut s, &id, &format!("{OWN}mix.ics"), CalEvent { no_new_times: true, ..mix_review(RILEY) });
    let r = propose(&mut s, json!({"uid": UID, "start": LATER}));
    assert!(matches!(&r, Err(CmdError::Disabled(m)) if m.contains("doesn't take proposals")), "{r:?}");
    assert!(nothing_went(&s.take_jobs()));
    assert_eq!(answer_kept(&s, &id), "ACCEPTED", "not answered");
    // The user's own meeting moves in its form.
    let (mut s2, id2) = imap_session("propose-own", false);
    let own = CalEvent { organizer: Some(Attendee { email: RILEY.into(), name: "Riley".into(), ..Default::default() }), ..mix_review(ANA.1) };
    keep(&mut s2, &id2, &format!("{OWN}mix.ics"), own);
    let r = propose(&mut s2, json!({"uid": UID, "start": LATER}));
    assert!(matches!(&r, Err(CmdError::Disabled(m)) if m.contains("own meeting")), "{r:?}");
    assert!(nothing_went(&s2.take_jobs()));
    done(s);
    done(s2);

    let mut s = sample_session("propose-forbidden-open");
    deliver(&mut s, 1, ANA, "REQUEST", &[CalEvent { no_new_times: true, ..invitation() }], NOW);
    let r = propose(&mut s, json!({"start": LATER}));
    assert!(matches!(&r, Err(CmdError::Disabled(_))), "{r:?}");
    assert!(!filed_starting(&s, "New time proposed") && !filed_starting(&s, "Tentative"));
    assert!(parts(&s, UID).iter().all(|e| e.event.attendees.iter().all(|a| a.partstat == "NEEDS-ACTION")), "not answered");
    // Nothing open and nothing named: nothing to propose for.
    let mut s2 = sample_session("propose-nothing");
    assert!(matches!(propose(&mut s2, json!({"start": LATER})), Err(CmdError::Disabled(_))));
    assert!(matches!(propose(&mut s2, json!({"uid": "nothing@x", "start": LATER})), Err(CmdError::Params(_))));
    assert!(matches!(propose(&mut s2, json!({"uid": "x".repeat(2000), "start": LATER})), Err(CmdError::Params(_))));
    done(s);
    done(s2);
}

/// An invitation to one occurrence of a series: the proposal is for it alone (`RECURRENCE-ID`),
/// at the time proposed. The same for the one occurrence a calendar holds alone.
#[test]
fn a_proposal_for_one_occurrence() {
    let at = NOW + 86_400 + 3 * WEEK;
    let occurrence = CalEvent { recurrence_id: Some(at), start: at, end: at + 3600, ..invitation() };
    let mut s = sample_session("propose-occurrence");
    deliver(&mut s, 1, ANA, "REQUEST", std::slice::from_ref(&occurrence), NOW);
    let r = propose(&mut s, json!({"start": at + 7200})).unwrap();
    assert_eq!(r["occurrence"], at);
    let cal = filed(&s, "New time proposed: Mix review").expect("the proposal, filed in Sent");
    let [e] = cal.events.as_slice() else { panic!("one part: {cal:?}") };
    assert_eq!((e.recurrence_id, e.start, e.end, e.rrule.as_deref()), (Some(at), at + 7200, at + 10_800, None));
    done(s);

    let (mut s, id) = imap_session("propose-occurrence-kept", false);
    keep(&mut s, &id, &format!("{OWN}mix.ics"), CalEvent { attendees: mix_review(RILEY).attendees, ..occurrence });
    let r = propose(&mut s, json!({"uid": UID, "start": at - 3600})).unwrap();
    assert_eq!(r["occurrence"], at);
    let sent = mailed(&s.take_jobs());
    assert_eq!(sent.len(), 1);
    let e = &sent[0].calendar.events[0];
    assert_eq!((e.recurrence_id, e.start, e.end), (Some(at), at - 3600, at));
    assert_eq!(answer_kept(&s, &id), "TENTATIVE");
    done(s);
}

/// An end at or before the start, a time out of what a calendar holds, or the meeting's own time:
/// refused, nothing answered or sent.
#[test]
fn an_end_before_the_start_is_refused() {
    let (mut s, id) = with_meeting("propose-end");
    let meeting = NOW + 86_400;
    for (start, end) in [
        (json!(LATER), json!(LATER)),
        (json!(LATER), json!(LATER - 60)),
        (json!(400_000_000_000_i64), Value::Null),
        (json!(-400_000_000_001_i64), Value::Null),
        (json!(LATER), json!(i64::MAX)),
        (json!(meeting), json!(meeting + 3600)),
        (json!(meeting), Value::Null),
        (json!("not a date"), Value::Null),
        (Value::Null, json!(LATER)),
    ] {
        let r = propose(&mut s, json!({"uid": UID, "start": start, "end": end}));
        assert!(matches!(&r, Err(CmdError::Params(_))), "{start} to {end}: {r:?}");
    }
    assert!(nothing_went(&s.take_jobs()));
    assert_eq!(answer_kept(&s, &id), "ACCEPTED", "not answered");
    done(s);
}

/// With no end, the time proposed is as long as the meeting; one whose length (a stranger's
/// times) would end past what a calendar holds is refused, never a sum that overflows. An all-day
/// meeting moved by whole days stays one.
#[test]
fn no_end_keeps_the_meetings_length() {
    let (mut s, _) = with_meeting("propose-length");
    propose(&mut s, json!({"uid": UID, "start": LATER})).unwrap();
    let sent = mailed(&s.take_jobs());
    assert_eq!((sent[0].calendar.events[0].start, sent[0].calendar.events[0].end), (LATER, LATER + 3600));
    done(s);

    let (mut s, id) = imap_session("propose-length-hostile", false);
    keep(&mut s, &id, &format!("{OWN}mix.ics"), CalEvent { end: i64::MAX, ..mix_review(RILEY) });
    let r = propose(&mut s, json!({"uid": UID, "start": 399_999_999_000_i64}));
    assert!(matches!(&r, Err(CmdError::Params(_))), "{r:?}");
    assert!(nothing_went(&s.take_jobs()));
    done(s);

    let (mut s, id) = imap_session("propose-all-day", false);
    let day = NOW - NOW.rem_euclid(86_400) + 86_400;
    keep(&mut s, &id, &format!("{OWN}mix.ics"), CalEvent { all_day: true, start: day, end: day + 86_400, ..mix_review(RILEY) });
    propose(&mut s, json!({"uid": UID, "start": day + 2 * 86_400})).unwrap();
    let sent = mailed(&s.take_jobs());
    let e = &sent[0].calendar.events[0];
    assert!(e.all_day, "{}", sent[0].ics);
    assert_eq!((e.start, e.end), (day + 2 * 86_400, day + 3 * 86_400));
    done(s);
}
