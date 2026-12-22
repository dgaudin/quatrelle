// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Meetings answered and forwarded on a Microsoft 365 account against the fake Graph: each
//! answer given, and each forward asked, on the server's copy, as Outlook does it there.

use quatrelle_model::pim::{Pim, StoredEvent};
use serde_json::json;

use super::*;

/// 2026-11-02 09:00 UTC, a Monday.
const FIRST: i64 = 1_793_610_000;
const WEEK: i64 = 7 * 86_400;
const ME: &str = "me@contoso.example";

/// A meeting Zoe organizes with the user invited, not answered yet, as Graph has it in the user's
/// calendar: `extra` its other fields.
fn meeting(id: &str, subject: &str, start: i64, extra: Value) -> Value {
    let at = |t: i64| json!({"dateTime": quatrelle_model::dates::utc_date_time(t), "timeZone": "UTC"});
    let mut v = json!({
        "id": id, "iCalUId": format!("uid-{id}"), "calendar": "CAL1", "subject": subject, "changeKey": "ck1",
        "start": at(start), "end": at(start + 1800),
        "organizer": {"emailAddress": {"name": "Zoe", "address": "zoe@contoso.example"}},
        "attendees": [{"type": "required", "status": {"response": "none"}, "emailAddress": {"name": "Me", "address": ME}}],
        "responseStatus": {"response": "notResponded"}, "isOrganizer": false,
    });
    for (k, x) in extra.as_object().cloned().unwrap_or_default() {
        v[k.as_str()] = x;
    }
    v
}

/// The user's answer `partstat` in the meeting `id` as read, to be sent.
fn answered(read: &[StoredEvent], href: &str, partstat: &str) -> StoredEvent {
    let mut e = read.iter().find(|e| e.href == href).unwrap().clone();
    e.event.attendees.iter_mut().filter(|a| a.email == ME).for_each(|a| a.partstat = partstat.into());
    e.event.my_answer = partstat.into();
    e.respond = Some(partstat.into());
    e.dirty = true;
    e
}

/// Accepted, tentatively accepted and declined here, each answer goes as Graph's own on its copy
/// (the series, one occurrence's instance), sent to the organizer unless they asked for none,
/// and isn't mailed from here; read back, the answers stay, the declined meeting and occurrence
/// gone from the calendar. A copy that's the user's own there (put in the calendar from the
/// invitation's mail) can't take one: the refusal is said, for the engine to tell the user.
#[test]
fn answers_are_given_on_graphs_copies() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.calendars.push(("CAL1".into(), "Calendar".into()));
    let weekly = json!({"recurrence": {"pattern": {"type": "weekly", "interval": 1, "daysOfWeek": ["monday"]},
        "range": {"type": "numbered", "startDate": "2026-11-02", "numberOfOccurrences": 4}}});
    d.events.push(meeting("EV-weekly", "Stand-up", FIRST, weekly));
    d.events.push(meeting("EV-quiet", "Town hall", FIRST + 3600, json!({"responseRequested": false})));
    d.events.push(meeting("EV-no", "Offsite", FIRST + 7200, json!({})));
    d.events.push(meeting("EV-own", "Lunch", FIRST + 10_800, json!({"isOrganizer": true, "responseStatus": {"response": "organizer"}})));
    let at = |t: i64| json!({"dateTime": quatrelle_model::dates::utc_date_time(t), "timeZone": "UTC"});
    let instances = (0..4)
        .map(|n| {
            let start = FIRST + n * WEEK;
            json!({"id": format!("EV-weekly-{}", n + 1), "start": at(start), "originalStart": quatrelle_model::dates::utc_stamp(start),
                "responseStatus": {"response": "notResponded"}})
        })
        .collect();
    d.instances.push(("EV-weekly".into(), instances));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let read = crate::graph_pim::sync(&c, &Pim::default(), FIRST - 86_400).unwrap();
    assert!(read.errors.is_empty(), "{:?}", read.errors);
    let series = answered(&read.events, "EV-weekly", "ACCEPTED");
    let second = FIRST + WEEK;
    let mut one = StoredEvent { href: String::new(), etag: String::new(), ..answered(&read.events, "EV-weekly", "DECLINED") };
    one.event = quatrelle_model::ical::CalEvent { recurrence_id: Some(second), rrule: None, start: second, end: second + 1800, ..one.event };
    let pim = Pim {
        events: vec![
            series,
            one,
            answered(&read.events, "EV-quiet", "TENTATIVE"),
            answered(&read.events, "EV-no", "DECLINED"),
            answered(&read.events, "EV-own", "ACCEPTED"),
        ],
        ..Default::default()
    };
    let sync = crate::graph_pim::sync(&c, &pim, FIRST - 86_000).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    {
        let d = server.data.lock().unwrap();
        let given: Vec<(&str, &str, &Value)> = d.answered.iter().map(|(a, id, body)| (a.as_str(), id.as_str(), &body["sendResponse"])).collect();
        assert_eq!(
            given,
            [
                ("accept", "EV-weekly", &json!(true)),
                ("decline", "EV-weekly-2", &json!(true)),
                ("tentativelyAccept", "EV-quiet", &json!(false)),
                ("decline", "EV-no", &json!(true)),
            ]
        );
        assert!(!d.events.iter().any(|e| e["id"] == "EV-no"), "declined, gone from the calendar");
    }
    let uid = |href: &str| read.events.iter().find(|e| e.href == href).unwrap().event.uid.clone();
    assert_eq!(sync.refused_answers.iter().map(|(u, _)| u.clone()).collect::<Vec<_>>(), [uid("EV-own")]);
    assert_eq!(sync.responded, [(uid("EV-weekly"), "ACCEPTED".into()), (uid("EV-quiet"), "TENTATIVE".into()), (uid("EV-no"), "DECLINED".into())]);
    assert_eq!(sync.responded_at, [(uid("EV-weekly"), second, "DECLINED".into())]);
    assert!(sync.pushed_events.is_empty(), "no appointment made of an answer: {:?}", sync.pushed_events);
    // Read back: the answers are the server's now.
    let mine = |href: &str| sync.events.iter().find(|e| e.href == href && e.event.recurrence_id.is_none()).unwrap().event.my_answer.clone();
    assert_eq!((mine("EV-weekly"), mine("EV-quiet")), ("ACCEPTED".to_string(), "TENTATIVE".to_string()));
    assert!(!sync.events.iter().any(|e| e.href == "EV-no"));
    let back = sync.events.iter().find(|e| e.href == "EV-weekly").unwrap();
    assert_eq!(back.event.exdates, [second], "the occurrence declined, out of the series");
    // Nothing more is given.
    let again = crate::graph_pim::sync(&c, &Pim { events: sync.events.clone(), ..Default::default() }, FIRST).unwrap();
    assert!(again.errors.is_empty() && again.responded.is_empty() && again.refused_answers.is_empty(), "{again:?}");
    assert_eq!(server.data.lock().unwrap().answered.len(), 4);
}

/// Forwarded on Microsoft 365, a meeting the user is invited to goes by Graph's own `forward` on
/// the server's copy (the series', or an occurrence's instance), each person with their name, as
/// Outlook forwards it there; nothing is mailed from here (`sendMail`). One the server doesn't
/// hold is said gone; no one, more people than a forward takes, or no copy named never reach the
/// server.
#[test]
fn a_meeting_is_forwarded_by_the_api() {
    use quatrelle_model::EmailAddress;
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.calendars.push(("CAL1".into(), "Calendar".into()));
    d.events.push(meeting("EV-1", "Grade review", FIRST, json!({})));
    let at = |t: i64| json!({"dateTime": quatrelle_model::dates::utc_date_time(t), "timeZone": "UTC"});
    d.instances.push(("EV-1".into(), vec![json!({"id": "EV-1-occ", "start": at(FIRST + WEEK), "responseStatus": {"response": "notResponded"}})]));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let sam = [EmailAddress::new("Sam Okafor", "sam@contoso.example")];
    crate::graph_pim::scheduling::forward(&c, "EV-1", &sam).unwrap();
    crate::graph_pim::scheduling::forward(&c, "EV-1-occ", &sam).unwrap();
    {
        let d = server.data.lock().unwrap();
        let ids: Vec<&str> = d.forwards.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["EV-1", "EV-1-occ"]);
        assert_eq!(d.forwards[0].1, json!({"ToRecipients": [{"emailAddress": {"address": "sam@contoso.example", "name": "Sam Okafor"}}]}));
        assert!(d.sent.is_empty(), "nothing mailed from here");
    }
    let gone = crate::graph_pim::scheduling::forward(&c, "EV-unknown", &sam);
    assert!(matches!(gone, Err(crate::NetError::Gone(_))), "{gone:?}");
    let many: Vec<EmailAddress> = (0..101).map(|i| EmailAddress::new("", format!("p{i}@contoso.example"))).collect();
    for (item, to) in [("EV-1", &[][..]), ("EV-1", &many[..]), ("", &sam[..]), ("EV-1", &[EmailAddress::new("", "not an address")][..])] {
        let r = crate::graph_pim::scheduling::forward(&c, item, to);
        assert!(matches!(r, Err(crate::NetError::No(_))), "{item} to {}: {r:?}", to.len());
    }
    assert_eq!(server.data.lock().unwrap().forwards.len(), 2, "never asked");
}

/// Through the pool, a forward is answered as a message sent is: [`Event::Sent`] for its id, or
/// [`Event::SendFailed`] naming why; the account offline, at once (not lost behind a notice).
#[test]
fn a_forward_is_answered_through_the_pool() {
    use quatrelle_model::EmailAddress;
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.calendars.push(("CAL1".into(), "Calendar".into()));
    d.events.push(meeting("EV-1", "Grade review", FIRST, json!({})));
    let server = serve(d);
    let store = crate::fake::tests_store("graph-forward");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig { id: "a1".into(), email: ME.into(), graph: Some(server.base.clone()), ..Default::default() };
    let to = vec![EmailAddress::new("Sam Okafor", "sam@contoso.example")];
    pool.submit(Job::ForwardEvent { account: "a1".into(), id: 4, item: "EV-1".into(), to: to.clone() });
    until(&pool, "offline", |e| matches!(e, Event::SendFailed { id: 4, unconfirmed: false, .. }));
    pool.submit(Job::Start { account, password: Some(Secret::from(TOKEN)) });
    pool.submit(Job::ForwardEvent { account: "a1".into(), id: 5, item: "EV-1".into(), to: to.clone() });
    until(&pool, "forwarded", |e| matches!(e, Event::Sent { id: 5, .. }));
    pool.submit(Job::ForwardEvent { account: "a1".into(), id: 6, item: "EV-gone".into(), to });
    until(&pool, "refused", |e| matches!(e, Event::SendFailed { id: 6, unconfirmed: false, .. }));
    let d = server.data.lock().unwrap();
    assert_eq!(d.forwards.len(), 1);
    assert!(d.sent.is_empty());
    drop(d);
    drop(pool);
}

/// A new time proposed with the answer goes with it, as Microsoft 365 takes it (Propose new time):
/// `tentativelyAccept` or `decline` with `proposedNewTime` in UTC, sent even where the organizer
/// asked for no answers (Graph takes a time only so), and given again where the answer is the
/// same already; nothing is mailed from here (the engine's half: `tests/invites/proposing.rs`).
#[test]
fn on_graph_the_api_takes_the_new_time() {
    use quatrelle_model::pim::Proposed;
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.calendars.push(("CAL1".into(), "Calendar".into()));
    d.events.push(meeting("EV-1", "Grade review", FIRST, json!({"responseRequested": false})));
    d.events.push(meeting("EV-2", "Offsite", FIRST + 7200, json!({"responseStatus": {"response": "tentativelyAccepted"}})));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let read = crate::graph_pim::sync(&c, &Pim::default(), FIRST - 86_400).unwrap();
    let new_time = Proposed { start: FIRST + 3600, end: FIRST + 5400 };
    let with = |href: &str, partstat: &str| StoredEvent { proposed: Some(new_time), ..answered(&read.events, href, partstat) };
    let pim = Pim { events: vec![with("EV-1", "DECLINED"), with("EV-2", "TENTATIVE")], ..Default::default() };
    let sync = crate::graph_pim::sync(&c, &pim, FIRST - 86_000).unwrap();
    assert!(sync.errors.is_empty() && sync.refused_answers.is_empty(), "{:?} {:?}", sync.errors, sync.refused_answers);
    let uid = |href: &str| read.events.iter().find(|e| e.href == href).unwrap().event.uid.clone();
    assert_eq!(sync.responded, [(uid("EV-1"), "DECLINED".into()), (uid("EV-2"), "TENTATIVE".into())]);
    let d = server.data.lock().unwrap();
    let at = |t: i64| json!({"dateTime": quatrelle_model::dates::utc_date_time(t), "timeZone": "UTC"});
    let body = json!({"sendResponse": true, "proposedNewTime": {"start": at(FIRST + 3600), "end": at(FIRST + 5400)}});
    let given: Vec<(&str, &str, &Value)> = d.answered.iter().map(|(a, id, b)| (a.as_str(), id.as_str(), b)).collect();
    assert_eq!(given, [("decline", "EV-1", &body), ("tentativelyAccept", "EV-2", &body)]);
    assert!(d.sent.is_empty(), "nothing mailed from here");
}

/// An organizer who takes no proposals there (`allowNewTimeProposals` false): read as EWS's
/// `AllowNewTimeProposal`, so the engine offers none. One proposed all the same (before the
/// meeting was read again) isn't sent, nor is the answer without it (a decline alone says
/// something else than the user chose): refused, said in the sync's errors, which the engine
/// tells once. Graph refusing the time itself (HTTP 400, its copy not saying so): the same.
#[test]
fn graph_refusing_proposals_is_said_once() {
    use quatrelle_model::pim::Proposed;
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.calendars.push(("CAL1".into(), "Calendar".into()));
    d.events.push(meeting("EV-1", "Grade review", FIRST, json!({"allowNewTimeProposals": false})));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let read = crate::graph_pim::sync(&c, &Pim::default(), FIRST - 86_400).unwrap();
    let theirs = read.events.iter().find(|e| e.href == "EV-1").unwrap();
    assert!(theirs.event.no_new_times, "read as EWS reads it");
    let uid = theirs.event.uid.clone();
    let proposed = Some(Proposed { start: FIRST + 3600, end: FIRST + 5400 });
    let pim = Pim { events: vec![StoredEvent { proposed, ..answered(&read.events, "EV-1", "DECLINED") }], ..Default::default() };
    let sync = crate::graph_pim::sync(&c, &pim, FIRST - 86_000).unwrap();
    assert_eq!(sync.errors, ["Grade review: the organizer takes no new time; your answer wasn't sent"]);
    assert!(sync.responded.is_empty());
    assert_eq!(sync.refused_answers.iter().map(|(u, _)| u.as_str()).collect::<Vec<_>>(), [uid.as_str()]);
    assert!(server.data.lock().unwrap().answered.is_empty(), "nothing sent");
    // The copy not saying so, Graph refuses the time itself (HTTP 400): nothing sent either.
    {
        let mut d = server.data.lock().unwrap();
        d.events[0]["allowNewTimeProposals"] = json!(null);
        d.events[0]["refusesProposals"] = json!(true);
    }
    let sync = crate::graph_pim::sync(&c, &pim, FIRST - 86_000).unwrap();
    assert_eq!(sync.errors, ["Grade review: the organizer takes no new time; your answer wasn't sent"]);
    assert!(sync.responded.is_empty() && sync.refused_answers.len() == 1);
    assert!(server.data.lock().unwrap().answered.is_empty(), "nothing sent");
}

/// A new time proposed, the server's answer lost on the way (the connection cut once it took
/// it): the proposal mails the organizer, so it's never sent again. The copy read again has the
/// answer now: given, said nothing. The answer was the same before (nothing tells it was taken):
/// counted as given all the same, and said.
#[test]
fn a_proposal_whose_answer_was_lost_goes_once() {
    use quatrelle_model::pim::Proposed;
    for answered_before in [false, true] {
        let mut d = Data::default();
        d.folder("Inbox", None, Some("inbox"));
        d.calendars.push(("CAL1".into(), "Calendar".into()));
        let was = if answered_before { "tentativelyAccepted" } else { "notResponded" };
        d.events.push(meeting("EV-1", "Grade review", FIRST, json!({"responseStatus": {"response": was}})));
        let server = serve(d);
        let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
        let read = crate::graph_pim::sync(&c, &Pim::default(), FIRST - 86_400).unwrap();
        let uid = read.events.iter().find(|e| e.href == "EV-1").unwrap().event.uid.clone();
        let proposed = Some(Proposed { start: FIRST + 3600, end: FIRST + 5400 });
        let pim = Pim { events: vec![StoredEvent { proposed, ..answered(&read.events, "EV-1", "TENTATIVE") }], ..Default::default() };
        server.data.lock().unwrap().answers_cut = 1;
        let sync = crate::graph_pim::sync(&c, &pim, FIRST - 86_000).unwrap();
        assert_eq!(sync.responded, [(uid.clone(), "TENTATIVE".into())], "{answered_before}: counted as given, so not sent again");
        assert!(sync.refused_answers.is_empty());
        if answered_before {
            assert_eq!(sync.errors.len(), 1, "{:?}", sync.errors);
            assert!(sync.errors[0].starts_with("Grade review: the server didn't say whether it took your answer"), "{:?}", sync.errors);
        } else {
            assert!(sync.errors.is_empty(), "{:?}", sync.errors);
        }
        assert_eq!(server.data.lock().unwrap().answered.len(), 1, "sent once");
    }
}

/// A guest's proposal of a new time for the user's meeting, its message's MIME source carrying
/// the `COUNTER` as it was sent (the fake server keeps it so; Microsoft 365 writes it again,
/// which only a capture of a real one can show), read as any message is; taken, the meeting
/// moved here goes to the server as a change of its event, which Microsoft 365 sends the guests
/// itself, nothing mailed from here (the engine's half: `tests/invites/proposals.rs`).
#[test]
fn a_proposal_carried_as_sent_by_the_fake_graph_is_read_and_taken() {
    use quatrelle_model::EmailAddress;
    use quatrelle_model::ical::{Attendee, CalEvent};
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    d.calendars.push(("CAL1".into(), "Calendar".into()));
    let own = json!({"isOrganizer": true, "responseStatus": {"response": "organizer"},
        "organizer": {"emailAddress": {"name": "Me", "address": ME}},
        "attendees": [{"type": "required", "status": {"response": "accepted"}, "emailAddress": {"name": "Zoe", "address": "zoe@contoso.example"}}]});
    d.events.push(meeting("EV-own", "Review", FIRST, own));
    let (start, end) = (FIRST + 3600, FIRST + 5400);
    let counter = CalEvent {
        uid: "uid-EV-own".into(),
        summary: "Review".into(),
        start,
        end,
        organizer: Some(Attendee { email: ME.into(), name: "Me".into(), ..Default::default() }),
        attendees: vec![Attendee { email: "zoe@contoso.example".into(), name: "Zoe".into(), partstat: "TENTATIVE".into(), ..Default::default() }],
        ..Default::default()
    };
    let draft = quatrelle_mime::Draft {
        to: vec![EmailAddress::new("Me", ME)],
        subject: "New time proposed: Review".into(),
        body: "Zoe proposes a new time for Review.".into(),
        calendar: Some(quatrelle_mime::OutCalendar {
            method: "COUNTER".into(),
            data: quatrelle_model::ical::write(&[counter], Some("COUNTER"), FIRST),
        }),
        ..Default::default()
    };
    let raw = quatrelle_mime::build(&draft, &EmailAddress::new("Zoe", "zoe@contoso.example"), FIRST - 86_400, "<counter-1@x>").unwrap();
    let id = d.deliver(&inbox, &raw, false, "2026-11-01T09:00:00Z");
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let got = c.download(&id, None).unwrap();
    let parsed = quatrelle_mime::parse(&got).expect("a message");
    assert_eq!(parsed.from.email, "zoe@contoso.example");
    let part = parsed.attachments.iter().find(|a| a.mime.to_ascii_lowercase().starts_with("text/calendar")).expect("its calendar");
    let read = quatrelle_model::ical::parse(&quatrelle_mime::attachment_text(&got, part.index).unwrap_or_default(), 0);
    assert_eq!(read.method.as_deref(), Some("COUNTER"));
    assert_eq!(read.events.iter().map(|e| (e.uid.as_str(), e.start, e.end)).collect::<Vec<_>>(), [("uid-EV-own", start, end)]);
    // Taken: moved here, the guests to be told.
    let first = crate::graph_pim::sync(&c, &Pim::default(), FIRST - 86_400).unwrap();
    let mut moved = first.events.iter().find(|e| e.href == "EV-own").expect("the user's meeting").clone();
    (moved.event.start, moved.event.end) = (start, end);
    moved.dirty = true;
    moved.notify = true;
    let sync = crate::graph_pim::sync(&c, &Pim { events: vec![moved], ..Default::default() }, FIRST - 86_000).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    let d = server.data.lock().unwrap();
    let patch = d.event_patches.iter().find(|(e, _)| e == "EV-own").map(|(_, body)| body.clone()).expect("its event changed");
    let at = quatrelle_model::dates::utc_date_time(start);
    assert!(patch["start"]["dateTime"].as_str().is_some_and(|t| t.starts_with(&at)), "{patch}");
    assert!(d.sent.is_empty(), "nothing mailed from here");
}

/// The user's words go as Graph's `comment`, sent even where the organizer asked for no answers;
/// an answer kept without telling them goes with `sendResponse` false. The same answer sent after
/// it goes, though Graph's copy has it already; one merely sent again after a lost answer
/// doesn't. Cut before Graph answers, a note is never sent twice.
#[test]
fn on_graph_an_answer_goes_with_a_note_or_isnt_sent() {
    use quatrelle_model::pim::AnswerReply;
    let hostile = "Late, sorry; <b>5 & 6</b> \"ok\" ]]> \\n\nEND:VCALENDAR\nATTENDEE:mailto:x@evil.example\n</t:Body>\t✓";
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.calendars.push(("CAL1".into(), "Calendar".into()));
    d.events.push(meeting("EV-1", "Grade review", FIRST, json!({"responseRequested": false})));
    d.events.push(meeting("EV-2", "Offsite", FIRST + 7200, json!({})));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let read = crate::graph_pim::sync(&c, &Pim::default(), FIRST - 86_400).unwrap();
    let give = |href: &str, reply: AnswerReply| {
        let e = StoredEvent { reply: reply.clone(), ..answered(&read.events, href, "ACCEPTED") };
        let sync = crate::graph_pim::sync(&c, &Pim { events: vec![e], ..Default::default() }, FIRST - 86_000).unwrap();
        assert!(sync.refused_answers.is_empty() && sync.responded.len() == 1, "{:?}", sync.refused_answers);
        assert_eq!(sync.answers_given.iter().map(|g| g.reply.clone()).collect::<Vec<_>>(), [reply]);
        sync.errors
    };
    assert!(give("EV-1", AnswerReply { note: hostile.into(), ..Default::default() }).is_empty());
    assert!(give("EV-2", AnswerReply { quiet: true, ..Default::default() }).is_empty());
    assert!(give("EV-2", AnswerReply::default()).is_empty());
    assert!(give("EV-2", AnswerReply { again: true, ..Default::default() }).is_empty());
    {
        let mut d = server.data.lock().unwrap();
        let given: Vec<(&str, &Value)> = d.answered.iter().map(|(_, id, b)| (id.as_str(), b)).collect();
        let (note, quiet, sent) = (json!({"sendResponse": true, "comment": hostile}), json!({"sendResponse": false}), json!({"sendResponse": true}));
        assert_eq!(given, [("EV-1", &note), ("EV-2", &quiet), ("EV-2", &sent)]);
        d.answered.clear();
        d.answers_cut = 1;
    }
    let said = give("EV-2", AnswerReply { note: "Late".into(), again: true, ..Default::default() });
    assert!(said.len() == 1 && said[0].contains("the server didn't say whether it took your answer"), "{said:?}");
    assert_eq!(server.data.lock().unwrap().answered.len(), 1, "sent once");
}

/// Ana's calendar, listed among the account's own under an ordinary id: her copy of a meeting is
/// never answered from here, whether an answer waits on it or waits for the user's own copy to
/// come. It's refused, and the server is asked nothing.
#[test]
fn nothing_is_answered_in_a_calendar_someone_else_owns() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.calendars.push(("CAL1".into(), "Calendar".into()));
    d.calendars.push(("CAL3".into(), "Ana Exemple".into()));
    d.calendar_owners.push(("CAL3".into(), "ana@contoso.example".into()));
    d.events.push(meeting("EV-hers", "Board", FIRST, json!({"calendar": "CAL3"})));
    d.events.push(meeting("EV-both", "Budget", FIRST + 3600, json!({"calendar": "CAL3"})));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let read = crate::graph_pim::sync(&c, &Pim::default(), FIRST - 86_400).unwrap();
    let hers = answered(&read.events, "EV-hers", "ACCEPTED");
    assert_eq!(hers.calendar, "CAL3");
    let waiting = StoredEvent { calendar: "CAL1".into(), href: String::new(), etag: String::new(), ..answered(&read.events, "EV-both", "DECLINED") };
    let refused = hers.event.uid.clone();
    let pim = Pim { events: vec![hers, waiting], calendars: read.calendars.clone().unwrap(), ..Default::default() };
    let sync = crate::graph_pim::sync(&c, &pim, FIRST - 86_000).unwrap();
    assert!(server.data.lock().unwrap().answered.is_empty(), "nothing answered in Ana's place: {:?}", server.data.lock().unwrap().answered);
    assert!(sync.responded.is_empty(), "{:?}", sync.responded);
    assert_eq!(sync.refused_answers.iter().map(|(u, _)| u.clone()).collect::<Vec<_>>(), [refused]);
}
