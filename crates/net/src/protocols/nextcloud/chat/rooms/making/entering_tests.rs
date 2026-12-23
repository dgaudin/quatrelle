// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Open conversations and the note to oneself, on the fake server: whatever joining came to, the
//! session it begins is ended, its cookie seen by that one call; who isn't in a conversation for
//! good is never told they joined it.

use quatrelle_model::pim::talk::{Event, Job, LISTED_MAX, ListedRoom, NotEntered, TALK_AWAY, TalkRoom};
use quatrelle_model::pim::teams::ChatKind;
use serde_json::{Value, json};

use super::super::super::store::account_name;
use super::super::super::worker_tests::{ACCOUNT, Harness, harness, news_in, room};
use super::entering::{cookies_of, listed_of};
use crate::fake_nextcloud::{Chat, ChatRoom};

const PASSWORD: &str = "s3same!";

/// An open conversation of the server that the user isn't in: anyone of the server finds it.
fn lunch() -> ChatRoom {
    ChatRoom { listable: 1, description: "Meals, outings".into(), ..room("lunch123", 1..=3) }
}

/// A worker that has listed its one conversation, over a server that opens `open`.
fn before(open: Vec<ChatRoom>) -> Harness {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    server(&h, |chat| chat.doors.open = open);
    h.settle();
    h.take();
    h
}

fn server<T>(h: &Harness, change: impl FnOnce(&mut Chat) -> T) -> T {
    change(&mut h.server().data.lock().unwrap().chat)
}

fn answer(h: &mut Harness, ask: u64) -> Result<TalkRoom, NotEntered> {
    let told = h.take();
    let mut answers = told.into_iter().filter_map(|e| match e {
        Event::Entered { ask: of, result, .. } if of == ask => Some(result.map(|r| *r)),
        _ => None,
    });
    let first = answers.next().expect("its own answer");
    assert!(answers.next().is_none(), "answered once");
    first
}

fn enter(h: &mut Harness, token: &str, password: Option<&str>) -> Result<TalkRoom, NotEntered> {
    h.job(Job::Enter { account: ACCOUNT.into(), ask: 2, token: token.into(), password: password.map(Into::into) });
    answer(h, 2)
}

fn note(h: &mut Harness) -> Result<TalkRoom, NotEntered> {
    h.job(Job::Note { account: ACCOUNT.into(), ask: 3 });
    answer(h, 3)
}

fn listed(h: &mut Harness, term: &str) -> Result<Vec<ListedRoom>, String> {
    h.job(Job::Listed { account: ACCOUNT.into(), ask: 1, term: term.into() });
    let found = h.take().into_iter().find_map(|e| match e {
        Event::ListedFound { ask: 1, result, .. } => Some(result),
        _ => None,
    });
    found.expect("an answer")
}

/// The calls that end a session.
fn left(h: &Harness) -> usize {
    server(h, |chat| chat.writes().iter().filter(|(m, p)| m == "DELETE" && p.ends_with("/participants/active")).count())
}

fn sessions(h: &Harness) -> usize {
    server(h, |chat| chat.doors.sessions.len())
}

/// Whatever is asked of open conversations gets its answer: the window never waits for nothing.
#[test]
fn what_is_asked_of_open_conversations_is_always_answered() {
    let mut h = before(Vec::new());
    let calls = h.calls();
    assert_eq!(enter(&mut h, "../x", Some(PASSWORD)), Err(NotEntered::Refused { status: 0 }));
    assert_eq!(h.calls(), calls, "nothing is asked of a token that isn't one");
    assert_eq!(listed(&mut h, ""), Ok(Vec::new()));
    assert_eq!(enter(&mut h, "lunch123", None), Err(NotEntered::Gone));
    h.w.set_offline(true);
    let calls = h.calls();
    assert_eq!(listed(&mut h, ""), Err(TALK_AWAY.to_string()));
    assert_eq!((enter(&mut h, "lunch123", None), note(&mut h)), (Err(NotEntered::Offline), Err(NotEntered::Offline)));
    assert_eq!(h.calls(), calls, "nothing is asked offline");
}

#[test]
fn open_conversations_are_found_and_none_is_joined_by_looking() {
    let site = ChatRoom { listable: 1, password: PASSWORD.into(), ..ChatRoom::new("site1234", "Site north", 3) };
    let hidden = ChatRoom::new("link1234", "By the link", 3);
    let mut h = before(vec![lunch(), site, hidden]);
    let all = listed(&mut h, "").unwrap();
    assert_eq!(
        all.iter().map(|l| (l.token.as_str(), l.public, l.password)).collect::<Vec<_>>(),
        [("lunch123", false, false), ("site1234", true, true)]
    );
    assert_eq!((all[0].name.as_str(), all[0].description.as_str()), ("Budget", "Meals, outings"));
    assert_eq!(listed(&mut h, "  NORTH\n").unwrap().len(), 1);
    let long = "é".repeat(500);
    listed(&mut h, &long).unwrap();
    let asked = h.server().calls().last().unwrap().target.clone();
    assert!(asked.contains(&format!("searchTerm={}", "%C3%A9".repeat(64))) && !asked.contains(&"%C3%A9".repeat(65)), "{asked}");
    h.settle();
    assert!(server(&h, |chat| chat.writes().is_empty() && chat.rooms.len() == 1), "looking joins nothing");
    // A refusal is said in words of ours.
    server(&h, |chat| chat.features_off = vec!["listable-rooms"]);
    assert!(listed(&mut h, "").unwrap_err().contains("404"));
}

/// The session begun to join is ended, with its own cookie and no other call seeing it.
#[test]
fn joining_ends_its_session_and_gives_its_cookie_to_no_other_call() {
    let mut h = before(vec![lunch()]);
    let joined = enter(&mut h, "lunch123", None).unwrap();
    assert_eq!((joined.token.as_str(), joined.kind, joined.participant_type), ("lunch123", ChatKind::Group, 3));
    assert_eq!((sessions(&h), left(&h), server(&h, |chat| chat.doors.begun)), (0, 1, 1), "the user is notified again");
    h.settle();
    let calls = h.server().calls();
    let with: Vec<_> = calls.iter().filter(|c| c.header("Cookie").is_some()).collect();
    assert_eq!(with.len(), 1, "one call alone carries it");
    assert_eq!((with[0].method.as_str(), with[0].header("Cookie")), ("DELETE", Some("sid=s1; kind=lax")));
    assert!(with[0].target.contains("/room/lunch123/participants/active"));
    // It is in the list at once; opened again, nothing more is asked.
    assert!(h.w.rooms.contains_key("lunch123"));
    let before = h.calls();
    assert_eq!(enter(&mut h, "lunch123", None).unwrap().token, "lunch123");
    assert_eq!((h.calls(), server(&h, |chat| chat.doors.begun)), (before, 1));
}

/// What was said in it before the user came isn't news, and what is said after is.
#[test]
fn what_was_said_before_joining_isnt_news() {
    let mut h = before(vec![lunch()]);
    h.job(Job::Enter { account: ACCOUNT.into(), ask: 2, token: "lunch123".into(), password: None });
    h.settle();
    let told = h.take();
    assert!(told.iter().any(|e| matches!(e, Event::Rooms { rooms, .. } if rooms.iter().any(|r| r.token == "lunch123"))), "{told:?}");
    assert_eq!(news_in(&told, "lunch123"), Vec::<String>::new());
    server(&h, |chat| {
        let room = chat.rooms.iter_mut().find(|r| r.token == "lunch123").unwrap();
        room.messages.push(crate::fake_nextcloud::Message::said(9, "bob", "At noon?"));
    });
    h.advance(60);
    h.settle();
    assert_eq!(news_in(&h.take(), "lunch123"), ["9"]);
}

/// The answer lost, cut, unreadable, a failure: the session is ended all the same when its cookie
/// came, and what is told is where the user is.
#[test]
fn the_session_is_ended_whatever_the_answer_was() {
    for (what, status, raw) in [
        ("not JSON", 200, "<html>"),
        ("no conversation", 200, r#"{"ocs": {"data": []}}"#),
        ("another's", 200, r#"{"ocs": {"data": {"token": "other123", "type": 2, "participantType": 3}}}"#),
        ("a failure", 500, "{}"),
        ("busy", 503, "{}"),
    ] {
        let mut h = before(vec![lunch()]);
        server(&h, |chat| chat.doors.answer_next_enter = Some((status, raw)));
        assert_eq!(enter(&mut h, "lunch123", None).map(|r| r.token), Ok("lunch123".into()), "{what}");
        assert_eq!((sessions(&h), left(&h)), (0, 1), "{what}");
    }
    // Longer than what is read of it.
    let mut h = before(vec![lunch()]);
    let long: &'static str = Box::leak(" ".repeat(300 << 10).into_boxed_str());
    server(&h, |chat| chat.doors.answer_next_enter = Some((200, long)));
    assert_eq!((enter(&mut h, "lunch123", None).map(|r| r.token), sessions(&h)), (Ok("lunch123".into()), 0));
    // The answer lost, its cookie with it: it is ended as far as it can be, and joined once.
    let mut h = before(vec![lunch()]);
    server(&h, |chat| chat.doors.lose_next_enter = true);
    assert_eq!(enter(&mut h, "lunch123", None).map(|r| r.token), Ok("lunch123".into()));
    assert_eq!((left(&h), server(&h, |chat| chat.doors.begun)), (1, 1));
}

/// When the conversation can't be read again, only an answer that was about it, and said the user is
/// in it for good, is believed.
#[test]
fn an_answer_is_believed_alone_only_about_that_conversation() {
    for (token, role, joined) in [("lunch123", 3, true), ("lunch123", 5, false), ("other123", 3, false)] {
        let mut h = before(vec![lunch()]);
        let body = json!({"ocs": {"data": {"token": token, "name": "Budget", "type": 2, "participantType": role}}}).to_string();
        h.server().data.lock().unwrap().next.extend([(200, body), (200, "{}".into()), (500, "{}".into())]);
        let told = enter(&mut h, "lunch123", None).map(|r| r.token);
        assert_eq!(told, if joined { Ok("lunch123".into()) } else { Err(NotEntered::Refused { status: 500 }) }, "{token} {role}");
        assert_eq!((left(&h), h.w.rooms.contains_key("other123")), (0, false));
    }
}

/// A server that fails to end it is asked again, a few times.
#[test]
fn a_session_that_isnt_ended_is_tried_again() {
    let mut h = before(vec![lunch()]);
    server(&h, |chat| chat.doors.keep_sessions = 2);
    enter(&mut h, "lunch123", None).unwrap();
    assert_eq!((sessions(&h), left(&h)), (0, 3));
    let mut h = before(vec![lunch()]);
    server(&h, |chat| chat.doors.keep_sessions = u32::MAX);
    assert_eq!(enter(&mut h, "lunch123", None).map(|r| r.token), Ok("lunch123".into()), "the user is in it");
    assert_eq!(left(&h), 3, "and it isn't asked for ever");
}

/// Who came by the link alone isn't in it once the session ended: that is said, and it isn't listed.
#[test]
fn who_isnt_kept_is_told_so() {
    let link = ChatRoom::new("link1234", "By the link", 3);
    let mut h = before(vec![link.clone()]);
    assert_eq!(enter(&mut h, "link1234", None), Err(NotEntered::NotKept));
    assert_eq!((sessions(&h), left(&h)), (0, 1));
    h.settle();
    assert!(!h.w.rooms.contains_key("link1234"));
    // A server that still shows it to who isn't in it says so by their role.
    for role in [0, 4, 5, 6] {
        let mut h = before(vec![ChatRoom { listable: 1, ..link.clone() }]);
        server(&h, |chat| {
            let mut open = chat.doors.open.remove(0);
            open.participant_type = role;
            chat.rooms.push(open);
        });
        assert_eq!(enter(&mut h, "link1234", None), Err(NotEntered::NotKept), "role {role}");
    }
}

#[test]
fn a_refusal_begins_no_session_and_says_why() {
    let mut h = before(vec![ChatRoom { password: PASSWORD.into(), ..lunch() }]);
    assert_eq!(enter(&mut h, "lunch123", None), Err(NotEntered::Password));
    assert_eq!(enter(&mut h, "lunch123", Some("")), Err(NotEntered::Password));
    assert_eq!(enter(&mut h, "lunch123", Some("another")), Err(NotEntered::Password));
    let calls = h.calls();
    assert_eq!(enter(&mut h, "lunch123", Some(&"x".repeat(256))), Err(NotEntered::Password));
    assert_eq!(h.calls(), calls, "longer than any: not sent");
    server(&h, |chat| chat.doors.banned = vec!["lunch123".into()]);
    assert_eq!(enter(&mut h, "lunch123", Some(PASSWORD)), Err(NotEntered::Banned));
    server(&h, |chat| (chat.doors.banned.clear(), chat.doors.refuse_next = Some(409)).0);
    assert_eq!(enter(&mut h, "lunch123", Some(PASSWORD)), Err(NotEntered::Refused { status: 409 }));
    assert_eq!((left(&h), server(&h, |chat| chat.doors.begun)), (0, 0));
    assert_eq!(enter(&mut h, "lunch123", Some(PASSWORD)).unwrap().token, "lunch123");
    assert!(!h.server().calls().iter().any(|c| c.target.contains("s3same") || c.target.contains("password")), "never in an address");
}

/// Neither the password nor the cookie is written to the copy, nor told.
#[test]
fn neither_the_password_nor_the_cookie_is_kept() {
    let mut h = before(vec![ChatRoom { password: PASSWORD.into(), ..lunch() }]);
    h.job(Job::Enter { account: ACCOUNT.into(), ask: 2, token: "lunch123".into(), password: Some(PASSWORD.into()) });
    h.settle();
    let told = format!("{:?}", h.take());
    assert!(told.contains("lunch123") && !told.contains(PASSWORD) && !told.contains("sid="), "{told}");
    let copy = account_name(&h.server().base, "ana");
    let (mut read, mut entered) = (0, false);
    for folder in ["", "rooms", "msgs", "msgs/lunch123"] {
        for name in h.store.account_files(&copy, folder).unwrap() {
            let at = if folder.is_empty() { name } else { format!("{folder}/{name}") };
            let text = String::from_utf8_lossy(&h.store.account_file(&copy, &at).unwrap().unwrap_or_default()).into_owned();
            assert!(!text.contains(PASSWORD) && !text.contains("sid="), "{at}: {text}");
            (read, entered) = (read + 1, entered || text.contains("lunch123"));
        }
    }
    assert!(read > 1 && entered, "the copy was looked into");
}

/// The note is made once, found after, and opened with no call once it is listed.
#[test]
fn the_note_to_oneself_is_made_once() {
    let mut h = before(Vec::new());
    let first = note(&mut h).unwrap();
    assert_eq!((first.token.as_str(), first.kind), ("note0001", ChatKind::NoteToSelf));
    assert_eq!((server(&h, |chat| chat.doors.notes_made), sessions(&h)), (1, 0));
    let calls = h.calls();
    assert_eq!(note(&mut h).unwrap().token, "note0001");
    assert_eq!(h.calls(), calls);
    h.settle();
    assert!(h.w.rooms.contains_key("note0001"));
    // One made elsewhere is that one.
    let mut h = before(Vec::new());
    server(&h, |chat| chat.rooms.push(ChatRoom::new("mine1234", "Note", 6)));
    assert_eq!((note(&mut h).unwrap().token.as_str(), server(&h, |chat| chat.doors.notes_made)), ("mine1234", 0));
    // Without the feature, and an answer that is something else.
    let mut h = before(Vec::new());
    server(&h, |chat| chat.features_off = vec!["note-to-self"]);
    assert_eq!(note(&mut h), Err(NotEntered::Gone));
    let body = json!({"ocs": {"data": {"token": "other123", "type": 2, "participantType": 3}}}).to_string();
    h.server().data.lock().unwrap().next.push_back((200, body));
    assert_eq!(note(&mut h), Err(NotEntered::Refused { status: 0 }));
    assert!(!h.w.rooms.contains_key("other123"));
}

#[test]
fn a_list_of_open_conversations_is_read_within_its_bounds() {
    let one = |i: usize| json!({"token": format!("open{i:04}"), "name": format!("Open {i}"), "type": 2});
    let list = |v: Vec<Value>| json!({"ocs": {"data": v}}).to_string().into_bytes();
    assert_eq!(listed_of(&list((0..LISTED_MAX + 50).map(one).collect())).unwrap().len(), LISTED_MAX);
    let odd = vec![
        one(1),
        one(1),
        json!({"token": "../x", "name": "x", "type": 2}),
        json!({"token": "duo12345", "name": "Bruno", "type": 1}),
        json!(7),
        one(2),
    ];
    assert_eq!(listed_of(&list(odd)).unwrap().iter().map(|l| l.token.as_str()).collect::<Vec<_>>(), ["open0001", "open0002"]);
    for bad in ["", "[]", r#"{"ocs": {"data": {}}}"#, r#"{"ocs": {"data": "x"}}"#] {
        assert!(listed_of(bad.as_bytes()).is_err(), "{bad}");
    }
}

/// Only what can be a cookie goes back, the last of each name.
#[test]
fn a_hostile_cookie_isnt_given_back() {
    let given = |all: &[&str]| {
        let headers = all.iter().map(|v| ("set-cookie".to_string(), (*v).to_string())).chain([("X-Other".into(), "a=b".into())]);
        cookies_of(headers.collect()).to_string()
    };
    assert_eq!(given(&["a=1; Path=/", "b=2", "a=3"]), "b=2; a=3");
    assert_eq!(given(&["a=1", "a=deleted; Max-Age=0", "b=x; max-age=-1", "c=; Path=/"]), "");
    assert_eq!(given(&["a=1\r\nX-Evil: 1", "b\tc=2", "=3", "nothing", "é=1", "d=é"]), "");
    assert_eq!(given(&[&format!("a={}", "x".repeat(5_000))]), "");
    let many: Vec<String> = (0..60).map(|i| format!("c{i}=1")).collect();
    assert_eq!(given(&many.iter().map(String::as_str).collect::<Vec<_>>()).split("; ").count(), 20);
}
