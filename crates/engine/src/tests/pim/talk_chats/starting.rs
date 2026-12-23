// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a conversation begun with people the directory gave (`talk.people`,
//! `talk.startWith`): what is asked of the worker, and what is refused before anything is.

use quatrelle_model::pim::talk::{FOUND_MAX, Left, NewRoom, NotStarted, StartedRoom, TalkPick, TalkSource};

use super::actions::checked;
use super::*;
use crate::{CmdError, TALK_KNOWN_MAX, TALK_NEEDS_NETWORK, TALK_ONLY_ONE, TalkStarted, TalkStarting};

const ACCOUNT: &str = "sample";

pub(super) fn pick(source: TalkSource, id: &str, name: &str) -> TalkPick {
    TalkPick { source, id: id.into(), name: name.into(), detail: String::new() }
}

/// The search asked last answered with `people`.
pub(super) fn found(s: &mut Session, query: &str, people: Vec<TalkPick>) {
    s.run("talk.people", &json!({"account": ACCOUNT, "query": query})).unwrap();
    let ask = s.talk_chats.groups.found.as_ref().unwrap().ask;
    answer(s, ACCOUNT, ask, people);
}

fn answer(s: &mut Session, account: &str, ask: u64, people: Vec<TalkPick>) {
    s.apply(event(talk::Event::FoundPeople { account: account.into(), ask, people, failed: false }));
}

/// `started`, and a directory that gave Bruno, Carl, a group and an address.
fn searched(name: &str) -> Session {
    let mut s = started(name);
    let people = vec![
        pick(TalkSource::User, "bruno", "Bruno Modèle"),
        pick(TalkSource::User, "carl", "Carl Exemple"),
        pick(TalkSource::Group, "studio", "Studio"),
        pick(TalkSource::Email, "guest@example.org", "guest@example.org"),
    ];
    found(&mut s, "o", people);
    s.take_jobs();
    s
}

fn shown(s: &Session) -> Vec<TalkPick> {
    s.talk_chats.groups.found.as_ref().map(|f| f.people.clone()).unwrap_or_default()
}

fn with(people: &[(&str, &str)], text: &str) -> serde_json::Value {
    let people: Vec<_> = people.iter().map(|(source, id)| json!({"source": source, "id": id})).collect();
    json!({"account": ACCOUNT, "people": people, "text": text})
}

/// A conversation asked for with `people`: its job, and its number.
fn asked(s: &mut Session, people: &[(&str, &str)], text: &str) -> (u64, NewRoom, String) {
    let given = s.run("talk.startWith", &with(people, text)).unwrap();
    let jobs = talk_jobs(s);
    let [talk::Job::StartRoom { account, ask, room, local, text: sent }] = &jobs[..] else { panic!("{jobs:?}") };
    assert_eq!((account.as_str(), sent.as_str(), given), (ACCOUNT, text, json!({"ask": ask})));
    (*ask, room.clone(), local.clone())
}

fn ended(s: &mut Session, account: &str, ask: u64, result: Result<StartedRoom, NotStarted>) {
    s.apply(event(talk::Event::RoomStarted { account: account.into(), ask, result: result.map(Box::new) }));
}

fn made(room: TalkRoom) -> StartedRoom {
    StartedRoom { room, left: vec![], sent: true }
}

fn two(token: &str, person: &str) -> TalkRoom {
    TalkRoom { kind: ChatKind::OneOnOne, peer: Some(person.into()), ..room(token, "Someone", 300) }
}

fn why(s: &mut Session, params: &serde_json::Value) -> String {
    match s.run("talk.startWith", params) {
        Err(CmdError::Params(m) | CmdError::Disabled(m)) => m,
        other => panic!("{params}: {other:?}"),
    }
}

/// Junk is refused by the command itself, before anything is asked of anyone.
#[test]
fn nobody_is_looked_for_nor_written_to_for_junk() {
    let mut s = started("talk-start-junk");
    s.take_jobs();
    let ana = json!({"source": "user", "id": "ana"});
    let many: Vec<_> = (0..21).map(|i| json!({"source": "user", "id": i.to_string()})).collect();
    for (id, params) in [
        ("talk.people", json!({"account": "sample", "query": "x".repeat(65)})),
        ("talk.people", json!({"account": "sample", "query": "a\nb"})),
        ("talk.people", json!({"account": "nobody", "query": "ana"})),
        ("talk.startWith", json!({"account": "sample", "people": [], "text": "Hello"})),
        ("talk.startWith", json!({"account": "sample", "people": many, "text": "Hello"})),
        ("talk.startWith", json!({"account": "sample", "people": [{"source": "phones", "id": "1"}], "text": "Hello"})),
        ("talk.startWith", json!({"account": "sample", "people": [ana], "text": "Hello", "name": 7})),
        // Someone the directory never gave.
        ("talk.startWith", json!({"account": "sample", "people": [ana], "text": "Hello"})),
    ] {
        assert!(s.run(id, &params).is_err(), "{id} {params}");
    }
    assert_eq!(talk_jobs(&mut s), []);
    done(s);
}

#[test]
fn a_conversation_can_be_begun_with_the_accounts_that_chat() {
    let mut s = sample_session("talk-writers");
    assert!(s.talk_writers().is_empty());
    nextcloud(&mut s, "sample", true);
    assert_eq!(s.talk_writers(), ["sample"]);
    assert!(s.talk_makes_groups("sample"), "until its server says not");
    let caps = NextcloudCaps { create_groups: false, ..caps(true) };
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    assert!(!s.talk_makes_groups("sample"));
    done(s);
}

/// One search at a time: the same isn't asked twice, an answer to an earlier one or of another
/// account is dropped, an empty one forgets.
#[test]
fn only_the_last_search_is_answered() {
    let mut s = started("talk-people-last");
    s.take_jobs();
    let chat = row_id(ACCOUNT, "r1");
    assert_eq!(s.run("talk.people", &json!({"account": ACCOUNT, "query": " bru "})).unwrap(), json!({"asked": true}));
    assert_eq!(s.run("talk.people", &json!({"account": ACCOUNT, "query": "bru"})).unwrap(), json!({"asked": false}));
    let first = s.talk_chats.groups.found.as_ref().unwrap().ask;
    s.run("talk.people", &json!({"account": ACCOUNT, "query": "bru", "chat": chat})).unwrap();
    let second = s.talk_chats.groups.found.as_ref().unwrap().ask;
    let find = |ask, room: Option<&str>| talk::Job::Find { account: ACCOUNT.into(), ask, query: "bru".into(), room: room.map(str::to_string) };
    assert_eq!(talk_jobs(&mut s), [find(first, None), find(second, Some("r1"))], "those in the conversation are left out by its server");
    let bruno = || vec![pick(TalkSource::User, "bruno", "Bruno")];
    answer(&mut s, ACCOUNT, first, bruno());
    answer(&mut s, "nobody", second, bruno());
    assert!(s.talk_chats.groups.found.as_ref().unwrap().waiting, "still waited for");
    answer(&mut s, ACCOUNT, second, bruno());
    assert_eq!(shown(&s), bruno());
    answer(&mut s, ACCOUNT, second, vec![]);
    assert_eq!(shown(&s), bruno(), "answered once");
    assert_eq!(s.run("talk.people", &json!({"account": ACCOUNT, "query": ""})).unwrap(), json!({"asked": false}));
    assert!(s.talk_chats.groups.found.is_none() && talk_jobs(&mut s).is_empty());
    assert!(s.run("talk.people", &json!({"account": ACCOUNT, "query": "b", "chat": "nope@sample"})).is_err());
    done(s);
}

/// The directory is a stranger's: an entry without an id, of a kind that can't be added, twice,
/// or the user isn't shown nor can be written to; a name is on one line without direction
/// characters; the answer and what is remembered are bounded.
#[test]
fn the_directory_is_checked_again() {
    let mut s = started("talk-people-hostile");
    let mut people = vec![
        pick(TalkSource::User, "", "Empty"),
        pick(TalkSource::Other, "x", "Other"),
        pick(TalkSource::Guest, "g", "Guest"),
        pick(TalkSource::User, "Ana", "Ana, the user"),
        pick(TalkSource::User, "bruno", "Bruno\n\u{202E}Modèle"),
        pick(TalkSource::User, "bruno", "Bruno again"),
    ];
    found(&mut s, "a", people.clone());
    assert_eq!(shown(&s), [pick(TalkSource::User, "bruno", "Bruno Modèle")]);
    for (source, id) in [("user", "Ana"), ("user", "ana"), ("user", "x"), ("group", "bruno")] {
        assert!(s.run("talk.startWith", &with(&[(source, id)], "Hello")).is_err(), "{source} {id}");
    }
    people.extend((0..5_000).map(|i| pick(TalkSource::User, &format!("u{i}"), &format!("Someone {i}"))));
    found(&mut s, "b", people);
    assert_eq!(shown(&s).len(), FOUND_MAX);
    for n in 0..30 {
        found(&mut s, &format!("q{n}"), (0..25).map(|i| pick(TalkSource::User, &format!("v{n}-{i}"), &format!("V {n} {i}"))).collect());
    }
    assert_eq!(s.talk_chats.groups.known.get(ACCOUNT).map(|k| k.len()), Some(TALK_KNOWN_MAX));
    assert!(s.run("talk.startWith", &with(&[("user", "bruno")], "Hello")).is_err(), "the oldest are forgotten");
    done(s);
}

/// A group is never someone of its id or of its name: what is of one kind isn't of the other.
#[test]
fn a_group_is_never_the_colleague_it_is_named_as() {
    let mut s = started("talk-people-same");
    found(&mut s, "c", vec![pick(TalkSource::User, "carl", "Carl"), pick(TalkSource::Group, "gr-7", "Carl")]);
    assert_eq!(shown(&s).iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["carl", "gr-7"]);
    assert!(s.run("talk.startWith", &with(&[("user", "gr-7")], "Hello")).is_err());
    done(s);
}

/// An agent's search never takes the place of the user's: theirs is still waited for, answered and
/// shown. What the agent's finds is remembered, for it to name; one at a time.
#[test]
fn an_agents_search_leaves_the_users_as_it_is() {
    let mut s = started("talk-people-agent");
    s.take_jobs();
    s.run("talk.people", &json!({"account": ACCOUNT, "query": "bru"})).unwrap();
    let users = s.talk_chats.groups.found.clone().unwrap();
    assert_eq!(s.run_for_agent("talk.people", &json!({"account": ACCOUNT, "query": "ca"})).unwrap(), json!({"asked": true}));
    assert_eq!(s.run_for_agent("talk.people", &json!({"account": ACCOUNT, "query": ""})).unwrap(), json!({"asked": false}));
    assert!(s.run_for_agent("talk.people", &json!({"account": ACCOUNT, "query": "da"})).is_err(), "one at a time");
    assert_eq!(s.talk_chats.groups.found.as_ref(), Some(&users));
    let asked: Vec<u64> = talk_jobs(&mut s).iter().filter_map(|j| if let talk::Job::Find { ask, .. } = j { Some(*ask) } else { None }).collect();
    let [_, agents] = asked[..] else { panic!("{asked:?}") };
    answer(&mut s, ACCOUNT, agents, vec![pick(TalkSource::User, "carl", "Carl")]);
    assert_eq!(s.talk_chats.groups.found.as_ref(), Some(&users), "the window still waits for its own");
    answer(&mut s, ACCOUNT, users.ask, vec![pick(TalkSource::User, "bruno", "Bruno")]);
    assert_eq!(shown(&s), [pick(TalkSource::User, "bruno", "Bruno")]);
    let (_, room, _) = asked_with(&mut s, &[("user", "carl"), ("user", "bruno")]);
    assert_eq!(room.people.len(), 2, "whom each found can be named");
    done(s);
}

fn asked_with(s: &mut Session, people: &[(&str, &str)]) -> (u64, NewRoom, String) {
    asked(s, people, "Hello")
}

/// The connection of an account lost and found again, on the same server as the same user: those
/// picked before are still known, and the conversation can be begun.
#[test]
fn those_picked_stay_known_when_the_account_comes_back() {
    let mut s = searched("talk-start-back");
    s.apply(Event::NextcloudChecked { account: ACCOUNT.into(), caps: Some(caps(false)), error: None, token_user: None });
    assert!(!s.talk_chats.runs_for(ACCOUNT), "stopped");
    s.apply(Event::NextcloudChecked { account: ACCOUNT.into(), caps: Some(caps(true)), error: None, token_user: None });
    s.take_jobs();
    let (_, room, _) = asked(&mut s, &[("user", "carl")], "Hello again");
    assert_eq!(room.people, [pick(TalkSource::User, "carl", "Carl Exemple")]);
    done(s);
}

#[test]
fn a_conversation_is_checked_before_it_is_begun() {
    let mut s = searched("talk-start-checks");
    let all = [
        (with(&[("user", "dora")], "Hello"), "a person the directory didn't give"),
        (with(&[("user", "ana")], "Hello"), "each person once, and not yourself"),
        (with(&[("user", "carl"), ("user", "carl")], "Hello"), "each person once, and not yourself"),
        (with(&[("user", "carl")], " \n "), "`text` is empty"),
        (
            json!({"account": ACCOUNT, "people": [{"source": "group", "id": "studio"}], "text": "Hello", "name": "a\nb"}),
            "the name is at most 255 characters on one line",
        ),
    ];
    for (params, said) in all {
        assert_eq!(why(&mut s, &params), said);
    }
    let long = usize::try_from(TALK_MAX_LENGTH).unwrap() + 1;
    assert!(why(&mut s, &with(&[("user", "carl")], &"x".repeat(long))).starts_with("a message is at most"));
    // One person at a time where the server makes no group: a group alone is one too.
    checked(&mut s, NextcloudCaps { create_groups: false, ..caps(true) });
    s.take_jobs();
    assert_eq!(why(&mut s, &with(&[("user", "carl"), ("user", "bruno")], "Hello")), TALK_ONLY_ONE);
    assert_eq!(why(&mut s, &with(&[("group", "studio")], "Hello")), TALK_ONLY_ONE);
    // Online only.
    s.apply(event(talk::Event::Status { account: ACCOUNT.into(), status: Status::Offline }));
    assert_eq!(why(&mut s, &with(&[("user", "carl")], "Hello")), TALK_NEEDS_NETWORK);
    assert_eq!((talk_jobs(&mut s), s.talk_chats.groups.starting.clone()), (vec![], None));
    done(s);
}

/// A conversation of two in the list is opened and written to, even offline (the message waits in
/// its outbox): nothing is made.
#[test]
fn a_conversation_of_two_listed_is_opened_without_a_call() {
    let mut s = searched("talk-start-listed");
    rooms(&mut s, ACCOUNT, vec![two("p1", "carl"), TalkRoom { read_only: true, ..two("p2", "bruno") }]);
    s.apply(event(talk::Event::Status { account: ACCOUNT.into(), status: Status::Offline }));
    s.take_jobs();
    let row = row_id(ACCOUNT, "p1");
    let given = s.run("talk.startWith", &with(&[("user", "carl")], "Hello Carl")).unwrap();
    let local = given["local"].as_str().unwrap().to_string();
    assert_eq!(given["chat"], json!(row));
    let send = talk::Job::Send { account: ACCOUNT.into(), room: "p1".into(), local, text: "Hello Carl".into(), place: talk::Place::default() };
    assert_eq!(talk_jobs(&mut s), [talk::Job::Open { account: ACCOUNT.into(), room: Some("p1".into()), focused: true }, send]);
    assert_eq!(s.talk_chats.open.as_deref(), Some(row.as_str()));
    assert_eq!(s.take_talk_started(), Some(TalkStarted { chat: row.clone(), left: vec![], sent: true }));
    assert_eq!(s.take_talk_started(), None, "once");
    // One that can't be written in changes nothing.
    assert_eq!(why(&mut s, &with(&[("user", "bruno")], "Hello")), "this conversation is read-only");
    assert!(s.talk_chats.open.as_deref() == Some(row.as_str()) && talk_jobs(&mut s).is_empty());
    done(s);
}

/// A conversation of two of another server that bears a colleague's id isn't theirs: the first
/// message for the colleague is never written there, their conversation is asked for.
#[test]
fn a_conversation_of_two_of_another_server_isnt_a_colleagues() {
    let mut s = searched("talk-start-elsewhere");
    rooms(&mut s, ACCOUNT, vec![TalkRoom { federated: true, ..two("far", "carl") }]);
    s.take_jobs();
    let (_, room, _) = asked(&mut s, &[("user", "carl")], "Between us");
    assert_eq!(room.people, [pick(TalkSource::User, "carl", "Carl Exemple")]);
    assert_eq!(s.talk_chats.open, None, "the other server's isn't opened");
    done(s);
}

/// "Add people…" in a conversation of two: the other person is known by it, though the directory
/// never gave them; of another server, or as a group of the same id, they aren't.
#[test]
fn a_group_is_begun_from_a_conversation_of_two() {
    let mut s = searched("talk-start-from-two");
    rooms(&mut s, ACCOUNT, vec![two("p1", "dora"), TalkRoom { federated: true, ..two("p2", "farid") }]);
    s.take_jobs();
    let (_, room, _) = asked(&mut s, &[("user", "dora"), ("user", "carl")], "Hello both");
    let ids: Vec<_> = room.people.iter().map(|p| (p.source, p.id.as_str())).collect();
    assert_eq!(ids, [(TalkSource::User, "dora"), (TalkSource::User, "carl")]);
    s.talk_chats.groups.starting = None;
    for stranger in [("user", "farid"), ("group", "dora"), ("user", "nobody")] {
        let said = why(&mut s, &with(&[stranger, ("user", "carl")], "Hello"));
        assert_eq!(said, "a person the directory didn't give", "{stranger:?}");
    }
    assert!(talk_jobs(&mut s).is_empty());
    done(s);
}

#[test]
fn a_conversation_of_two_is_made_then_opens() {
    let mut s = searched("talk-start-two");
    let (ask, room, _) = asked(&mut s, &[("user", "carl")], "Hello");
    assert_eq!(room, NewRoom { people: vec![pick(TalkSource::User, "carl", "Carl Exemple")], name: String::new() });
    assert_eq!(s.talk_chats.groups.starting, Some(TalkStarting::Waiting { ask, account: ACCOUNT.into() }));
    assert_eq!(why(&mut s, &with(&[("user", "bruno")], "Hello")), "a conversation is already being created");
    // Not another's answer.
    ended(&mut s, ACCOUNT, ask + 1, Ok(made(two("p9", "carl"))));
    ended(&mut s, "nobody", ask, Ok(made(two("p9", "carl"))));
    assert_eq!(s.take_talk_started(), None);
    ended(&mut s, ACCOUNT, ask, Ok(made(TalkRoom { name: String::new(), peer: None, ..two("p1", "carl") })));
    let row = row_id(ACCOUNT, "p1");
    assert_eq!((s.talk_chats.open.as_deref(), s.talk_chats.groups.starting.clone()), (Some(row.as_str()), None));
    assert_eq!(s.take_talk_started(), Some(TalkStarted { chat: row.clone(), left: vec![], sent: true }));
    let shown = s.talk_chats.row(&row).unwrap();
    assert_eq!((shown.name.as_str(), shown.person.as_deref()), ("Carl Exemple", Some("carl")));
    assert_eq!(talk_jobs(&mut s), [talk::Job::Open { account: ACCOUNT.into(), room: Some("p1".into()), focused: true }]);
    assert_eq!(s.take_talk_prepared(), None);
    done(s);
}

/// Those left out are said, as the directory gave them, and no one who wasn't asked for.
#[test]
fn a_group_says_who_was_left_out() {
    let mut s = searched("talk-start-group");
    let mut params = with(&[("user", "carl"), ("group", "studio"), ("email", "guest@example.org")], "Hello");
    params["name"] = json!("  Roof quote ");
    s.run("talk.startWith", &params).unwrap();
    let jobs = talk_jobs(&mut s);
    let [talk::Job::StartRoom { ask, room: asked, .. }] = &jobs[..] else { panic!("{jobs:?}") };
    assert_eq!((asked.name.as_str(), asked.people.len()), ("Roof quote", 3));
    let left = vec![
        (pick(TalkSource::User, "dora", "Dora"), Left::Banned),
        (pick(TalkSource::Group, "studio", "\u{202E}oidutS"), Left::NotFound),
        (pick(TalkSource::Group, "studio", "Studio"), Left::Banned),
    ];
    // An address added made it public.
    let public = TalkRoom { kind: ChatKind::Public, ..room("g1", "Roof quote", 300) };
    ended(&mut s, ACCOUNT, *ask, Ok(StartedRoom { left, ..made(public) }));
    let started = s.take_talk_started().unwrap();
    assert_eq!(started.left, [(pick(TalkSource::Group, "studio", "Studio"), Left::NotFound)]);
    assert!(started.sent);
    done(s);
}

/// No one could be added: the message isn't sent, and waits in the conversation's box.
#[test]
fn a_message_no_one_would_read_waits_in_the_box() {
    let mut s = searched("talk-start-alone");
    let (ask, ..) = asked(&mut s, &[("group", "studio")], "Hello");
    let left = vec![(pick(TalkSource::Group, "studio", "Studio"), Left::NoAnswer)];
    ended(&mut s, ACCOUNT, ask, Ok(StartedRoom { room: room("g1", "Studio", 300), left: left.clone(), sent: false }));
    let row = row_id(ACCOUNT, "g1");
    assert_eq!(s.take_talk_started(), Some(TalkStarted { chat: row.clone(), left, sent: false }));
    assert_eq!(s.take_talk_prepared(), Some((row, "Hello".into())));
    assert!(!talk_jobs(&mut s).iter().any(|j| matches!(j, talk::Job::Send { .. })));
    done(s);
}

/// An answer with another conversation than the one asked for opens nothing; as something may have
/// been made, the user is sent to the list, and nothing is asked again.
#[test]
fn an_answer_that_isnt_the_conversation_asked_for_opens_nothing() {
    let mut s = searched("talk-start-other");
    let group = || room("g1", "Studio", 300);
    let bad = [
        ("user", "carl", two("p1", "bruno")),
        ("user", "carl", TalkRoom { peer: Some("carl".into()), ..group() }),
        ("user", "carl", two("../p1", "carl")),
        ("user", "carl", TalkRoom { federated: true, ..two("p1", "carl") }),
        ("group", "studio", two("p1", "studio")),
        ("group", "studio", TalkRoom { token: String::new(), ..group() }),
    ];
    for (source, id, answer) in bad {
        let (ask, ..) = asked(&mut s, &[(source, id)], "Hello");
        ended(&mut s, ACCOUNT, ask, Ok(made(answer.clone())));
        assert_eq!(s.talk_chats.groups.starting, Some(TalkStarting::Failed { why: NotStarted::MayExist }), "{answer:?}");
        assert_eq!((s.take_talk_started(), s.talk_chats.open.clone(), talk_jobs(&mut s)), (None, None, vec![]), "{answer:?}");
        assert_eq!(s.talk_chats.rows.len(), 2, "{answer:?}");
    }
    // A failure is said as it is, and another can be asked for.
    for why in [NotStarted::MayExist, NotStarted::Offline, NotStarted::Refused { status: 403 }] {
        let (ask, ..) = asked(&mut s, &[("group", "studio")], "Hello");
        ended(&mut s, ACCOUNT, ask, Err(why));
        assert_eq!(s.talk_chats.groups.starting, Some(TalkStarting::Failed { why }));
        assert!(talk_jobs(&mut s).is_empty(), "never asked again on its own");
    }
    done(s);
}

/// Signed out while a conversation is being made: it is no longer waited for, and whom that server
/// gave is forgotten. So it is when the account has another server.
#[test]
fn another_server_forgets_whom_the_first_gave() {
    let mut s = searched("talk-start-out");
    let (ask, ..) = asked(&mut s, &[("group", "studio")], "Hello");
    s.apply(Event::NextcloudSignedOut { account: ACCOUNT.into(), error: None });
    assert_eq!(s.talk_chats.groups.starting, Some(TalkStarting::Failed { why: NotStarted::MayExist }));
    assert!(s.talk_chats.groups.found.is_none() && s.talk_chats.groups.known.is_empty());
    ended(&mut s, ACCOUNT, ask, Ok(made(room("g1", "Studio", 300))));
    assert_eq!(s.take_talk_started(), None);
    done(s);

    let mut s = searched("talk-start-moved");
    let other = "https://other.example.org";
    s.run("nextcloud.settings", &json!({"account": ACCOUNT, "server": other})).unwrap();
    s.apply(Event::NextcloudSignedIn { account: ACCOUNT.into(), server: other.into(), user: Some("ana".into()), error: None });
    checked(&mut s, caps(true));
    s.take_jobs();
    assert_eq!(why(&mut s, &with(&[("user", "carl")], "Hello")), "a person the directory didn't give");
    done(s);
}
