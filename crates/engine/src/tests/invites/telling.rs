// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: an answer to an invitation with a few words for its organizer, or kept in the
//! calendar without telling them, from the message and from the calendar; the same answer sent
//! after that. By mail (IMAP, CalDAV), and as Exchange and Microsoft 365 are handed it (their
//! halves: `net`'s `fake_ews/tests/answers.rs`, `fake_graph/tests/answers.rs`,
//! `fake_dav/scheduling/storing.rs`).

use quatrelle_model::ical;
use quatrelle_model::pim::{AnswerGiven, AnswerReply, MAX_ANSWER_NOTE};

use super::arrival::{OWN, RILEY, arrive_all, imap_session, message, on_server};
use super::forwarding::{UID, mailed, mix_review, nothing_went, on_exchange, with_meeting};
use super::*;

/// Words hostile to iCalendar, to XML and to a mail's text.
const HOSTILE: &str = "Late, sorry; <b>5 & 6</b> \"ok\" ]]> \\n\nEND:VCALENDAR\nATTENDEE:mailto:x@evil.example\n</t:Body>\t✓";

fn mine(e: &CalEvent) -> &str {
    e.attendees.iter().find(|a| a.email == RILEY).map_or("", |a| a.partstat.as_str())
}

/// The words in an answer's calendar.
fn comment(e: &CalEvent) -> Vec<String> {
    e.extra.iter().filter_map(|l| l.strip_prefix("COMMENT:")).map(ical::unescape).collect()
}

/// By mail: the words are in the answer's text and in its `COMMENT`, whatever they hold, folded
/// and escaped so nothing of them is read as the calendar's; the organizer's own comment isn't
/// sent back as the user's.
#[test]
fn a_note_goes_with_the_answer_by_mail() {
    let (mut s, id) = with_meeting("telling-note");
    s.pim_mut(&id).events[0].event.extra.push("COMMENT:Bring the stems".into());
    s.run("event.respond", &json!({"uid": UID, "answer": "tentative", "note": format!("  {HOSTILE}\r\n")})).unwrap();
    let sent = mailed(&s.take_jobs());
    assert_eq!(sent.len(), 1);
    let r = &sent[0];
    assert_eq!((r.calendar.method.as_deref(), r.recipients.as_slice()), (Some("REPLY"), &[ANA.1.to_string()][..]));
    assert!(r.text.replace("\r\n", "\n").contains(HOSTILE), "{}", r.text);
    let [e] = r.calendar.events.as_slice() else { panic!("one part: {}", r.ics) };
    assert_eq!(comment(e), [HOSTILE]);
    assert_eq!(e.attendees.iter().map(|a| (a.email.as_str(), a.partstat.as_str())).collect::<Vec<_>>(), [(RILEY, "TENTATIVE")]);
    assert_eq!(r.ics.matches("END:VCALENDAR").count(), 2, "its own end, and the words': {}", r.ics);
    assert_eq!(r.ics.lines().filter(|l| *l == "END:VCALENDAR").count(), 1, "{}", r.ics);
    assert!(r.ics.split("\r\n").all(|l| l.len() <= 75), "folded: {}", r.ics);
    // Without words, as ever.
    s.run("event.respond", &json!({"uid": UID, "answer": "accepted", "note": " \n"})).unwrap();
    let sent = mailed(&s.take_jobs());
    assert!(sent.len() == 1 && comment(&sent[0].calendar.events[0]).is_empty(), "{}", sent[0].ics);
    done(s);
}

/// Not sent: the calendar has the answer and nothing is mailed, from the calendar and from the
/// message; sent after that, it goes.
#[test]
fn an_answer_kept_quiet_is_in_the_calendar_and_isnt_mailed() {
    let (mut s, id) = with_meeting("telling-quiet");
    for (answer, stat) in [("tentative", "TENTATIVE"), ("accepted", "ACCEPTED")] {
        let r = s.run("event.respond", &json!({"uid": UID, "answer": answer, "send": false})).unwrap();
        assert_eq!((r["answer"].as_str(), r["sent"].as_bool()), (Some(stat), Some(false)));
        assert!(mailed(&s.take_jobs()).is_empty(), "{answer}");
        assert_eq!(mine(&s.pim[&id].events[0].event), stat);
    }
    let r = s.run("event.respond", &json!({"uid": UID, "answer": "accepted"})).unwrap();
    assert_eq!(r["sent"], true);
    assert_eq!(mailed(&s.take_jobs()).len(), 1, "the same answer, sent now");
    // Declined, out of the calendar: a server that schedules is asked to tell nobody either.
    let r = s.run("event.respond", &json!({"uid": UID, "answer": "declined", "send": false})).unwrap();
    assert_eq!((r["answer"].as_str(), r["sent"].as_bool()), (Some("DECLINED"), Some(false)));
    assert!(mailed(&s.take_jobs()).is_empty());
    let p = &s.pim[&id];
    assert!(p.events.iter().all(|e| e.event.uid != UID) && p.deleted.iter().all(|t| t.quiet) && !p.deleted.is_empty(), "{:?}", p.deleted);
    done(s);

    let filed = |s: &Session| {
        let st = s.store.as_ref().unwrap().load_folder("sample", "Sent").unwrap();
        st.messages.iter().filter(|m| m.subject.ends_with(": Mix review")).count()
    };
    let mut s = sample_session("telling-quiet-message");
    let asked = CalEvent { attendees: vec![me("NEEDS-ACTION")], ..mix_review(RILEY) };
    deliver(&mut s, 1, ANA, "REQUEST", std::slice::from_ref(&asked), NOW);
    s.run("invite.respond", &json!({"answer": "accepted", "send": false})).unwrap();
    assert_eq!((mine(&parts(&s, UID)[0].event), filed(&s)), ("ACCEPTED", 0));
    deliver(&mut s, 2, ANA, "REQUEST", &[CalEvent { sequence: 3, ..asked.clone() }], NOW + 60);
    s.run("invite.respond", &json!({"answer": "declined", "send": false})).unwrap();
    assert_eq!((parts(&s, UID).len(), filed(&s)), (0, 0), "declined, out of the calendar");
    deliver(&mut s, 3, ANA, "REQUEST", &[CalEvent { sequence: 4, ..asked }], NOW + 120);
    s.run("invite.respond", &json!({"answer": "accepted", "note": "Back in"})).unwrap();
    assert_eq!(filed(&s), 1);
    done(s);
}

/// What can't go is refused before anything changes: words with an answer that isn't sent, too
/// many of them, a `send` that isn't yes or no, or words from an account that can't send.
#[test]
fn a_note_that_cant_go_is_refused_and_nothing_changes() {
    let (mut s, id) = with_meeting("telling-refused");
    let before = s.pim[&id].events.clone();
    let long = "é".repeat(MAX_ANSWER_NOTE + 1);
    for with in [json!({"note": "Late", "send": false}), json!({"note": long}), json!({"note": 5}), json!({"send": "no"})] {
        let mut p = json!({"uid": UID, "answer": "declined"});
        p.as_object_mut().unwrap().extend(with.as_object().unwrap().clone());
        let r = s.run("event.respond", &p);
        assert!(matches!(&r, Err(CmdError::Params(_))), "{r:?}");
    }
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == id) {
        a.config.smtp.host.clear();
    }
    let r = s.run("event.respond", &json!({"uid": UID, "answer": "declined", "note": "Late"}));
    assert!(matches!(&r, Err(CmdError::Disabled(_))), "{r:?}");
    assert!(nothing_went(&s.take_jobs()));
    assert_eq!(s.pim[&id].events, before);
    done(s);
}

/// On Exchange and Microsoft 365: how the answer is told waits with it for the server, nothing is
/// mailed from here, and the same answer sent after one kept quiet is asked for again. One given
/// here while a sync carries another isn't taken for given by that sync's result.
#[test]
fn exchange_is_handed_how_the_answer_is_told() {
    for graph in [false, true] {
        let asked = CalEvent { attendees: vec![me("NEEDS-ACTION")], ..mix_review(RILEY) };
        let mut s = on_exchange(&format!("telling-exchange-{graph}"), graph, "S1", asked);
        let uid = s.pim["sample"].events[0].event.uid.clone();
        let waiting = |s: &Session| {
            let e = &s.pim["sample"].events[0];
            (e.respond.clone(), e.reply.clone())
        };
        let accepted = || Some("ACCEPTED".to_string());
        let quiet = AnswerReply { quiet: true, ..Default::default() };
        s.run("event.respond", &json!({"uid": UID, "answer": "accepted", "send": false})).unwrap();
        assert_eq!(waiting(&s), (accepted(), quiet.clone()), "{graph}");
        // Sent now, that sync on its way.
        s.run("event.respond", &json!({"uid": UID, "answer": "accepted", "note": "On my way"})).unwrap();
        let now = AnswerReply { note: "On my way".into(), again: true, ..Default::default() };
        assert_eq!(waiting(&s), (accepted(), now.clone()), "{graph}");
        assert!(mailed(&s.take_jobs()).is_empty(), "{graph}: the server tells the organizer");
        let given = |reply: &AnswerReply| DavSync {
            responded: vec![(uid.clone(), "ACCEPTED".into())],
            answers_given: vec![AnswerGiven { uid: uid.clone(), at: None, answer: "ACCEPTED".into(), reply: reply.clone(), proposed: None }],
            checked: NOW,
            ..Default::default()
        };
        s.apply_dav("sample", &given(&quiet));
        assert_eq!(waiting(&s), (accepted(), now.clone()), "{graph}: still to go");
        s.apply_dav("sample", &given(&now));
        assert_eq!(waiting(&s), (None, AnswerReply::default()), "{graph}");
        assert!(!s.pim["sample"].events[0].dirty);
        // The same answer again, as it was told already: asked for all the same.
        s.run("event.respond", &json!({"uid": UID, "answer": "accepted"})).unwrap();
        assert!(waiting(&s).1.again, "{graph}");
        done(s);
    }
}

/// An answer to be sent again that the server refuses isn't taken for given because its copy
/// has that answer (it had it before).
#[test]
fn an_answer_sent_again_and_refused_isnt_taken_for_given() {
    let mut s = on_exchange("telling-again-refused", true, "S1", CalEvent { my_answer: "ACCEPTED".into(), ..mix_review(RILEY) });
    let copy = s.pim["sample"].events[0].clone();
    s.run("event.respond", &json!({"uid": UID, "answer": "accepted"})).unwrap();
    let sync = DavSync { refused_answers: vec![(UID.into(), "the server is busy".into())], events: vec![copy], checked: NOW, ..Default::default() };
    s.apply_dav("sample", &sync);
    assert_eq!(parts(&s, UID)[0].respond.as_deref(), Some("ACCEPTED"), "sent again at the next sync");
    done(s);
}

/// The words of an answer the server refuses at two syncs running aren't lost with it: the notice
/// has them, with what they answered, and they're kept with the other sync issues, as written.
/// Refused once, they still wait with the answer; an answer without words is said as before.
#[test]
fn a_refused_answers_words_can_be_taken_back() {
    for graph in [false, true] {
        let asked = CalEvent { attendees: vec![me("NEEDS-ACTION")], ..mix_review(RILEY) };
        let mut s = on_exchange(&format!("telling-refused-note-{graph}"), graph, "S1", asked);
        let copy = s.pim["sample"].events[0].clone();
        let refused = DavSync {
            refused_answers: vec![(copy.event.uid.clone(), "the server is busy".into())],
            events: vec![copy.clone()],
            checked: NOW,
            ..Default::default()
        };
        s.run("event.respond", &json!({"uid": UID, "answer": "tentative", "note": HOSTILE})).unwrap();
        s.apply_dav("sample", &refused);
        assert_eq!(s.pim["sample"].events[0].reply.note, HOSTILE, "sent again at the next sync");
        assert!(s.notices.iter().all(|n| n.answer.is_none()));
        s.apply_dav("sample", &refused);
        let n = s.notices.iter().rfind(|n| n.error).expect("said");
        let back = n.answer.as_deref().expect("with its words");
        assert_eq!((back.note.as_str(), back.answer.as_str(), back.occurrence), (HOSTILE, "TENTATIVE", None), "{graph}");
        assert_eq!((back.account.as_str(), back.calendar.as_str(), back.uid.as_str()), ("sample", copy.calendar.as_str(), copy.event.uid.as_str()));
        assert!(n.text.contains("the server is busy") && n.text.contains("Sync Issues"), "{}", n.text);
        let store = s.store.clone().unwrap();
        let kept = store.load_folder(crate::SYNC_ISSUES, crate::CONFLICTS).unwrap();
        let [m] = &kept.messages[..] else { panic!("{graph}: {} kept", kept.messages.len()) };
        let text = quatrelle_mime::parse(&store.read_body(&m.key).unwrap()).unwrap().text;
        assert!(m.subject.contains(&copy.event.summary) && text.replace("\r\n", "\n").contains(HOSTILE), "{text}");
        done(s);
    }
    let mut s = on_exchange("telling-refused-plain", true, "S1", CalEvent { attendees: vec![me("NEEDS-ACTION")], ..mix_review(RILEY) });
    let copy = s.pim["sample"].events[0].clone();
    s.run("event.respond", &json!({"uid": UID, "answer": "accepted"})).unwrap();
    let refused = DavSync { refused_answers: vec![(copy.event.uid.clone(), "no".into())], events: vec![copy], checked: NOW, ..Default::default() };
    s.apply_dav("sample", &refused);
    s.apply_dav("sample", &refused);
    let n = s.notices.iter().rfind(|n| n.error).expect("said");
    assert!(n.answer.is_none() && !n.text.contains("Sync Issues"), "{}", n.text);
    assert!(s.account(crate::SYNC_ISSUES).is_none(), "nothing to keep");
    done(s);
}

/// A colleague's meeting as a calendar server that schedules put it in the user's calendar.
fn scheduled(name: &str) -> (Session, String) {
    let (mut s, id) = imap_session(name, false);
    let mut event = mix_review(RILEY);
    event.attendees[0].partstat = "NEEDS-ACTION".into();
    let copy = StoredEvent { calendar: OWN.into(), href: format!("{OWN}mix.ics"), etag: "\"1\"".into(), event, ..Default::default() };
    on_server(&mut s, &id, Some(OWN), true, vec![copy]);
    s.take_jobs();
    (s, id)
}

/// The sync that stored the user's copy.
fn stored(s: &mut Session, id: &str) {
    let copy = s.pim[id].events.iter().find(|e| e.event.uid == UID).cloned().unwrap();
    let pushed = StoredEvent { etag: "\"2\"".into(), dirty: false, ..copy };
    let sync = DavSync { pushed_events: vec![pushed], auto_schedule: Some(true), checked: NOW, ..Default::default() };
    s.apply(Event::DavSynced { account: id.into(), sync: Box::new(sync) });
}

/// On a calendar server that schedules, an answer kept quiet makes the copy the user's own (the
/// server leaves it to Quatrelle), takes back the one still waiting to be told, and mails
/// nothing; the answers sent after it go by mail. Words go by mail too, as no server carries them.
#[test]
fn a_calendar_server_that_schedules_is_kept_quiet() {
    let (mut s, id) = scheduled("telling-scheduled");
    s.run("event.respond", &json!({"uid": UID, "answer": "accepted"})).unwrap();
    assert_eq!(s.pim[&id].notices.len(), 1);
    s.run("event.respond", &json!({"uid": UID, "answer": "tentative", "send": false})).unwrap();
    let p = &s.pim[&id];
    assert!(p.notices.is_empty(), "{:?}", p.notices);
    assert_eq!(p.guest_copies, [UID]);
    assert_eq!(p.events[0].reply, AnswerReply { quiet: true, answer: "TENTATIVE".into(), ..Default::default() });
    stored(&mut s, &id);
    assert!(mailed(&s.take_jobs()).is_empty());
    assert!(s.pim[&id].events[0].reply.is_plain() && !s.pim[&id].events[0].dirty);
    s.run("event.respond", &json!({"uid": UID, "answer": "tentative"})).unwrap();
    stored(&mut s, &id);
    let sent = mailed(&s.take_jobs());
    assert!(sent.len() == 1 && sent[0].calendar.events[0].attendees[0].partstat == "TENTATIVE", "{}", sent.len());
    done(s);

    let (mut s, id) = scheduled("telling-scheduled-note");
    s.run("event.respond", &json!({"uid": UID, "answer": "accepted", "note": "Late"})).unwrap();
    assert!(mailed(&s.take_jobs()).is_empty(), "not before the server has it");
    stored(&mut s, &id);
    let sent = mailed(&s.take_jobs());
    assert_eq!(sent.iter().flat_map(|m| comment(&m.calendar.events[0])).collect::<Vec<_>>(), ["Late"]);
    done(s);

    // Declined from its message: its copy goes, the server asked to tell nobody.
    let (mut s, id) = scheduled("telling-scheduled-declined");
    let raw = message(1, ANA.1, "REQUEST", &[CalEvent { sequence: 3, ..mix_review(RILEY) }]);
    let keys = arrive_all(&mut s, &id, &[(1, raw)], true, quatrelle_model::MessageKind::MeetingRequest);
    s.apply(Event::FolderChanged { account: id.clone(), folder: "INBOX".into() });
    s.run("folder.open", &json!({"account": id, "folder": "INBOX"})).unwrap();
    s.run("list.open", &json!({"key": keys[0].to_id()})).unwrap();
    s.take_jobs();
    s.run("invite.respond", &json!({"answer": "declined", "send": false})).unwrap();
    let p = &s.pim[&id];
    assert!(p.events.is_empty() && p.notices.is_empty(), "{:?} {:?}", p.events, p.notices);
    assert_eq!(p.deleted.iter().map(|t| (t.href.clone(), t.quiet)).collect::<Vec<_>>(), [(format!("{OWN}mix.ics"), true)]);
    assert!(mailed(&s.take_jobs()).is_empty());
    done(s);
}
