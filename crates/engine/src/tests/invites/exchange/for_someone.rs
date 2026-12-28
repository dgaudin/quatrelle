// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a meeting's message received for someone else, whose delegate the user is. Its
//! server says so; the user's own ways are closed to it, and an answer in that person's name goes
//! to the network layer whole, once, naming them.

use quatrelle_model::job::{AnswerFor, AnsweredFor, Principal, ReceivedFor, TheirMeeting, Whose};
use quatrelle_model::{Folder, FolderRole, MessageKey};

use super::*;
use crate::{ForSomeone, Received};

const CLAIRE: &str = "claire@studio.example";

fn claire() -> Principal {
    Principal { address: CLAIRE.into(), name: "Claire Roy".into() }
}

fn there(answer: &str) -> TheirMeeting {
    TheirMeeting::There { answer: answer.into(), overlaps: Some(2) }
}

fn inbox_open(s: &mut Session, key: &MessageKey) {
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
}

/// What the server is asked about messages, among these jobs: the number, the messages, and
/// whether the meeting is to be looked at.
fn asked(jobs: &[Job]) -> Vec<(u64, Vec<(MessageKey, Option<String>)>, bool)> {
    jobs.iter()
        .filter_map(|j| match j {
            Job::ReceivedFor { ask, messages, look, .. } => Some((*ask, messages.clone(), look.is_some())),
            _ => None,
        })
        .collect()
}

fn answers(jobs: &[Job]) -> Vec<(u64, MessageKey, Option<String>, AnswerFor)> {
    jobs.iter()
        .filter_map(|j| match j {
            Job::AnswerFor { ask, key, mailbox, answer, .. } => Some((*ask, key.clone(), mailbox.clone(), answer.as_ref().clone())),
            _ => None,
        })
        .collect()
}

/// The server's word on the last thing asked: `whose`, and how the meeting is there.
fn told(s: &mut Session, jobs: &[Job], whose: Whose, meeting: Option<TheirMeeting>) {
    let list = asked(jobs);
    let Some((ask, messages, _)) = list.last() else { panic!("nothing asked: {jobs:?}") };
    let told = messages.iter().map(|(k, _)| (k.clone(), Ok(ReceivedFor { whose: whose.clone(), meeting: meeting.clone() }))).collect();
    s.apply(Event::ReceivedFor { account: "sample".into(), ask: *ask, told });
}

/// Ana's request to Claire comes to the user, her delegate: said so by the server, looked at and
/// open.
fn hers(name: &str, n: u32) -> (Session, MessageKey, CalEvent) {
    let mut s = on_exchange(name, false);
    let event = CalEvent { attendees: vec![Attendee { email: CLAIRE.into(), ..Default::default() }], ..grade_review() };
    s.take_jobs();
    let key = arrives_unasked(&mut s, n, &event);
    let jobs = s.take_jobs();
    told(&mut s, &jobs, Whose::For(claire()), None);
    inbox_open(&mut s, &key);
    let jobs = s.take_jobs();
    told(&mut s, &jobs, Whose::For(claire()), Some(there("NEEDS-ACTION")));
    (s, key, event)
}

fn received(s: &Session) -> Received {
    s.invite().expect("an invitation").received
}

fn in_inbox(s: &mut Session, key: &MessageKey) -> bool {
    s.folder_state("sample", "INBOX").messages.iter().any(|m| m.key == *key)
}

/// The commands that act on the user's own calendar, or in their name, from the open message.
const OWN_WAYS: [(&str, &str); 4] = [
    ("invite.respond", r#"{"answer": "accepted"}"#),
    ("invite.propose", r#"{"start": "2026-10-20T10:00"}"#),
    ("invite.forward", r#"{"to": "lee@film.example"}"#),
    ("invite.apply", "{}"),
];

/// None of the user's own ways does anything with the open message: refused, nothing in their
/// calendar, nothing sent.
fn own_ways_closed(s: &mut Session, says: &str) {
    for (id, params) in OWN_WAYS {
        let r = s.run(id, &serde_json::from_str(params).unwrap());
        let e = r.expect_err(id).to_string();
        assert!(e.contains(says), "{id}: {e}");
    }
    assert!(s.pim["sample"].events.iter().all(|e| e.respond.is_none() && !e.dirty), "{:?}", s.pim["sample"].events);
    let jobs = s.take_jobs();
    assert!(!mailed(&jobs) && answers(&jobs).is_empty(), "{jobs:?}");
}

/// The server is asked as a request arrives; until it has said whom it came for, nothing is
/// answered from it. The user's own then answers as before, and isn't asked about again.
#[test]
fn a_request_is_answered_once_the_server_said_whom_it_came_for() {
    let mut s = on_exchange("for-someone-asked", false);
    s.take_jobs();
    let key = arrives_unasked(&mut s, 1, &grade_review());
    let jobs = s.take_jobs();
    assert_eq!(asked(&jobs).iter().map(|(_, m, look)| (m.clone(), *look)).collect::<Vec<_>>(), [(vec![(key.clone(), None)], false)]);
    inbox_open(&mut s, &key);
    assert!(asked(&s.take_jobs()).is_empty(), "asked already");
    assert_eq!(received(&s), Received::Asking);
    own_ways_closed(&mut s, "being asked");
    told(&mut s, &jobs, Whose::Own, None);
    assert_eq!(received(&s), Received::Own);
    s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    assert_eq!(copies(&s, &grade_review().uid).first().and_then(|e| e.respond.as_deref()), Some("ACCEPTED"));
    // Known for good, by another session too.
    s.take_jobs();
    let mut again = Session::open(s.store.clone(), quatrelle_model::dates::Clock::new(NOW, 0));
    if let Some(a) = again.accounts.iter_mut().find(|a| a.config.id == "sample") {
        a.config.ews = Some("https://mail.studio.example/EWS/Exchange.asmx".into());
    }
    let b = arrives_unasked(&mut s, 2, &CalEvent { uid: "other@x".into(), ..grade_review() });
    assert_eq!(asked(&s.take_jobs()).len(), 1, "a new one is asked about: {b:?}");
    again.take_jobs();
    inbox_open(&mut again, &key);
    assert!(asked(&again.take_jobs()).is_empty(), "the first isn't");
    assert_eq!(received(&again), Received::Own);
    done(s);
}

#[test]
fn a_request_for_someone_else_says_whose_and_shuts_the_users_own_ways() {
    let (mut s, key, event) = hers("for-someone-shut", 1);
    let card = s.invite().unwrap();
    let f = ForSomeone { who: claire(), meeting: Some(there("NEEDS-ACTION")), answering: false };
    assert_eq!(card.received, Received::For(Box::new(f)));
    assert!(!card.in_calendar && card.problem.is_none() && !card.organized, "nothing of the user's calendar: {card:?}");
    own_ways_closed(&mut s, "Claire Roy <claire@studio.example>");
    // Invited too, the user has the meeting: still not answered from hers.
    s.pim_mut("sample").events.push(servers_copy(&event, false));
    assert!(!s.invite().unwrap().in_calendar);
    own_ways_closed(&mut s, "Claire Roy <claire@studio.example>");
    assert!(in_inbox(&mut s, &key));
    // A cancellation of hers takes nothing out of the user's calendar.
    let k = put_unasked(&mut s, "INBOX", 5, ANA, "off", "CANCEL", std::slice::from_ref(&event), NOW);
    s.take_jobs();
    inbox_open(&mut s, &k);
    let jobs = s.take_jobs();
    assert_eq!(asked(&jobs).iter().map(|a| a.2).collect::<Vec<_>>(), [false], "a cancellation isn't looked for in her calendar");
    told(&mut s, &jobs, Whose::For(claire()), None);
    let refused = s.run("invite.apply", &json!({})).unwrap_err().to_string();
    assert!(refused.contains(CLAIRE), "{refused}");
    assert_eq!(copies(&s, &event.uid).len(), 1, "the user's own meeting stays");
    done(s);
}

/// The answer names them, goes once, with what the user was shown; and her request goes the way of
/// an answered one, the user's own to the same meeting staying.
#[test]
fn an_answer_in_someones_name_goes_whole_and_once() {
    let (mut s, key, event) = hers("for-someone-answers", 1);
    // The user is invited to it too: their own request.
    let own = arrives_unasked(&mut s, 2, &event);
    let jobs = s.take_jobs();
    told(&mut s, &jobs, Whose::Own, None);
    inbox_open(&mut s, &key);
    let jobs = s.take_jobs();
    told(&mut s, &jobs, Whose::For(claire()), Some(there("NEEDS-ACTION")));

    // Named otherwise, or not at all: nothing goes.
    for v in
        [json!({"answer": "accepted"}), json!({"for": "eve@elsewhere.example", "answer": "accepted"}), json!({"for": CLAIRE, "answer": "perhaps"})]
    {
        s.run("invite.respondFor", &v).unwrap_err();
    }
    s.run("invite.respondFor", &json!({"for": CLAIRE, "answer": "accepted", "send": false, "note": "x"})).unwrap_err();
    assert!(answers(&s.take_jobs()).is_empty());

    let r = s.run("invite.respondFor", &json!({"for": "Claire@Studio.example", "answer": "accepted", "note": "She'll be there."})).unwrap();
    assert_eq!((r["for"].as_str(), r["answer"].as_str()), (Some(CLAIRE), Some("ACCEPTED")));
    let jobs = s.take_jobs();
    let list = answers(&jobs);
    let [(ask, k, mailbox, a)] = list.as_slice() else { panic!("{jobs:?}") };
    assert_eq!((k, mailbox), (&key, &None));
    assert_eq!(
        (a.address.as_str(), a.answer.as_str(), a.note.as_str(), a.quiet, a.seen.as_str()),
        (CLAIRE, "ACCEPTED", "She'll be there.", false, "NEEDS-ACTION")
    );
    assert_eq!((a.event.uid.as_str(), a.event.start), (event.uid.as_str(), event.start));
    assert!(!mailed(&jobs) && copies(&s, &event.uid).is_empty(), "nothing in the user's name or calendar");
    // On its way: not twice.
    assert!(matches!(received(&s), Received::For(f) if f.answering));
    assert!(s.run("invite.respondFor", &json!({"for": CLAIRE, "answer": "accepted"})).unwrap_err().to_string().contains("wait"));

    let now = ReceivedFor { whose: Whose::For(claire()), meeting: Some(there("ACCEPTED")) };
    s.apply(Event::AnsweredFor { account: "sample".into(), ask: *ask, key: key.clone(), outcome: AnsweredFor::Given { kept: true }, now: Some(now) });
    let n = s.notices.last().expect("said");
    assert!(!n.error && n.text.contains("Claire Roy <claire@studio.example>") && n.text.contains("Accepted"), "{n:?}");
    assert!(!in_inbox(&mut s, &key), "answered, her request is put away");
    assert!(in_inbox(&mut s, &own), "the user's own stays, unanswered");
    assert!(copies(&s, &event.uid).is_empty());
    done(s);
}

/// The other way round: the user's own answer leaves the request received for someone else.
#[test]
fn the_users_own_answer_leaves_someone_elses_request() {
    let (mut s, key, event) = hers("for-someone-own", 1);
    let own = arrives_unasked(&mut s, 2, &event);
    let jobs = s.take_jobs();
    told(&mut s, &jobs, Whose::Own, None);
    inbox_open(&mut s, &own);
    s.run("invite.respond", &json!({"answer": "declined"})).unwrap();
    assert!(!in_inbox(&mut s, &own));
    assert!(in_inbox(&mut s, &key), "hers is still to answer");
    done(s);
}

/// Requests from before this was asked (or the server couldn't be), to a meeting the user now
/// answers as theirs: asked about then, in one go, and those that are theirs are put away. What's
/// someone else's stays, and so does one the server still says nothing of.
#[test]
fn earlier_requests_are_asked_about_as_the_users_own_is_answered() {
    let mut s = on_exchange("for-someone-earlier", false);
    let keys: Vec<MessageKey> = (1..=4).map(|n| arrives_unasked(&mut s, n, &grade_review())).collect();
    let other = arrives_unasked(&mut s, 5, &CalEvent { uid: "other@x".into(), ..grade_review() });
    for (ask, messages, _) in asked(&s.take_jobs()) {
        let told = messages.into_iter().map(|(k, _)| (k, Err("no answer".into()))).collect();
        s.apply(Event::ReceivedFor { account: "sample".into(), ask, told });
    }
    let mine = arrives(&mut s, 6, &grade_review());
    inbox_open(&mut s, &mine);
    s.take_jobs();
    s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    assert!(!in_inbox(&mut s, &mine) && keys.iter().all(|k| in_inbox(&mut s, k)), "not before the server has said whose they are");
    let list = asked(&s.take_jobs());
    let mut named: Vec<MessageKey> = list.iter().flat_map(|(_, m, _)| m.iter().map(|(k, _)| k.clone())).collect();
    named.sort_by_key(|k| k.uid);
    // (What's opened next is asked about by itself.)
    named.dedup();
    assert!(
        list[0].1.len() == 4 && !list[0].2 && named.iter().filter(|k| **k != other).cloned().collect::<Vec<_>>() == keys,
        "one question: {list:?}"
    );
    let of = |whose: Whose| Ok(ReceivedFor { whose, meeting: None });
    let told = vec![
        (keys[0].clone(), of(Whose::Own)),
        (keys[1].clone(), of(Whose::For(claire()))),
        (keys[2].clone(), Err("the message is no longer on the server".into())),
        (keys[3].clone(), of(Whose::Own)),
    ];
    s.apply(Event::ReceivedFor { account: "sample".into(), ask: list[0].0, told });
    let there: Vec<bool> = keys.iter().map(|k| in_inbox(&mut s, k)).collect();
    assert_eq!(there, [false, true, true, false], "theirs alone are put away");
    assert!(in_inbox(&mut s, &other));
    // Told once more, nothing else moves.
    s.run("list.open", &json!({"key": keys[2].to_id()})).unwrap();
    let jobs = s.take_jobs();
    told_own(&mut s, &jobs);
    assert!(in_inbox(&mut s, &keys[2]), "opened by the user since: theirs to put away");
    done(s);
}

fn told_own(s: &mut Session, jobs: &[Job]) {
    told(s, jobs, Whose::Own, None);
}

/// A request nobody was told of (the server couldn't be asked) isn't put away with the user's own:
/// it may be someone else's.
#[test]
fn a_request_nobody_was_told_of_isnt_put_away() {
    let mut s = on_exchange("for-someone-untold", false);
    let unknown = arrives_unasked(&mut s, 1, &grade_review());
    let list = asked(&s.take_jobs());
    s.apply(Event::ReceivedFor { account: "sample".into(), ask: list[0].0, told: vec![(unknown.clone(), Err("no answer".into()))] });
    let (first, second) = (arrives(&mut s, 2, &grade_review()), arrives(&mut s, 3, &grade_review()));
    inbox_open(&mut s, &second);
    s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    assert!(!in_inbox(&mut s, &first) && !in_inbox(&mut s, &second), "the user's own");
    assert!(in_inbox(&mut s, &unknown));
    done(s);
}

/// What didn't go is said, with whose name it was in; the request stays, to be answered again.
#[test]
fn an_answer_that_didnt_go_is_said_and_can_be_given_again() {
    let (mut s, key, _) = hers("for-someone-refused", 1);
    let outcomes = [
        AnsweredFor::Refused("no right".into()),
        AnsweredFor::Changed,
        AnsweredFor::Unsure("connection lost".into()),
        AnsweredFor::Untold("not in her name".into()),
        AnsweredFor::Given { kept: false },
    ];
    for outcome in outcomes {
        s.run("invite.respondFor", &json!({"for": CLAIRE, "answer": "tentative"})).unwrap();
        let list = answers(&s.take_jobs());
        let [(ask, ..)] = list.as_slice() else { panic!("{list:?}") };
        // Another's result is nobody's.
        s.apply(Event::AnsweredFor { account: "sample".into(), ask: ask + 1, key: key.clone(), outcome: AnsweredFor::Already, now: None });
        assert!(matches!(received(&s), Received::For(f) if f.answering), "{outcome:?}");
        let n = s.notices.len();
        s.apply(Event::AnsweredFor { account: "sample".into(), ask: *ask, key: key.clone(), outcome: outcome.clone(), now: None });
        let said = s.notices.last().filter(|_| s.notices.len() > n).expect("said");
        assert!(said.error && said.text.contains(CLAIRE), "{outcome:?}: {said:?}");
        if let AnsweredFor::Refused(why) | AnsweredFor::Unsure(why) | AnsweredFor::Untold(why) = &outcome {
            assert!(said.text.contains(why.as_str()), "{said:?}");
        }
        assert_eq!(matches!(outcome, AnsweredFor::Refused(_) | AnsweredFor::Changed), said.text.contains("nothing was sent"), "{said:?}");
        assert!(in_inbox(&mut s, &key), "{outcome:?}");
        // As her calendar was: looked at again when it's asked for, or by the next opening.
        s.run("invite.lookAgain", &json!({})).unwrap();
        let jobs = s.take_jobs();
        assert!(matches!(received(&s), Received::For(f) if f.meeting.is_none()), "being looked at");
        s.run("invite.respondFor", &json!({"for": CLAIRE, "answer": "tentative"})).unwrap_err();
        told(&mut s, &jobs, Whose::For(claire()), Some(there("NEEDS-ACTION")));
    }
    // Where it can't be answered, it isn't.
    for state in [TheirMeeting::NotThere, TheirMeeting::Another, TheirMeeting::NoAccess, TheirMeeting::ReadOnly, TheirMeeting::Cancelled] {
        s.run("invite.lookAgain", &json!({})).unwrap();
        let jobs = s.take_jobs();
        told(&mut s, &jobs, Whose::For(claire()), Some(state.clone()));
        s.run("invite.respondFor", &json!({"for": CLAIRE, "answer": "accepted"})).unwrap_err();
        assert!(answers(&s.take_jobs()).is_empty(), "{state:?}");
    }
    done(s);
}

/// The message's own words are its sender's: fields that name someone else, whatever they're
/// called, change nothing of whom the server says it came for.
#[test]
fn what_a_message_says_of_itself_never_makes_it_someone_elses() {
    let mut s = on_exchange("for-someone-forged", false);
    s.take_jobs();
    let key = arrives_unasked(&mut s, 1, &grade_review());
    let store = s.store.clone().unwrap();
    let raw = store.read_body(&key).unwrap();
    let forged = format!(
        "Received-Representing: {CLAIRE}\r\nX-MS-Exchange-Organization-Delegated: true\r\nResent-From: Claire Roy <{CLAIRE}>\r\nDelivered-To: {CLAIRE}\r\n"
    );
    store.write_body(&key, &[forged.as_bytes(), &raw].concat()).unwrap();
    let jobs = s.take_jobs();
    told(&mut s, &jobs, Whose::Own, None);
    inbox_open(&mut s, &key);
    assert_eq!(received(&s), Received::Own);
    let e = s.run("invite.respondFor", &json!({"for": CLAIRE, "answer": "accepted"})).unwrap_err().to_string();
    assert!(e.contains("your own"), "{e}");
    assert!(answers(&s.take_jobs()).is_empty());
    done(s);
}

/// With no word of the server's (no network), only a meeting the server put in the user's own
/// calendar is answered, as theirs; it's asked again when the message is opened again.
#[test]
fn a_server_that_cant_be_asked_leaves_the_users_own_meetings() {
    let mut s = on_exchange("for-someone-offline", false);
    s.take_jobs();
    let key = arrives_unasked(&mut s, 1, &grade_review());
    let list = asked(&s.take_jobs());
    s.apply(Event::ReceivedFor { account: "sample".into(), ask: list[0].0, told: vec![(key.clone(), Err("the account is offline".into()))] });
    inbox_open(&mut s, &key);
    let list = asked(&s.take_jobs());
    assert_eq!(list.len(), 1, "asked again");
    s.apply(Event::ReceivedFor { account: "sample".into(), ask: list[0].0, told: vec![(key.clone(), Err("the account is offline".into()))] });
    assert_eq!(received(&s), Received::Unknown { why: "the account is offline".into(), own: false });
    own_ways_closed(&mut s, "the account is offline");
    s.pim_mut("sample").events.push(servers_copy(&grade_review(), false));
    assert_eq!(received(&s), Received::Unknown { why: "the account is offline".into(), own: true });
    s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    assert_eq!(copies(&s, &grade_review().uid).first().and_then(|e| e.respond.as_deref()), Some("ACCEPTED"));
    done(s);
}

/// A server busy for a minute isn't waited for: the user's own meetings are theirs to answer, and
/// it's asked again as the message is opened again. A late answer to the first question still counts
/// for nothing.
#[test]
fn a_server_that_takes_too_long_is_asked_again() {
    let mut s = on_exchange("for-someone-slow", false);
    s.take_jobs();
    let key = arrives_unasked(&mut s, 1, &grade_review());
    let first = asked(&s.take_jobs());
    s.pim_mut("sample").events.push(servers_copy(&grade_review(), false));
    inbox_open(&mut s, &key);
    assert_eq!(received(&s), Received::Asking);
    s.clock.now += 61;
    assert!(matches!(received(&s), Received::Unknown { own: true, .. }), "{:?}", received(&s));
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    let second = asked(&s.take_jobs());
    assert_eq!(second.len(), 1);
    let own = ReceivedFor { whose: Whose::For(claire()), meeting: None };
    s.apply(Event::ReceivedFor { account: "sample".into(), ask: first[0].0, told: vec![(key.clone(), Ok(own.clone()))] });
    assert_eq!(received(&s), Received::Asking, "the second question's answer is waited for");
    s.apply(Event::ReceivedFor { account: "sample".into(), ask: second[0].0, told: vec![(key.clone(), Ok(own))] });
    assert!(matches!(received(&s), Received::For(_)));
    done(s);
}

/// A folder of Claire's mailbox, opened beside the user's own.
fn shared_folder(s: &mut Session, path: &str, role: FolderRole) {
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == "sample") {
        let inbox = a.folders.iter().find(|f| f.role == FolderRole::Inbox).cloned().unwrap();
        a.folders.push(Folder { path: path.into(), role: FolderRole::Other, mailbox: Some(CLAIRE.into()), mailbox_role: role, ..inbox });
    }
}

/// A shared mailbox opened beside: a request there is its owner's, before anything is asked, and
/// stays in their mailbox once answered.
#[test]
fn a_request_in_a_shared_mailbox_is_its_owners() {
    let mut s = on_exchange("for-someone-shared", false);
    let path = "claire@studio.example/Inbox";
    shared_folder(&mut s, path, FolderRole::Inbox);
    let key = put_unasked(&mut s, path, 3, ANA, "Grade review", "REQUEST", &[grade_review()], NOW);
    s.take_jobs();
    s.run("folder.open", &json!({"account": "sample", "folder": path})).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    let jobs = s.take_jobs();
    assert_eq!(asked(&jobs).iter().map(|(_, m, look)| (m.clone(), *look)).collect::<Vec<_>>(), [(vec![(key.clone(), Some(CLAIRE.into()))], true)]);
    assert!(matches!(received(&s), Received::For(f) if f.who.address == CLAIRE && f.meeting.is_none()), "hers already");
    own_ways_closed(&mut s, CLAIRE);
    told(&mut s, &jobs, Whose::For(claire()), Some(there("NEEDS-ACTION")));
    s.run("invite.respondFor", &json!({"for": CLAIRE, "answer": "accepted"})).unwrap();
    let list = answers(&s.take_jobs());
    let [(ask, _, mailbox, _)] = list.as_slice() else { panic!("{list:?}") };
    assert_eq!(mailbox.as_deref(), Some(CLAIRE));
    s.apply(Event::AnsweredFor { account: "sample".into(), ask: *ask, key: key.clone(), outcome: AnsweredFor::Given { kept: true }, now: None });
    let kept = s.store.clone().unwrap().load_folder("sample", path).unwrap();
    assert!(kept.messages.iter().any(|m| m.key == key), "hers to put away");
    done(s);
}

/// What the user sent themself is theirs, without asking the server: in Sent Items, whatever it is.
/// Filed elsewhere, their own meeting is shown as theirs while the server is asked, or can't be; and
/// their own meeting's request handed to them for someone else is still hers to answer.
#[test]
fn an_invitation_the_user_sent_is_theirs_without_asking() {
    const RILEY: (&str, &str) = ("Riley", "riley@studio.example");
    let mut s = on_exchange("for-someone-sent", false);
    let mine = CalEvent {
        organizer: Some(Attendee { email: RILEY.1.into(), ..Default::default() }),
        attendees: vec![Attendee { email: CLAIRE.into(), ..Default::default() }],
        ..grade_review()
    };
    s.take_jobs();
    // (An invitation passed on, and an answer, are the user's writing too.)
    for (n, method, event) in [(1, "REQUEST", mine.clone()), (2, "REQUEST", grade_review()), (3, "REPLY", grade_review())] {
        let key = put_unasked(&mut s, "Sent", n, RILEY, "Grade review", method, &[event], NOW);
        s.run("folder.open", &json!({"account": "sample", "folder": "Sent"})).unwrap();
        s.run("list.open", &json!({"key": key.to_id()})).unwrap();
        assert!(asked(&s.take_jobs()).is_empty(), "{n}: nothing to ask");
        let card = s.invite().unwrap();
        assert_eq!((card.received, card.organized), (Received::Own, n == 1), "{n}");
    }
    // Filed in another folder.
    let key = put_unasked(&mut s, "INBOX", 4, RILEY, "Grade review", "REQUEST", std::slice::from_ref(&mine), NOW);
    inbox_open(&mut s, &key);
    let jobs = s.take_jobs();
    let card = s.invite().unwrap();
    assert_eq!((card.received, card.organized), (Received::Own, true), "while it's asked");
    let (ask, messages, _) = asked(&jobs).pop().unwrap();
    s.apply(Event::ReceivedFor { account: "sample".into(), ask, told: vec![(messages[0].0.clone(), Err("the account is offline".into()))] });
    let card = s.invite().unwrap();
    assert_eq!((card.received, card.organized), (Received::Own, true), "and when it can't be");
    // Handed to the user as Claire's delegate: hers.
    s.run("invite.lookAgain", &json!({})).unwrap();
    let jobs = s.take_jobs();
    told(&mut s, &jobs, Whose::For(claire()), Some(there("NEEDS-ACTION")));
    let card = s.invite().unwrap();
    assert!(matches!(&card.received, Received::For(f) if f.who == claire()) && !card.organized, "{card:?}");
    done(s);
}

/// What the owner of a shared mailbox sent from it isn't "received for" them: their own meeting,
/// which nobody answers.
#[test]
fn what_a_shared_mailboxs_owner_sent_is_their_own_meeting() {
    let mut s = on_exchange("for-someone-shared-sent", false);
    let hers = CalEvent { organizer: Some(Attendee { email: CLAIRE.into(), ..Default::default() }), ..grade_review() };
    for (path, role, n) in [("claire@studio.example/Sent", FolderRole::Sent, 1), ("claire@studio.example/Film", FolderRole::Other, 2)] {
        shared_folder(&mut s, path, role);
        let key = put_unasked(&mut s, path, n, ("Claire Roy", CLAIRE), "Grade review", "REQUEST", std::slice::from_ref(&hers), NOW);
        s.take_jobs();
        s.run("folder.open", &json!({"account": "sample", "folder": path})).unwrap();
        s.run("list.open", &json!({"key": key.to_id()})).unwrap();
        assert_eq!(asked(&s.take_jobs()).is_empty(), role == FolderRole::Sent, "{path}");
        let card = s.invite().unwrap();
        assert_eq!((card.received, card.organized, card.problem, card.in_calendar), (Received::Own, true, None, false), "{path}");
    }
    done(s);
}

/// A guest's answer handed to the user as the organizer's delegate is still said to be hers: only
/// a request of her own has nothing to say. One to the user's own meeting waits for the server's
/// word before it's recorded.
#[test]
fn a_guests_answer_received_for_its_organizer_says_so() {
    let mut s = on_exchange("for-someone-reply", false);
    let guest = Attendee { email: ANA.1.into(), partstat: "ACCEPTED".into(), ..Default::default() };
    let organized = |by: &str| CalEvent {
        organizer: Some(Attendee { email: by.into(), ..Default::default() }),
        attendees: vec![guest.clone()],
        ..grade_review()
    };
    for (n, method) in [(1, "REPLY"), (2, "CANCEL"), (3, "COUNTER")] {
        let key = put_unasked(&mut s, "INBOX", n, ANA, "Grade review", method, &[organized(CLAIRE)], NOW);
        s.take_jobs();
        inbox_open(&mut s, &key);
        let jobs = s.take_jobs();
        told(&mut s, &jobs, Whose::For(claire()), None);
        let card = s.invite().unwrap();
        assert!(matches!(&card.received, Received::For(f) if f.who == claire()) && card.proposal.is_none(), "{method}: {card:?}");
    }
    let key = put_unasked(&mut s, "INBOX", 4, ANA, "Grade review", "REPLY", &[organized("riley@studio.example")], NOW);
    inbox_open(&mut s, &key);
    assert_eq!(received(&s), Received::Asking);
    done(s);
}

/// One sent by someone who isn't its organizer says so, as the user's own does: whoever knows the
/// meeting can send its request with other words around it.
#[test]
fn a_request_for_someone_else_says_who_sent_it_when_it_isnt_the_organizer() {
    let mut s = on_exchange("for-someone-passed-on", false);
    let event = grade_review();
    s.take_jobs();
    let key = put_unasked(&mut s, "INBOX", 1, ("Eve", "eve@elsewhere.example"), "Board, cancelled", "REQUEST", std::slice::from_ref(&event), NOW);
    inbox_open(&mut s, &key);
    let jobs = s.take_jobs();
    told(&mut s, &jobs, Whose::For(claire()), Some(there("NEEDS-ACTION")));
    let sent_by = |s: &Session| s.invite().unwrap().sent_by;
    assert_eq!(sent_by(&s).as_deref(), Some("eve@elsewhere.example"));
    // Whatever the user's own calendar has of it.
    s.pim_mut("sample").events.push(servers_copy(&CalEvent { sequence: 3, dtstamp: NOW, ..event.clone() }, false));
    assert_eq!(sent_by(&s).as_deref(), Some("eve@elsewhere.example"));
    // From the organizer: nothing to say.
    let (s2, ..) = hers("for-someone-from-ana", 2);
    assert_eq!(sent_by(&s2), None);
    done(s2);
    done(s);
}

/// A card never says that the server is being asked when nobody asked it: it offers to look, and
/// looking asks, wherever the message has its calendar.
#[test]
fn a_question_nobody_asked_isnt_said_to_be_on_its_way() {
    let mut s = sample_session("for-someone-unasked");
    let key = put_unasked(&mut s, "INBOX", 1, ANA, "Grade review", "REQUEST", &[grade_review()], NOW);
    inbox_open(&mut s, &key);
    // The account turns out to be on Exchange with the message open.
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == "sample") {
        a.config.ews = Some("https://mail.studio.example/EWS/Exchange.asmx".into());
    }
    s.take_jobs();
    assert_eq!(received(&s), Received::Unknown { why: String::new(), own: false }, "nothing asked");
    own_ways_closed(&mut s, "isn't known yet");
    // Its parts numbered otherwise as they're shown than in what's read (protected header fields).
    let mut p = s.reading.as_ref().and_then(|r| r.parsed.as_deref()).cloned().unwrap();
    p.attachments.iter_mut().for_each(|a| a.index += 40);
    s.reading.as_mut().unwrap().parsed = Some(std::sync::Arc::new(p));
    assert!(s.invite().is_some(), "the card finds it all the same");
    s.run("invite.lookAgain", &json!({})).unwrap();
    let jobs = s.take_jobs();
    assert_eq!(asked(&jobs).len(), 1, "asked");
    assert_eq!(received(&s), Received::Asking);
    told(&mut s, &jobs, Whose::Own, None);
    assert_eq!(received(&s), Received::Own);
    done(s);
}

/// Opened before the server has said whom it came for, a request turns out to be someone else's:
/// their calendar is looked at then, rather than said to be while nobody does.
#[test]
fn a_request_open_as_its_said_to_be_hers_is_looked_for_in_her_calendar() {
    let mut s = on_exchange("for-someone-open-first", false);
    s.take_jobs();
    let key = arrives_unasked(&mut s, 1, &grade_review());
    let jobs = s.take_jobs();
    inbox_open(&mut s, &key);
    assert!(asked(&s.take_jobs()).is_empty());
    told(&mut s, &jobs, Whose::For(claire()), None);
    let jobs = s.take_jobs();
    assert_eq!(asked(&jobs).iter().map(|a| a.2).collect::<Vec<_>>(), [true], "looked for");
    assert!(matches!(received(&s), Received::For(f) if f.meeting.is_none()));
    told(&mut s, &jobs, Whose::For(claire()), Some(there("NEEDS-ACTION")));
    assert!(asked(&s.take_jobs()).is_empty(), "once");
    assert!(matches!(received(&s), Received::For(f) if f.meeting == Some(there("NEEDS-ACTION"))));
    done(s);
}

/// A result that comes long after is said all the same, another answer given meanwhile or not.
#[test]
fn a_late_result_is_said() {
    let (mut s, key, _) = hers("for-someone-late", 1);
    s.run("invite.respondFor", &json!({"for": CLAIRE, "answer": "accepted"})).unwrap();
    let first = answers(&s.take_jobs());
    s.clock.now += 301;
    s.run("invite.lookAgain", &json!({})).unwrap();
    let jobs = s.take_jobs();
    told(&mut s, &jobs, Whose::For(claire()), Some(there("NEEDS-ACTION")));
    s.run("invite.respondFor", &json!({"for": CLAIRE, "answer": "tentative"})).unwrap();
    s.take_jobs();
    let n = s.notices.len();
    s.apply(Event::AnsweredFor {
        account: "sample".into(),
        ask: first[0].0,
        key: key.clone(),
        outcome: AnsweredFor::Unsure("connection lost".into()),
        now: None,
    });
    let said = s.notices.last().filter(|_| s.notices.len() > n).expect("said");
    assert!(said.error && said.text.contains(CLAIRE) && said.text.contains("connection lost"), "{said:?}");
    assert!(matches!(received(&s), Received::For(f) if f.answering), "the second is still on its way");
    done(s);
}

/// Microsoft 365: a request in a shared mailbox is answered as it was before delegates were known
/// of: Graph says nothing of whose it is.
#[test]
fn a_request_in_a_shared_mailbox_on_microsoft_365_is_answered_as_before() {
    let mut s = on_exchange("for-someone-graph-shared", true);
    let path = "claire@studio.example/Inbox";
    shared_folder(&mut s, path, FolderRole::Inbox);
    let key = put_unasked(&mut s, path, 3, ANA, "Grade review", "REQUEST", &[grade_review()], NOW);
    s.take_jobs();
    s.run("folder.open", &json!({"account": "sample", "folder": path})).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    assert!(asked(&s.take_jobs()).is_empty());
    assert_eq!(received(&s), Received::Own);
    s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    assert_eq!(copies(&s, &grade_review().uid).first().and_then(|e| e.respond.as_deref()), Some("ACCEPTED"));
    done(s);
}

/// Microsoft 365: Graph says a request came to a delegate, not whose. Said, and left to Outlook;
/// while it hasn't said so, the user's own are answered as before.
#[test]
fn microsoft_365_says_no_more_than_that_its_someone_elses() {
    let mut s = on_exchange("for-someone-graph", true);
    s.take_jobs();
    let key = arrives_unasked(&mut s, 1, &grade_review());
    let jobs = s.take_jobs();
    inbox_open(&mut s, &key);
    assert_eq!(received(&s), Received::Own);
    told(&mut s, &jobs, Whose::Unnamed, None);
    assert_eq!(received(&s), Received::NotHere { graph: true });
    own_ways_closed(&mut s, "Outlook");
    s.run("invite.respondFor", &json!({"for": CLAIRE, "answer": "accepted"})).unwrap_err();
    assert!(answers(&s.take_jobs()).is_empty());
    done(s);
}

/// No AI agent answers in someone else's name, not even by asking.
#[test]
fn no_agent_answers_in_someones_name() {
    let (s, ..) = hers("for-someone-agents", 1);
    assert!(s.agent_command("invite.respondFor").is_err());
    done(s);
}
