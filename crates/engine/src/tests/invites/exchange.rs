// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: an invitation on Exchange (EWS, or Microsoft 365 through Graph) is the server's to
//! put in the calendar, and is there once (issue #364).

use quatrelle_model::MessageKind;
use quatrelle_model::pim::same_meeting;

use super::*;

mod for_someone;
mod services;

/// The sample account on Exchange: EWS, or Microsoft 365 through Graph; its main calendar read,
/// with nothing in it.
fn on_exchange(name: &str, graph: bool) -> Session {
    let mut s = sample_session(name);
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == "sample") {
        if graph {
            a.config.graph = Some("https://graph.microsoft.com/v1.0".into());
        } else {
            a.config.ews = Some("https://mail.studio.example/EWS/Exchange.asmx".into());
        }
    }
    let p = s.pim_mut("sample");
    p.calendars = vec![main_calendar()];
    p.events.clear();
    s
}

fn main_calendar() -> CalendarInfo {
    CalendarInfo { id: "calendar".into(), name: "Calendar".into(), main: true, ..Default::default() }
}

/// Ana's new meeting, the user among its guests.
fn grade_review() -> CalEvent {
    CalEvent {
        uid: "grade@soundlab.example".into(),
        summary: "Grade review".into(),
        start: NOW + 86_400,
        end: NOW + 86_400 + 3600,
        organizer: Some(Attendee { email: ANA.1.into(), name: ANA.0.into(), ..Default::default() }),
        attendees: vec![me("NEEDS-ACTION")],
        ..Default::default()
    }
}

/// Ana's invitation to `event` comes into the sample Inbox ([`arrives_unasked`]), and its server says
/// it was received for the user.
fn arrives(s: &mut Session, n: u32, event: &CalEvent) -> quatrelle_model::MessageKey {
    let key = arrives_unasked(s, n, event);
    settle_whose(s);
    key
}

/// The server says that all it's being asked about came for the user.
fn settle_whose(s: &mut Session) {
    s.settle_whose();
}

/// Ana's invitation to `event` comes into the sample Inbox as message `n`, named a meeting request
/// as Exchange names it.
fn arrives_unasked(s: &mut Session, n: u32, event: &CalEvent) -> quatrelle_model::MessageKey {
    let ics = quatrelle_model::ical::write(std::slice::from_ref(event), Some("REQUEST"), NOW);
    let d = quatrelle_mime::Draft {
        to: vec![quatrelle_model::EmailAddress::new("Riley", "riley@studio.example")],
        subject: event.summary.clone(),
        body: "See the calendar.".into(),
        attachments: vec![quatrelle_mime::OutAttachment {
            name: "invite.ics".into(),
            mime: "text/calendar; method=REQUEST".into(),
            data: ics.into_bytes(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let raw = quatrelle_mime::build(&d, &quatrelle_model::EmailAddress::new(ANA.0, ANA.1), NOW, &format!("<i{n}@x>")).unwrap();
    let store = s.store.clone().unwrap();
    let mut inbox = store.load_folder("sample", "INBOX").unwrap();
    let key = quatrelle_model::MessageKey { account: "sample".into(), folder: "INBOX".into(), validity: inbox.validity, uid: 9000 + n };
    let mut sum = quatrelle_mime::summary_from_full(&raw, key.clone(), quatrelle_model::Flags::default(), 0, NOW);
    sum.kind = MessageKind::MeetingRequest;
    inbox.messages.insert(0, sum);
    store.save_folder("sample", "INBOX", &inbox).unwrap();
    store.write_body(&key, &raw).unwrap();
    s.forget_echoes("sample");
    s.apply(Event::FolderChanged { account: "sample".into(), folder: "INBOX".into() });
    key
}

/// The server's copy of `event` in the main calendar, as each server keeps it: Exchange's single
/// appointment as `UID#start`, Graph's by its iCalendar UID.
fn servers_copy(event: &CalEvent, graph: bool) -> StoredEvent {
    let uid = if graph { event.uid.clone() } else { format!("{}#{}", event.uid, event.start) };
    StoredEvent { calendar: "calendar".into(), href: "S2".into(), etag: "ck".into(), event: CalEvent { uid, ..event.clone() }, ..Default::default() }
}

/// A sync that read `theirs` in the main calendar.
fn read(theirs: &StoredEvent) -> DavSync {
    DavSync {
        calendars: Some(vec![main_calendar()]),
        synced_calendars: vec!["calendar".into()],
        events: vec![theirs.clone()],
        checked: NOW,
        ..Default::default()
    }
}

/// The meeting's copies kept here (the server's, and any made here).
fn copies<'a>(s: &'a Session, uid: &str) -> Vec<&'a StoredEvent> {
    s.pim["sample"].events.iter().filter(|e| same_meeting(&e.event.uid, uid)).collect()
}

fn calendar_asked(jobs: &[Job]) -> bool {
    jobs.iter().any(|j| matches!(j, Job::SyncDav { account } if account == "sample"))
}

fn mailed(jobs: &[Job]) -> bool {
    jobs.iter().any(|j| matches!(j, Job::Send { .. }))
}

/// Exchange puts the meeting in the calendar itself as it delivers the invitation: nothing of
/// Quatrelle's is made beside it, and the calendar is read again to show the server's copy.
/// Answered before that copy is read, the answer waits for it (nothing made on the server,
/// nothing mailed); a sync that brings the copy without giving the answer (it had left before
/// the answer) has the answer wait on that copy: the meeting is in the calendar once, and
/// answered there at the next sync.
#[test]
fn an_invitation_on_exchange_is_in_the_calendar_once() {
    for graph in [false, true] {
        let mut s = on_exchange(&format!("exchange-once-{graph}"), graph);
        let new = grade_review();
        s.take_jobs();
        let key = arrives(&mut s, 1, &new);
        assert!(copies(&s, &new.uid).is_empty(), "{graph}: nothing made here");
        assert!(calendar_asked(&s.take_jobs()), "{graph}: the calendar read again");

        s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
        s.run("list.open", &json!({"key": key.to_id()})).unwrap();
        s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
        assert!(!mailed(&s.take_jobs()), "{graph}: the server tells the organizer");
        let waits = copies(&s, &new.uid);
        assert!(waits.iter().all(|e| e.href.is_empty() && e.respond.as_deref() == Some("ACCEPTED")), "{graph}: {waits:?}");

        let theirs = servers_copy(&new, graph);
        s.apply_dav("sample", &read(&theirs));
        let shown = copies(&s, &new.uid);
        let [one] = &shown[..] else { panic!("{graph}: the meeting twice: {shown:?}") };
        let mine = one.event.attendees.iter().find(|a| a.email == "riley@studio.example").map(|a| a.partstat.as_str());
        assert_eq!((one.href.as_str(), one.respond.as_deref(), one.dirty, mine), ("S2", Some("ACCEPTED"), true, Some("ACCEPTED")), "{graph}");
        assert!(calendar_asked(&s.take_jobs()), "{graph}: the answer goes at the next sync");

        let given = DavSync { responded: vec![(theirs.event.uid.clone(), "ACCEPTED".into())], checked: NOW, ..Default::default() };
        s.apply_dav("sample", &given);
        let shown = copies(&s, &new.uid);
        let [one] = &shown[..] else { panic!("{graph}: {shown:?}") };
        assert_eq!((one.respond.as_deref(), one.dirty, one.event.my_answer.as_str()), (None, false, "ACCEPTED"), "{graph}");
        assert!(!mailed(&s.take_jobs()), "{graph}");
        done(s);
    }
}

/// An answer that waited for the meeting and was refused once as the server's copy was read
/// waits on that copy; refused there again, it's let go and said once, as a refused answer is.
#[test]
fn a_waiting_answer_refused_once_counts_once_on_the_servers_copy() {
    let mut s = on_exchange("exchange-once-refused", false);
    let new = grade_review();
    let key = arrives(&mut s, 1, &new);
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    let theirs = servers_copy(&new, false);
    let refused = |uid: &str| DavSync { refused_answers: vec![(uid.to_string(), "the server is busy".into())], ..read(&theirs) };
    s.apply_dav("sample", &refused(&new.uid));
    let shown = copies(&s, &new.uid);
    let [one] = &shown[..] else { panic!("the meeting twice: {shown:?}") };
    assert_eq!((one.href.as_str(), one.respond.as_deref()), ("S2", Some("ACCEPTED")));
    assert!(s.notices.iter().all(|n| !n.text.contains("the server is busy")), "{:?}", s.notices);
    // Refused on the copy too: the second refusal.
    s.apply_dav("sample", &refused(&theirs.event.uid));
    let shown = copies(&s, &new.uid);
    let [one] = &shown[..] else { panic!("{shown:?}") };
    assert_eq!((one.respond.as_deref(), one.dirty), (None, false));
    assert_eq!(s.notices.iter().filter(|n| n.text.contains("the server is busy")).count(), 1, "{:?}", s.notices);
    done(s);
}

/// Issue #385: the server said no to an answer, yet its copy read back in that sync has it (it
/// saved the answer, then failed after; or it was given meanwhile elsewhere): it's given, not sent
/// again, not said refused. A copy read back without it leaves the refusal as it was.
#[test]
fn an_answer_refused_while_the_servers_copy_has_it_is_given() {
    for graph in [false, true] {
        let mut s = on_exchange(&format!("exchange-read-back-{graph}"), graph);
        let new = grade_review();
        let theirs = servers_copy(&new, graph);
        s.apply_dav("sample", &read(&theirs));
        let key = arrives(&mut s, 1, &new);
        s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
        s.run("list.open", &json!({"key": key.to_id()})).unwrap();
        s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
        let uid = theirs.event.uid.clone();
        let refused_with = |answer: &str| {
            let mut copy = theirs.clone();
            copy.event.my_answer = answer.into();
            DavSync { refused_answers: vec![(uid.clone(), "the server is busy".into())], ..read(&copy) }
        };
        let only = |s: &Session| {
            let shown = copies(s, &new.uid);
            let [one] = &shown[..] else { panic!("{graph}: {shown:?}") };
            (one.respond.clone(), one.dirty, one.event.my_answer.clone())
        };
        // Read back without it: refused once, sent again at the next sync.
        s.apply_dav("sample", &refused_with("NEEDS-ACTION"));
        assert_eq!(only(&s), (Some("ACCEPTED".into()), true, "ACCEPTED".into()), "{graph}");
        // Refused again, but read back with it: given, nothing said.
        s.apply_dav("sample", &refused_with("ACCEPTED"));
        assert_eq!(only(&s), (None, false, "ACCEPTED".into()), "{graph}");
        // Answered again from the calendar, refused the first time but read back with it: given
        // at once, not sent again.
        s.run("event.respond", &json!({"uid": uid, "answer": "tentative"})).unwrap();
        s.apply_dav("sample", &refused_with("TENTATIVE"));
        assert_eq!(only(&s), (None, false, "TENTATIVE".into()), "{graph}");
        assert!(s.notices.iter().all(|n| !n.text.contains("the server is busy")), "{graph}: {:?}", s.notices);
        done(s);
    }
}

/// Gap 11: Exchange's single appointment is kept here as `UID#start`, while a guest's answer and
/// the organizer's cancellation name the meeting by its UID alone. Neither found it: an answer
/// was "the event isn't in your calendar", and a cancellation left the appointment on the server
/// and its message in the Inbox. Now each finds it, told from another single item of that UID
/// (a series sent as separate items) by its start; a stranger still can't cancel it.
#[test]
fn an_answer_or_a_cancellation_finds_a_single_appointment_kept_by_its_start() {
    let mut s = on_exchange("exchange-single-by-start", false);
    let zoe =
        |partstat: &str| Attendee { email: "zoe@contoso.example".into(), name: "Zoe Park".into(), partstat: partstat.into(), ..Default::default() };
    // The user's own meeting, Zoe its guest; Ana's, the user hers, on two days (two items).
    let trailer = CalEvent {
        uid: "trailer@studio.example".into(),
        summary: "Trailer review".into(),
        start: NOW + 2 * 86_400,
        end: NOW + 2 * 86_400 + 3600,
        organizer: Some(Attendee { email: "riley@studio.example".into(), name: "Riley".into(), ..Default::default() }),
        attendees: vec![zoe("NEEDS-ACTION")],
        ..Default::default()
    };
    let grade = grade_review();
    let later = CalEvent { start: grade.start + WEEK, end: grade.end + WEEK, ..grade.clone() };
    let kept = |e: &CalEvent, href: &str| StoredEvent { href: href.into(), ..servers_copy(e, false) };
    let all = vec![kept(&trailer, "S1"), kept(&grade, "S2"), kept(&later, "S3")];
    s.apply_dav("sample", &DavSync { events: all, ..read(&kept(&trailer, "S1")) });
    assert_eq!(s.pim["sample"].events.len(), 3);

    // Zoe's answer finds the user's meeting; the server records it, read again for it, nothing
    // written from here.
    deliver(&mut s, 1, ("Zoe Park", "zoe@contoso.example"), "REPLY", &[CalEvent { attendees: vec![zoe("ACCEPTED")], ..trailer.clone() }], NOW);
    s.take_jobs();
    let r = s.run("invite.apply", &json!({})).unwrap();
    assert_eq!((r["recorded"].as_str(), r["byServer"].as_bool()), (Some("ACCEPTED"), Some(true)));
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::SyncDav { .. })), "the calendar is read again");
    let mine = copies(&s, &trailer.uid);
    let [one] = &mine[..] else { panic!("{mine:?}") };
    assert!(!one.dirty, "{one:?}");

    // A stranger's cancellation of Ana's meeting changes nothing.
    let cancelled = |e: &CalEvent| CalEvent { status: "CANCELLED".into(), sequence: 1, ..e.clone() };
    deliver(&mut s, 2, ("Mallory", "mallory@evil.example"), "CANCEL", &[cancelled(&later)], NOW);
    assert!(s.run("invite.apply", &json!({})).is_err());
    assert_eq!(copies(&s, &grade.uid).len(), 2, "not cancelled by a stranger");

    // Ana cancels the later day: that item goes from the server, the other stays, and the
    // cancellation leaves the Inbox.
    deliver(&mut s, 3, ANA, "CANCEL", &[cancelled(&later)], NOW);
    let out = s.run("invite.apply", &json!({})).unwrap();
    assert_eq!(out["removed"], true, "{out}");
    assert!(out["moved"].as_u64().unwrap_or(0) >= 1, "the cancellation is put away: {out}");
    let hrefs: Vec<&str> = s.pim["sample"].deleted.iter().map(|t| t.href.as_str()).collect();
    assert_eq!(hrefs, ["S3"]);
    let left = copies(&s, &grade.uid);
    let [first] = &left[..] else { panic!("{left:?}") };
    assert_eq!(first.href, "S2");
    // The one left is found even moved since (its start no longer the one cancelled).
    deliver(&mut s, 4, ANA, "CANCEL", &[CalEvent { start: grade.start + 3600, end: grade.end + 3600, ..cancelled(&grade) }], NOW);
    assert_eq!(s.run("invite.apply", &json!({})).unwrap()["removed"], true);
    assert!(copies(&s, &grade.uid).is_empty());
    done(s);
}

/// An Exchange `UID#start` kept in ANOTHER account's calendar doesn't name the meeting here:
/// a guest's answer to a meeting this account doesn't have is refused ("not in your
/// calendar"), and nothing is written to the other account.
#[test]
fn an_answer_names_no_meeting_of_another_account() {
    let mut s = on_exchange("exchange-other-account-uid", false);
    let zoe =
        |partstat: &str| Attendee { email: "zoe@contoso.example".into(), name: "Zoe Park".into(), partstat: partstat.into(), ..Default::default() };
    let desk = s.run("account.add", &json!({"email": "desk@studio.example", "password": "pw", "pop": true})).unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    // The other account keeps a single appointment as `UID#start`, in its own calendar.
    let foreign = CalEvent {
        uid: "foreign@studio.example".into(),
        summary: "Foreign desk".into(),
        start: NOW + 86_400,
        end: NOW + 86_400 + 3600,
        organizer: Some(Attendee { email: "desk@studio.example".into(), name: "Desk".into(), ..Default::default() }),
        attendees: vec![zoe("NEEDS-ACTION")],
        ..Default::default()
    };
    let mut kept_foreign = foreign.clone();
    kept_foreign.uid = format!("{}#{}", foreign.uid, foreign.start);
    s.pim_mut(&desk).events.push(StoredEvent {
        calendar: "team".into(),
        href: "F1".into(),
        etag: "e".into(),
        event: kept_foreign,
        ..Default::default()
    });
    // A guest's answer to that meeting arrives at THIS account, which has no such meeting.
    let reply = CalEvent { attendees: vec![zoe("ACCEPTED")], ..foreign };
    deliver(&mut s, 1, ("Zoe Park", "zoe@contoso.example"), "REPLY", std::slice::from_ref(&reply), NOW);
    let r = s.run("invite.apply", &json!({}));
    assert!(r.is_err(), "refused: {r:?}");
    assert!(s.pim["sample"].events.iter().all(|e| !e.event.uid.starts_with("foreign@")), "nothing made here under its UID");
    let theirs = &s.pim[&desk].events;
    assert_eq!(theirs.len(), 1, "{theirs:?}");
    assert_eq!(
        theirs[0].event.attendees.iter().find(|a| a.email == "zoe@contoso.example").map(|a| a.partstat.as_str()),
        Some("NEEDS-ACTION"),
        "the other account's copy untouched: {theirs:?}"
    );
    done(s);
}
