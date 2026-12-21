// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a meeting the user is invited to, forwarded to someone else (issue #234) by the
//! account whose calendar holds it (issue #469): the organizer's invitation goes to them, with
//! them among its guests; the user's own copy and answer stay; an organizer who doesn't allow it
//! isn't overruled; the list is cleaned and bounded before anything goes. Microsoft 365 forwards
//! it itself; everywhere else it's mailed from here (iMIP), Exchange included (adapted from
//! upstream cf6bb70a, ae76eae2, bd5001ad).

use quatrelle_model::ical::{self, ICalendar};

use super::arrival::{OWN, RILEY, imap_session};
use super::*;

pub(super) const UID: &str = "mix@soundlab.example";
const SAM: &str = "Sam Okafor <sam@studio.example>";

/// A message sent: its account, sender and recipients, its subject and text, and its calendar.
pub(super) struct Mailed {
    pub(super) account: String,
    pub(super) from: String,
    pub(super) recipients: Vec<String>,
    pub(super) subject: String,
    pub(super) text: String,
    pub(super) ics: String,
    pub(super) calendar: ICalendar,
}

pub(super) fn mailed(jobs: &[Job]) -> Vec<Mailed> {
    jobs.iter()
        .filter_map(|j| match j {
            Job::Send { account, raw, from, recipients, .. } => {
                let parsed = quatrelle_mime::parse(raw)?;
                let part = parsed.attachments.iter().find(|a| a.mime.to_ascii_lowercase().starts_with("text/calendar"))?;
                let ics = quatrelle_mime::attachment_text(raw, part.index)?;
                Some(Mailed {
                    account: account.clone(),
                    from: from.clone(),
                    recipients: recipients.clone(),
                    subject: parsed.subject.clone(),
                    text: parsed.text.clone(),
                    calendar: ical::parse(&ics, 0),
                    ics,
                })
            }
            _ => None,
        })
        .collect()
}

/// Nothing went: no message, no request to a server.
pub(super) fn nothing_went(jobs: &[Job]) -> bool {
    !jobs.iter().any(|j| matches!(j, Job::Send { .. } | Job::ForwardEvent { .. } | Job::SyncDav { .. }))
}

/// Ana's meeting, `who` among its guests (accepted).
pub(super) fn mix_review(who: &str) -> CalEvent {
    CalEvent {
        uid: UID.into(),
        summary: "Mix review".into(),
        location: "Studio B".into(),
        start: NOW + 86_400,
        end: NOW + 86_400 + 3600,
        organizer: Some(Attendee { email: ANA.1.into(), name: ANA.0.into(), ..Default::default() }),
        attendees: vec![Attendee { email: who.into(), name: String::new(), partstat: "ACCEPTED".into(), rsvp: false, ..Default::default() }],
        sequence: 2,
        ..Default::default()
    }
}

/// `event` in the account's calendar on its server.
pub(super) fn keep(s: &mut Session, id: &str, href: &str, event: CalEvent) {
    s.pim_mut(id).events.push(StoredEvent { calendar: OWN.into(), href: href.into(), etag: "\"1\"".into(), event, ..Default::default() });
}

/// An IMAP account holding Ana's meeting, the user invited.
pub(super) fn with_meeting(name: &str) -> (Session, String) {
    let (mut s, id) = imap_session(name, false);
    keep(&mut s, &id, &format!("{OWN}mix.ics"), mix_review(RILEY));
    (s, id)
}

fn forward(s: &mut Session, args: Value) -> Result<Value, CmdError> {
    s.run("invite.forward", &args)
}

/// Two of the user's accounts: the meeting forwarded goes by the one whose calendar holds it,
/// from its address, and the user's copy stays as it was. Named, an account that doesn't hold it
/// (or isn't known) is refused; one holding its organizer's copy too is refused as one's own.
#[test]
fn a_meeting_is_forwarded_by_its_own_account() {
    let (mut s, riley) = imap_session("forward-own-account", false);
    let pat = s.run("account.add", &json!({"email": "pat@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    keep(&mut s, &pat, &format!("{OWN}mix.ics"), mix_review("pat@studio.example"));
    s.take_jobs();
    let before = s.pim[&pat].events.clone();
    let r = forward(&mut s, json!({"uid": UID, "to": SAM})).unwrap();
    assert_eq!((r["account"].as_str(), r["forwarded"].as_u64()), (Some(pat.as_str()), Some(1)));
    let sent = mailed(&s.take_jobs());
    assert_eq!(sent.len(), 1);
    assert_eq!((sent[0].account.as_str(), sent[0].from.as_str()), (pat.as_str(), "pat@studio.example"), "from the account holding it");
    assert_eq!(sent[0].recipients, ["sam@studio.example"]);
    assert_eq!(s.pim[&pat].events, before, "the user's copy unchanged");

    // Not in the account named, or no such account: refused, nothing sent.
    assert!(matches!(forward(&mut s, json!({"uid": UID, "account": riley, "to": SAM})), Err(CmdError::Params(_))));
    let unknown = forward(&mut s, json!({"uid": UID, "account": "nobody", "to": SAM}));
    assert!(matches!(&unknown, Err(CmdError::Params(m)) if m.contains("no account")), "{unknown:?}");
    // The user's other account organizes it: that copy is its own meeting.
    let mut own = mix_review("pat@studio.example");
    own.organizer = Some(Attendee { email: RILEY.into(), name: "Riley".into(), ..Default::default() });
    keep(&mut s, &riley, &format!("{OWN}mix.ics"), own);
    assert!(matches!(forward(&mut s, json!({"uid": UID, "account": riley, "to": SAM})), Err(CmdError::Disabled(_))));
    assert!(nothing_went(&s.take_jobs()));
    forward(&mut s, json!({"uid": UID, "account": pat, "to": SAM})).unwrap();
    assert_eq!(mailed(&s.take_jobs())[0].account, pat);
    // Forwarded to the user's other account: someone else's address for this one.
    let r = forward(&mut s, json!({"uid": UID, "account": pat, "to": RILEY})).unwrap();
    assert_eq!(r["forwarded"], 1);
    assert_eq!(mailed(&s.take_jobs())[0].recipients, [RILEY]);
    done(s);
}

/// Issue #234: one occurrence of a series forwarded goes alone, at its own time (a changed one as
/// the calendar has it); the whole series went every week. One the series hasn't is refused.
#[test]
fn one_occurrence_is_forwarded_alone() {
    let (mut s, id) = imap_session("forward-occurrence", false);
    let series = CalEvent { rrule: Some("FREQ=WEEKLY;COUNT=8".into()), ..mix_review(RILEY) };
    let at = |week: i64| series.start + week * WEEK;
    let moved = CalEvent { recurrence_id: Some(at(5)), start: at(5) + 7200, end: at(5) + 10_800, rrule: None, ..series.clone() };
    keep(&mut s, &id, &format!("{OWN}mix.ics"), series.clone());
    keep(&mut s, &id, &format!("{OWN}mix.ics"), moved);
    s.take_jobs();
    let before = s.pim[&id].events.clone();

    let r = forward(&mut s, json!({"uid": UID, "to": SAM, "occurrence": at(3)})).unwrap();
    assert_eq!(r["occurrence"], at(3));
    let sent = mailed(&s.take_jobs());
    let events = &sent[0].calendar.events;
    assert_eq!(events.len(), 1, "that occurrence alone");
    let e = &events[0];
    assert_eq!((e.recurrence_id, e.start, e.end, e.rrule.as_deref()), (Some(at(3)), at(3), at(3) + 3600, None));
    assert!(sent[0].text.contains(&s.mail_words.time(at(3), &s.clock)), "the mail says that occurrence's day: {}", sent[0].text);

    // A changed one, as the calendar has it.
    forward(&mut s, json!({"uid": UID, "to": SAM, "occurrence": at(5)})).unwrap();
    let e = mailed(&s.take_jobs()).remove(0).calendar.events.remove(0);
    assert_eq!((e.recurrence_id, e.start), (Some(at(5)), at(5) + 7200));

    // The whole series: with its changed occurrence.
    forward(&mut s, json!({"uid": UID, "to": SAM})).unwrap();
    let all = mailed(&s.take_jobs()).remove(0).calendar.events;
    assert_eq!(all.len(), 2);
    assert!(all.iter().any(|e| e.rrule.is_some() && e.recurrence_id.is_none()));

    // Not an occurrence of the series, or one taken out of it: refused, nothing sent.
    assert!(matches!(forward(&mut s, json!({"uid": UID, "to": SAM, "occurrence": at(3) + 60})), Err(CmdError::Params(_))));
    assert!(matches!(forward(&mut s, json!({"uid": UID, "to": SAM, "occurrence": at(20)})), Err(CmdError::Params(_))));
    assert!(nothing_went(&s.take_jobs()));
    assert_eq!(s.pim[&id].events, before, "the user's copy unchanged");
    done(s);
}

/// The invitation forwarded is the organizer's: the same meeting at the same version, organized
/// by them still, the user's own answer as it is, and the new guest asked to answer.
#[test]
fn the_organizer_stays_and_the_new_guest_is_asked() {
    let (mut s, id) = with_meeting("forward-organizer");
    s.take_jobs();
    forward(&mut s, json!({"uid": UID, "to": SAM})).unwrap();
    let sent = mailed(&s.take_jobs()).remove(0);
    assert_eq!(sent.calendar.method.as_deref(), Some("REQUEST"));
    assert_eq!(sent.subject, "Fwd: Mix review");
    assert!(sent.text.contains(ANA.0) && sent.text.contains("Studio B"), "who organizes it, and where: {}", sent.text);
    let e = &sent.calendar.events[0];
    assert_eq!((e.uid.as_str(), e.sequence), (UID, 2), "the same meeting, the same version");
    assert_eq!(e.organizer.as_ref().map(|o| o.email.as_str()), Some(ANA.1), "the organizer's still");
    let sam = e.attendees.iter().find(|a| a.email == "sam@studio.example").expect("a guest now");
    assert_eq!((sam.name.as_str(), sam.partstat.as_str(), sam.rsvp), ("Sam Okafor", "NEEDS-ACTION", true));
    assert!(e.attendees.iter().any(|a| a.email == RILEY && a.partstat == "ACCEPTED"), "the user's answer as it is");
    let mine = &s.pim[&id].events[0].event;
    assert!(!mine.attendees.iter().any(|a| a.email == "sam@studio.example"), "the user's copy unchanged");
    done(s);
}

/// The user's reminders are their own: none goes with the invitation, and theirs stays.
#[test]
fn alarms_do_not_travel() {
    let (mut s, id) = imap_session("forward-alarms", false);
    let mut e = mix_review(RILEY);
    e.reminder = Some(15);
    e.extra = vec!["BEGIN:VALARM".into(), "ACTION:DISPLAY".into(), "TRIGGER:-PT30M".into(), "END:VALARM".into()];
    keep(&mut s, &id, &format!("{OWN}mix.ics"), e);
    s.take_jobs();
    forward(&mut s, json!({"uid": UID, "to": SAM})).unwrap();
    let sent = mailed(&s.take_jobs()).remove(0);
    assert!(!sent.ics.contains("VALARM") && !sent.ics.contains("TRIGGER"), "{}", sent.ics);
    assert_eq!(sent.calendar.events[0].reminder, None);
    assert_eq!(s.pim[&id].events[0].event.reminder, Some(15), "the user's reminder stays");
    done(s);
}

/// An organizer who doesn't let the meeting be forwarded (Outlook's "Allow forwarding" off) isn't
/// overruled, however the flag is written.
#[test]
fn do_not_forward_is_respected() {
    for line in ["X-MICROSOFT-DONOTFORWARDMEETING:TRUE", "x-microsoft-donotforwardmeeting;X-PARAM=1: true "] {
        let (mut s, id) = imap_session("forward-closed", false);
        let closed = CalEvent { extra: vec![line.into()], ..mix_review(RILEY) };
        assert!(!crate::session::invite::forwarding_allowed(&closed), "{line}");
        keep(&mut s, &id, &format!("{OWN}mix.ics"), closed);
        s.take_jobs();
        assert!(matches!(forward(&mut s, json!({"uid": UID, "to": SAM})), Err(CmdError::Disabled(_))), "{line}");
        assert!(nothing_went(&s.take_jobs()));
        done(s);
    }
    let open = CalEvent { extra: vec!["X-MICROSOFT-DONOTFORWARDMEETING:FALSE".into()], ..mix_review(RILEY) };
    assert!(crate::session::invite::forwarding_allowed(&open));
}

/// A hundred people at most, counted once the list is cleaned: one more is refused whole, and a
/// list longer than a recipient box holds (in bytes, or in entries before cleaning) isn't even
/// read, though it names one person.
#[test]
fn more_than_100_is_refused() {
    let (mut s, _) = with_meeting("forward-many");
    s.take_jobs();
    let people = |n: usize| (0..n).map(|i| format!("p{i}@guests.example")).collect::<Vec<_>>().join(", ");
    assert!(matches!(forward(&mut s, json!({"uid": UID, "to": people(101)})), Err(CmdError::Params(_))));
    assert!(nothing_went(&s.take_jobs()));
    // The same person twice is one.
    let r = forward(&mut s, json!({"uid": UID, "to": format!("{}, P0@Guests.Example", people(100))})).unwrap();
    assert_eq!(r["forwarded"], 100);
    assert_eq!(mailed(&s.take_jobs())[0].recipients.len(), 100);
    let long = format!("{} <sam@studio.example>, ", "N".repeat(60)).repeat(900);
    assert!(long.len() > 64 * 1024);
    let r = forward(&mut s, json!({"uid": UID, "to": long}));
    assert!(matches!(&r, Err(CmdError::Params(m)) if m.contains("recipient box")), "{r:?}");
    let thousands: Vec<EmailAddress> = (0..5000).map(|_| EmailAddress::new("", "sam@studio.example")).collect();
    assert!(matches!(s.forward_meeting(thousands, Some(UID), None, None), Err(CmdError::Params(_))));
    assert!(nothing_went(&s.take_jobs()));
    done(s);
}

/// Forwarded to the guests already there, the organizer, the user, or the same person twice:
/// no one is added twice, and with no one left, it's refused.
#[test]
fn forwarding_to_a_guest_already_there_adds_no_one() {
    let (mut s, id) = imap_session("forward-already", false);
    let mut e = mix_review(RILEY);
    e.attendees.push(Attendee { email: "kim@studio.example".into(), partstat: "ACCEPTED".into(), ..Default::default() });
    keep(&mut s, &id, &format!("{OWN}mix.ics"), e);
    s.take_jobs();
    let nobody = format!("kim@studio.example; KIM@Studio.Example, {} <{}>, {RILEY}", ANA.0, ANA.1);
    assert!(matches!(forward(&mut s, json!({"uid": UID, "to": nobody})), Err(CmdError::Params(_))));
    assert!(nothing_went(&s.take_jobs()));
    let r = forward(&mut s, json!({"uid": UID, "to": format!("{SAM}, SAM@studio.example, kim@studio.example, {RILEY}")})).unwrap();
    assert_eq!(r["forwarded"], 1);
    let sent = mailed(&s.take_jobs()).remove(0);
    assert_eq!(sent.recipients, ["sam@studio.example"]);
    let guests: Vec<String> = sent.calendar.events[0].attendees.iter().map(|a| a.email.to_ascii_lowercase()).collect();
    for g in ["sam@studio.example", "kim@studio.example", RILEY] {
        assert_eq!(guests.iter().filter(|x| *x == g).count(), 1, "{g} once: {guests:?}");
    }
    // An entry that isn't an address is refused, naming it.
    let bad = forward(&mut s, json!({"uid": UID, "to": "sam@studio.example, not an address"}));
    assert!(matches!(&bad, Err(CmdError::Params(m)) if m.contains("not an address")), "{bad:?}");
    assert!(matches!(forward(&mut s, json!({"uid": UID, "to": ""})), Err(CmdError::Params(_))));
    // Given straight to the engine (not through a recipient box): checked all the same.
    for bad in ["not an address", "sam@studio.example\r\nBcc: eve@studio.example", &format!("{}@studio.example", "a".repeat(300))] {
        let r = s.forward_meeting(vec![EmailAddress::new("Sam", bad)], Some(UID), None, None);
        assert!(matches!(&r, Err(CmdError::Params(m)) if m.contains("isn't an address")), "{bad:?}: {r:?}");
    }
    assert!(nothing_went(&s.take_jobs()));
    done(s);
}

/// The user's own meeting (or one naming no organizer) takes more guests in its form: the
/// command refuses it, nothing sent.
#[test]
fn own_meeting_is_not_forwarded_by_the_command() {
    let (mut s, id) = imap_session("forward-mine", false);
    let mine = CalEvent {
        organizer: Some(Attendee { email: "Riley@Studio.Example".into(), name: "Riley".into(), ..Default::default() }),
        attendees: vec![Attendee { email: "kim@studio.example".into(), partstat: "NEEDS-ACTION".into(), rsvp: true, ..Default::default() }],
        ..mix_review(RILEY)
    };
    keep(&mut s, &id, &format!("{OWN}mix.ics"), mine);
    let none = CalEvent { uid: "none@soundlab.example".into(), organizer: None, ..mix_review(RILEY) };
    keep(&mut s, &id, &format!("{OWN}none.ics"), none);
    s.take_jobs();
    for uid in [UID, "none@soundlab.example"] {
        let r = forward(&mut s, json!({"uid": uid, "to": SAM}));
        assert!(matches!(&r, Err(CmdError::Disabled(_))), "{uid}: {r:?}");
    }
    // No meeting named and no invitation open.
    assert!(matches!(forward(&mut s, json!({"to": SAM})), Err(CmdError::Disabled(_))));
    assert!(nothing_went(&s.take_jobs()));
    done(s);
}

/// The sample account on Exchange (EWS) or Microsoft 365 (Graph): its main calendar read, with
/// `event` in it as the server keeps it (`href`; EWS's single appointment as `UID#start`).
pub(super) fn on_exchange(name: &str, graph: bool, href: &str, event: CalEvent) -> Session {
    let mut s = sample_session(name);
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == "sample") {
        if graph {
            a.config.graph = Some("https://graph.microsoft.com/v1.0".into());
        } else {
            a.config.ews = Some("https://mail.studio.example/EWS/Exchange.asmx".into());
        }
    }
    let uid = if graph || event.rrule.is_some() { event.uid.clone() } else { format!("{}#{}", event.uid, event.start) };
    let p = s.pim_mut("sample");
    p.calendars = vec![CalendarInfo { id: "calendar".into(), name: "Calendar".into(), main: true, ..Default::default() }];
    p.events = vec![StoredEvent {
        calendar: "calendar".into(),
        href: href.into(),
        etag: "ck".into(),
        event: CalEvent { uid, ..event },
        ..Default::default()
    }];
    s.take_jobs();
    s
}

/// On Exchange (and grommunio), as Outlook does there: the invitation is made here and mailed
/// through the server, as a message (iMIP, which EWS submits as MIME), under the meeting's own
/// UID (not the `UID#start` its single appointment is kept under here). The server is never asked
/// to forward its item.
#[test]
fn on_ews_it_goes_as_imip_through_the_server() {
    let mut s = on_exchange("forward-ews", false, "AAMk-E1", mix_review(RILEY));
    let r = forward(&mut s, json!({"uid": UID, "to": SAM})).unwrap();
    assert_eq!(r["uid"], UID);
    let jobs = s.take_jobs();
    assert!(!jobs.iter().any(|j| matches!(j, Job::ForwardEvent { .. })), "the server isn't asked");
    let sent = mailed(&jobs);
    assert_eq!(sent.len(), 1);
    assert_eq!((sent[0].account.as_str(), sent[0].calendar.method.as_deref()), ("sample", Some("REQUEST")));
    assert!(sent[0].ics.contains("METHOD:REQUEST"));
    assert_eq!(sent[0].calendar.events[0].uid, UID, "the meeting's own UID");
    done(s);
}

/// The forwards asked of the server among `jobs`: a save or a sync asked meanwhile isn't one.
fn forwards(jobs: Vec<Job>) -> Vec<Job> {
    jobs.into_iter().filter(|j| matches!(j, Job::ForwardEvent { .. })).collect()
}

/// On Microsoft 365, as Outlook does there: the server forwards its copy (Graph's `forward`,
/// which tells the organizer), the series' or a changed occurrence's own instance; nothing is
/// mailed from here. An occurrence with no instance of its own kept here isn't forwarded as the
/// whole series: refused, said (R3); one not on the server yet either.
#[test]
fn on_graph_it_goes_by_the_api() {
    let series = CalEvent { rrule: Some("FREQ=WEEKLY;COUNT=8".into()), ..mix_review(RILEY) };
    let at = |week: i64| series.start + week * WEEK;
    let mut s = on_exchange("forward-graph", true, "EV-series", series.clone());
    let moved = CalEvent { recurrence_id: Some(at(2)), start: at(2) + 3600, end: at(2) + 7200, rrule: None, ..series.clone() };
    s.pim_mut("sample").events.push(StoredEvent { calendar: "calendar".into(), href: "EV-occurrence-2".into(), event: moved, ..Default::default() });

    let r = forward(&mut s, json!({"uid": UID, "to": format!("{SAM}, riley@studio.example")})).unwrap();
    assert_eq!(r["forwarded"], 1);
    let jobs = s.take_jobs();
    assert!(mailed(&jobs).is_empty() && !jobs.iter().any(|j| matches!(j, Job::Send { .. })), "nothing mailed from here");
    let asked: Vec<(&str, &str, Vec<(&str, &str)>)> = jobs
        .iter()
        .filter_map(|j| match j {
            Job::ForwardEvent { account, item, to, .. } => {
                Some((account.as_str(), item.as_str(), to.iter().map(|a| (a.name.as_str(), a.email.as_str())).collect()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(asked, [("sample", "EV-series", vec![("Sam Okafor", "sam@studio.example")])]);

    // A changed occurrence: its own instance.
    forward(&mut s, json!({"uid": UID, "to": SAM, "occurrence": at(2)})).unwrap();
    assert!(matches!(&forwards(s.take_jobs())[..], [Job::ForwardEvent { item, .. }] if item == "EV-occurrence-2"));
    // One with no instance kept here: refused, not the whole series.
    let r = forward(&mut s, json!({"uid": UID, "to": SAM, "occurrence": at(3)}));
    assert!(matches!(&r, Err(CmdError::Disabled(m)) if m.contains("whole series")), "{r:?}");
    assert!(nothing_went(&s.take_jobs()));
    // The server's answer settles it as a message sent does.
    forward(&mut s, json!({"uid": UID, "to": SAM})).unwrap();
    let Some(Job::ForwardEvent { id, .. }) = forwards(s.take_jobs()).pop() else { panic!("no forward") };
    s.apply(Event::Sent { account: "sample".into(), id });
    assert!(s.notices.last().is_some_and(|n| !n.error && n.text == "Message sent"), "{:?}", s.notices.last());
    done(s);

    // Not on the server yet (no id of its own there): nothing to forward there.
    let mut s = on_exchange("forward-graph-new", true, "", mix_review(RILEY));
    let r = forward(&mut s, json!({"uid": UID, "to": SAM}));
    assert!(matches!(&r, Err(CmdError::Disabled(m)) if m.contains("calendar is read")), "{r:?}");
    assert!(nothing_went(&s.take_jobs()));
    done(s);
}
