// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A conversation made with people, on the fake server: the directory searched, the conversation of
//! two found or made, a group's made at once or person by person, and what a hostile or a lost
//! answer never does (a second group, a message to people it wasn't for).

use quatrelle_model::NextcloudCaps;
use quatrelle_model::pim::talk::{Event, FOUND_MAX, Job, Left, MAX_TEXT, NewRoom, NotStarted, StartedRoom, TalkPick, TalkSource};
use quatrelle_model::pim::teams::ChatKind;
use serde_json::{Value, json};

use super::super::worker_tests::{ACCOUNT, Harness, connecting, harness, room, serving};
use super::found_of;
use crate::fake_nextcloud::{ChatRoom, FakeEntry, Membership};

pub(super) fn pick(source: TalkSource, id: &str) -> TalkPick {
    TalkPick { source, id: id.into(), name: id.into(), detail: String::new() }
}

/// The people the fake's directory has: three accounts, a group, a team, an address, an account of
/// another server.
pub(super) fn entries() -> Vec<FakeEntry> {
    vec![
        FakeEntry::new("users", "bruno", "Bruno Modèle"),
        FakeEntry::new("users", "carl", "Carl Exemple"),
        FakeEntry::new("users", "dora", "Dora Exemple"),
        FakeEntry::new("groups", "studio", "Studio"),
        FakeEntry::new("circles", "crew", "Site office"),
        FakeEntry::new("emails", "guest@example.org", "guest@example.org"),
        FakeEntry::new("remotes", "eve@cloud.example.org", "Eve Exemple"),
    ]
}

/// A worker that has listed `rooms`, over a server with a directory.
pub(super) fn ready(rooms: Vec<ChatRoom>) -> Harness {
    let mut h = harness(rooms);
    h.server().data.lock().unwrap().directory.entries = entries();
    h.settle();
    h.take();
    h
}

/// Turn after turn of the worker, until it told what `wanted` picks: all that was told.
pub(super) fn turns_until(h: &mut Harness, wanted: impl Fn(&Event) -> bool) -> Vec<Event> {
    let mut told = h.take();
    for _ in 0..100 {
        if told.iter().any(&wanted) {
            return told;
        }
        h.w.work();
        told.extend(h.take());
    }
    panic!("never told in a hundred turns: {told:?}");
}

pub(super) fn posts(h: &Harness, path: &str) -> usize {
    h.server().data.lock().unwrap().chat.writes().iter().filter(|(m, p)| m == "POST" && p == path).count()
}

fn start(h: &mut Harness, ask: u64, people: Vec<TalkPick>, name: &str) -> Result<StartedRoom, NotStarted> {
    let room = NewRoom { people, name: name.into() };
    h.job(Job::StartRoom { account: ACCOUNT.into(), ask, room, local: format!("l{ask}"), text: "Good morning".into() });
    let told = turns_until(h, |e| matches!(e, Event::RoomStarted { .. }));
    let mut answers = told.into_iter().filter_map(|e| match e {
        Event::RoomStarted { ask: of, result, .. } if of == ask => Some(result.map(|started| *started)),
        _ => None,
    });
    let first = answers.next().expect("its own answer");
    assert!(answers.next().is_none(), "answered once");
    first
}

fn find(h: &mut Harness, query: &str, room: Option<&str>) -> (Vec<TalkPick>, bool) {
    h.job(Job::Find { account: ACCOUNT.into(), ask: 7, query: query.into(), room: room.map(Into::into) });
    let found = h.take().into_iter().find_map(|e| match e {
        Event::FoundPeople { ask: 7, people, failed, .. } => Some((people, failed)),
        _ => None,
    });
    found.expect("an answer")
}

fn ids(people: &[TalkPick]) -> Vec<&str> {
    people.iter().map(|p| p.id.as_str()).collect()
}

/// The rooms the server has, but those that were there: (kind, who is in it, what was said).
fn made(h: &Harness) -> Vec<(i64, Vec<String>, Vec<String>)> {
    let data = h.server().data.lock().unwrap();
    let made = data.chat.rooms.iter().filter(|r| r.token.starts_with("gr") || r.token.starts_with("dm"));
    made.map(|r| {
        let said = r.messages.iter().filter(|m| m.system.is_empty()).map(|m| m.text.clone()).collect();
        (r.kind, r.members.iter().map(|m| m.1.clone()).collect(), said)
    })
    .collect()
}

/// Every message said on the server, whatever the room.
fn said_anywhere(h: &Harness, text: &str) -> usize {
    h.server().data.lock().unwrap().chat.rooms.iter().flat_map(|r| &r.messages).filter(|m| m.text == text).count()
}

fn lacking(h: &Harness, features: &[&'static str]) {
    h.server().data.lock().unwrap().chat.features_off = features.to_vec();
}

fn caps_of(h: &Harness) -> String {
    let server = h.server.clone().unwrap();
    let a = connecting(&server)().unwrap().ocs("GET", "cloud/capabilities", &[], std::time::Duration::from_secs(60)).unwrap();
    String::from_utf8(a.body).unwrap()
}

/// The next conversation asked for is answered `body` (its capabilities are the server's).
fn answer_the_making(h: &Harness, status: u16, body: Value) {
    let caps = caps_of(h);
    let mut data = h.server().data.lock().unwrap();
    data.next.extend([(200, caps), (status, json!({"ocs": {"meta": {}, "data": body}}).to_string())]);
}

/// Whatever is asked gets its answer: the window never waits for nothing.
#[test]
fn what_is_asked_of_the_directory_and_of_a_new_room_is_always_answered() {
    let mut h = ready(vec![room("abc123", 1..=3)]);
    let before = h.calls();
    assert_eq!(find(&mut h, "br", Some("../x")), (Vec::new(), true));
    assert_eq!(find(&mut h, " \u{0}", None), (Vec::new(), false), "nothing to look for");
    assert_eq!(h.calls(), before, "nothing asked");
    h.job(Job::StartRoom { account: ACCOUNT.into(), ask: 2, room: NewRoom::default(), local: String::new(), text: String::new() });
    let events = h.take();
    assert!(events.iter().any(|e| matches!(e, Event::RoomStarted { ask: 2, result: Err(NotStarted::Refused { status: 0 }), .. })), "{events:?}");
    h.w.set_offline(true);
    assert_eq!(find(&mut h, "br", None), (Vec::new(), true));
    assert_eq!(start(&mut h, 3, vec![pick(TalkSource::User, "bruno")], ""), Err(NotStarted::Offline));
}

/// What a server says of making groups and of whom it takes in is read where it says it: among
/// Talk's features, and in its settings.
#[test]
fn a_server_says_whom_a_conversation_can_be_made_with() {
    let server = serving(vec![]);
    let caps = || connecting(&server)().unwrap().capabilities().unwrap();
    let all = caps();
    assert!(all.create_all && all.create_groups && all.invite_groups && all.teams && all.invite_servers);
    assert_eq!(super::making::kinds_of(&all), TalkSource::PICKED);
    {
        let mut data = server.data.lock().unwrap();
        data.chat.features_off = vec!["conversation-creation-all", "invite-groups-and-mails", "circles-support"];
        data.chat.membership = Membership { no_groups: true, no_federation: true, ..Membership::default() };
    }
    let none = caps();
    assert!(!none.create_all && !none.create_groups && !none.invite_groups && !none.teams && !none.invite_servers);
    assert_eq!(super::making::kinds_of(&none), [TalkSource::User]);
    assert_eq!(super::making::kinds_of(&NextcloudCaps::default()), [TalkSource::User]);
}

/// The fake's directory is asked as Talk's own window asks it: naming the conversation, or `new`.
#[test]
fn the_fake_directory_wants_the_conversation_named() {
    let server = serving(vec![]);
    server.data.lock().unwrap().directory.entries = entries();
    let asked = |fields: &[(&str, &str)]| {
        connecting(&server)().unwrap().ocs("GET", "core/autocomplete/get", fields, std::time::Duration::from_secs(60)).map(|a| a.body)
    };
    assert!(asked(&[("search", "br"), ("itemType", "call")]).is_err());
    let found = asked(&[("search", "br"), ("itemType", "call"), ("itemId", "new")]).unwrap();
    assert!(String::from_utf8_lossy(&found).contains("bruno"));
}

/// The directory is a stranger's: an entry without an id, of a kind not known or said twice is left
/// out, a name can't turn what is beside it over, and no more than a list's worth is kept.
#[test]
fn what_the_directory_finds_is_kept_within_its_bounds() {
    let of = |data: Value| found_of(json!({"ocs": {"data": data}}).to_string().as_bytes()).unwrap();
    let one = |source: &str, id: &str, label: &str| json!({"id": id, "label": label, "source": source, "subline": "", "status": ""});
    let found = of(json!([
        one("users", "", "Nobody"),
        one("users", "studio", "Studio"),
        one("groups", "studio", "Studio"),
        one("users", "studio", "Studio again"),
        one("rooms", "x", "A room"),
        one("users", &"x".repeat(256), "Long"),
        {"id": "eve", "label": "\u{202E}evE\nExemple", "source": "remotes", "subline": "a\u{202E}b", "status": {"status": "away"}},
        {"id": 12, "label": "A number", "source": "users"},
        "text",
        null,
    ]));
    // A group with a person's name and id is another entry, its kind said.
    let kinds: Vec<_> = found.iter().map(|p| (p.source, p.id.as_str(), p.name.as_str(), p.detail.as_str())).collect();
    assert_eq!(
        kinds,
        [
            (TalkSource::User, "studio", "Studio", ""),
            (TalkSource::Group, "studio", "Studio", ""),
            (TalkSource::Federated, "eve", "evE Exemple", "ab")
        ]
    );
    let many: Vec<Value> = (0..400).map(|i| one("users", &format!("u{i}"), "Someone")).collect();
    assert_eq!(of(json!(many)).len(), FOUND_MAX);
    assert!(of(json!({"0": one("users", "bruno", "Bruno")})).is_empty());
    assert!(found_of(b"<html>").is_err());
}

#[test]
fn the_directory_is_asked_for_whom_the_server_can_add() {
    let member = |id: &str| ("users".to_string(), id.to_string(), id.to_string());
    let mut h = ready(vec![ChatRoom { members: vec![member("ana"), member("carl")], ..room("abc123", 1..=1) }]);
    h.server().data.lock().unwrap().directory.entries.push(FakeEntry::new("users", "ana", "Ana Exemple"));
    let (people, failed) = find(&mut h, " exemple ", None);
    let caps_read = h.routes_matching("cloud/capabilities").len();
    // The user isn't someone to write to.
    assert_eq!((ids(&people), failed), (vec!["carl", "dora", "eve@cloud.example.org"], false));
    let (people, _) = find(&mut h, "exemple", Some(&format!("abc123@{ACCOUNT}")));
    assert_eq!(ids(&people), ["dora", "eve@cloud.example.org"], "those in the conversation are left out");
    let asks: Vec<Vec<(String, String)>> = {
        let calls = h.server().calls();
        calls.into_iter().filter(|c| c.target.contains("core/autocomplete/get")).map(|c| c.form).collect()
    };
    let sent = |i: usize, name: &str| asks[i].iter().filter(|(k, _)| k == name).map(|(_, v)| v.clone()).collect::<Vec<_>>();
    assert_eq!((sent(0, "search"), sent(0, "itemType"), sent(0, "itemId")), (vec!["exemple".into()], vec!["call".into()], vec!["new".into()]));
    assert_eq!((sent(0, "shareTypes[]").join(" "), sent(0, "limit")), ("0 1 7 4 6".to_string(), vec!["25".to_string()]));
    assert_eq!(sent(1, "itemId"), ["abc123"]);
    // What the server offers is read once for both.
    assert_eq!(h.routes_matching("cloud/capabilities").len(), caps_read);
    // Read again in time: a server without groups, teams nor other servers is asked for accounts
    // alone, and what it gives beside them isn't offered.
    lacking(&h, &["invite-groups-and-mails", "circles-support"]);
    h.server().data.lock().unwrap().chat.membership.no_federation = true;
    h.pass_time(301);
    h.take();
    assert_eq!(ids(&find(&mut h, "st", None).0), Vec::<&str>::new());
    let last = h.server().calls().into_iter().rfind(|c| c.target.contains("core/autocomplete/get")).unwrap();
    assert_eq!(last.form.iter().filter(|(k, _)| k == "shareTypes[]").count(), 1);
    let group = json!({"ocs": {"data": [{"id": "studio", "label": "Studio", "source": "groups"}, {"id": "bruno", "label": "B", "source": "users"}]}});
    h.server().data.lock().unwrap().next.push_back((200, group.to_string()));
    assert_eq!(ids(&find(&mut h, "st", None).0), ["bruno"]);
}

/// An answer past its bound is refused before it is read, and stops nothing else.
#[test]
fn a_directory_too_large_is_not_read() {
    let mut h = ready(vec![room("abc123", 1..=1)]);
    assert!(!find(&mut h, "br", None).1);
    let one = json!({"id": "bruno", "label": "Bruno", "source": "users", "subline": "x".repeat(300 << 10)});
    h.server().data.lock().unwrap().next.push_back((200, json!({"ocs": {"data": [one]}}).to_string()));
    assert_eq!(find(&mut h, "br", None), (Vec::new(), true));
    assert_eq!(ids(&find(&mut h, "br", None).0), ["bruno"]);
}

#[test]
fn with_one_person_the_conversation_of_two_is_made_then_found() {
    let mut h = ready(vec![room("abc123", 1..=1)]);
    let first = start(&mut h, 1, vec![TalkPick { name: "Bruno Modèle".into(), ..pick(TalkSource::User, "bruno") }], "").unwrap();
    assert_eq!((first.room.kind.clone(), first.room.peer.as_deref()), (ChatKind::OneOnOne, Some("bruno")));
    assert_eq!((first.room.name.as_str(), first.sent, first.left.len()), ("Bruno Modèle", true, 0));
    h.settle();
    assert_eq!(made(&h), [(1, vec![], vec!["Good morning".to_string()])]);
    // It is listed at once.
    assert!(h.take().iter().any(|e| matches!(e, Event::Rooms { rooms, .. } if rooms.iter().any(|r| r.token == first.room.token))));
    let again = start(&mut h, 2, vec![pick(TalkSource::User, "bruno")], "").unwrap();
    assert_eq!((again.room.token, again.sent), (first.room.token, true));
    h.settle();
    assert_eq!(made(&h), [(1, vec![], vec!["Good morning".to_string(); 2])]);
}

/// The answer that says the conversation of two was made is lost: asking again finds it.
#[test]
fn a_conversation_of_two_whose_answer_was_lost_is_found_again() {
    let mut h = ready(vec![room("abc123", 1..=1)]);
    {
        let mut data = h.server().data.lock().unwrap();
        data.chat.rooms.push(ChatRoom { peer: "bruno".into(), ..ChatRoom::new("dm000009", "bruno", 1) });
        data.next.push_back((0, String::new()));
    }
    assert_eq!(start(&mut h, 1, vec![pick(TalkSource::User, "bruno")], ""), Err(NotStarted::Offline));
    h.pass_time(61);
    let found = start(&mut h, 2, vec![pick(TalkSource::User, "bruno")], "").unwrap();
    assert_eq!(found.room.token, "dm000009");
    h.settle();
    assert_eq!(made(&h).len(), 1);
    assert_eq!(said_anywhere(&h, "Good morning"), 1);
}

#[test]
fn a_group_is_made_with_everyone_in_one_call() {
    let mut h = ready(vec![room("abc123", 1..=1)]);
    let people = vec![
        pick(TalkSource::User, "bruno"),
        pick(TalkSource::Group, "studio"),
        pick(TalkSource::Team, "crew"),
        pick(TalkSource::Federated, "eve@cloud.example.org"),
    ];
    h.server().data.lock().unwrap().chat.membership.groups = vec![("studio".into(), vec![("dora".into(), "Dora".into())])];
    let started = start(&mut h, 1, people, "Roof quote").unwrap();
    assert_eq!((started.room.kind.clone(), started.room.name.as_str()), (ChatKind::Group, "Roof quote"));
    assert_eq!((started.left.len(), started.sent), (0, true));
    let sent = h.server().data.lock().unwrap().bodies.last().cloned().unwrap();
    let people = json!({"users": ["bruno"], "groups": ["studio"], "teams": ["crew"], "federated_users": ["eve@cloud.example.org"]});
    assert_eq!(sent, json!({"roomType": 2, "roomName": "Roof quote", "participants": people}));
    h.settle();
    let who = ["ana", "bruno", "crew", "dora", "eve@cloud.example.org", "studio"];
    let mut got = made(&h);
    got[0].1.sort();
    assert_eq!(got, [(2, who.map(String::from).to_vec(), vec!["Good morning".to_string()])]);
    assert_eq!((posts(&h, "v4/room"), posts(&h, "v4/room/gr000001/participants")), (1, 0));
    // An address makes it one that guests can join: still the one asked for. No name: its people's.
    let mail = start(&mut h, 2, vec![pick(TalkSource::User, "bruno"), pick(TalkSource::Email, "guest@example.org")], "").unwrap();
    assert_eq!((mail.room.kind, mail.room.name.as_str(), mail.sent), (ChatKind::Public, "bruno, guest@example.org", true));
}

/// A conversation is made with `teams`, someone is added with `circles`: the fake takes neither for
/// the other, and makes nothing.
#[test]
fn the_fake_makes_no_group_with_a_kind_the_making_doesnt_know() {
    let h = ready(vec![room("abc123", 1..=1)]);
    let n = connecting(h.server.as_ref().unwrap())().unwrap();
    for (key, status) in [("circles", 400), ("remotes", 400), ("teams", 201)] {
        let body = json!({"roomType": 2, "roomName": "Roof", "participants": {key: ["crew"]}});
        assert_eq!(n.talk_people_write("POST", "apps/spreed/api/v4/room", None, Some(body)).unwrap().status, status, "{key}");
    }
    assert_eq!(made(&h).len(), 1);
}

/// Someone couldn't be added: the message goes to the others, and who is missing is said.
#[test]
fn those_the_server_leaves_out_are_told() {
    let mut h = ready(vec![room("abc123", 1..=1)]);
    let gone = pick(TalkSource::User, "gone");
    let started = start(&mut h, 1, vec![pick(TalkSource::User, "bruno"), gone.clone(), pick(TalkSource::Group, "studio")], "").unwrap();
    assert_eq!((started.left, started.sent), (vec![(gone, Left::NotFound)], true));
    h.settle();
    assert_eq!(made(&h)[0].2, ["Good morning"]);
}

/// Nobody could be added: nothing is sent, the text stays with the user, and nothing goes later.
#[test]
fn nothing_is_sent_to_a_group_with_nobody_in_it() {
    for features in [&[][..], &["conversation-creation-all"][..]] {
        let mut h = ready(vec![room("abc123", 1..=1)]);
        lacking(&h, features);
        let (x, y) = (pick(TalkSource::User, "x"), pick(TalkSource::Group, "y"));
        let started = start(&mut h, 1, vec![x.clone(), y.clone()], "Two").unwrap();
        assert_eq!((started.left, started.sent), (vec![(x, Left::NotFound), (y, Left::NotFound)], false));
        h.settle();
        h.pass_time(301);
        assert_eq!(said_anywhere(&h, "Good morning"), 0);
        assert!(!h.take().iter().any(|e| matches!(e, Event::Outbox { outgoing, .. } if !outgoing.is_empty())));
    }
}

/// A 202 says that someone is missing. When it doesn't say plainly who, nobody it may be is taken
/// for present: a message isn't sent to a group that isn't the one the user thinks.
#[test]
fn someone_missing_that_is_not_named_is_told_as_not_known_to_be_there() {
    let two = || vec![pick(TalkSource::User, "bruno"), pick(TalkSource::User, "carl")];
    let answered = |invalid: Value, people: Vec<TalkPick>| {
        let mut h = ready(vec![room("abc123", 1..=1)]);
        let mut body = json!({"token": "new12345", "type": 2, "name": "Two", "displayName": "Two"});
        if !invalid.is_null() {
            body["invalidParticipants"] = invalid;
        }
        answer_the_making(&h, 202, body);
        let started = start(&mut h, 1, people, "Two").unwrap();
        (started.left.into_iter().map(|(p, why)| (p.id, why)).collect::<Vec<_>>(), started.sent)
    };
    let nobody = (vec![("bruno".to_string(), Left::NoAnswer), ("carl".to_string(), Left::NoAnswer)], false);
    for said in
        [Value::Null, json!({}), json!([]), json!({"users": []}), json!({"users": "bruno"}), json!({"phones": ["1"]}), json!({"users": ["other"]})]
    {
        assert_eq!(answered(said.clone(), two()), nobody, "{said}");
    }
    // A stranger's id beside a known one, and a list PHP wrote as an object, in other capitals.
    assert_eq!(
        answered(json!({"users": ["bruno", "other"]}), two()).0,
        [("bruno".to_string(), Left::NotFound), ("carl".to_string(), Left::NoAnswer)]
    );
    assert_eq!(answered(json!({"users": {"1": "Carl"}}), two()), (vec![("carl".to_string(), Left::NotFound)], true));
    // Of one kind only: the others are there.
    let mixed = vec![pick(TalkSource::User, "bruno"), pick(TalkSource::Team, "crew")];
    assert_eq!(answered(json!({"teams": ["?"]}), mixed), (vec![("crew".to_string(), Left::NoAnswer)], true));
}

/// An older Talk makes the group empty, then takes one person at a time: the answer comes after the
/// last, with the message.
#[test]
fn an_older_server_gets_the_people_one_by_one() {
    let mut h = ready(vec![room("abc123", 1..=1)]);
    lacking(&h, &["conversation-creation-all"]);
    h.server().data.lock().unwrap().chat.membership.refused = vec![("dora".into(), 400, "ban")];
    let dora = pick(TalkSource::User, "dora");
    let people = vec![pick(TalkSource::User, "bruno"), dora.clone(), pick(TalkSource::Team, "crew"), pick(TalkSource::Email, "guest@example.org")];
    let room = NewRoom { people, name: "Roof quote".into() };
    h.job(Job::StartRoom { account: ACCOUNT.into(), ask: 1, room, local: "l1".into(), text: "Good morning".into() });
    for added in 1..=3 {
        h.w.work();
        assert_eq!(posts(&h, "v4/room/gr000001/participants"), added, "one at each turn");
        assert!(!h.take().iter().any(|e| matches!(e, Event::RoomStarted { .. } | Event::Outbox { .. })), "after {added}");
    }
    // Another one isn't made meanwhile.
    h.job(Job::StartRoom {
        account: ACCOUNT.into(),
        ask: 2,
        room: NewRoom { people: vec![dora.clone(), pick(TalkSource::Group, "studio")], name: String::new() },
        local: "l2".into(),
        text: "No".into(),
    });
    assert!(h.take().iter().any(|e| matches!(e, Event::RoomStarted { ask: 2, result: Err(NotStarted::Refused { status: 0 }), .. })));
    let told = turns_until(&mut h, |e| matches!(e, Event::RoomStarted { ask: 1, .. }));
    let started = told.into_iter().find_map(|e| match e {
        Event::RoomStarted { ask: 1, result, .. } => result.ok().map(|started| *started),
        _ => None,
    });
    let started = started.unwrap();
    assert_eq!((started.left, started.sent, started.room.kind), (vec![(dora, Left::Banned)], true, ChatKind::Public));
    h.settle();
    assert_eq!(made(&h), [(3, ["ana", "bruno", "crew", "guest@example.org"].map(String::from).to_vec(), vec!["Good morning".to_string()])]);
    let sent = h.server().data.lock().unwrap().bodies.clone();
    assert!(sent.contains(&json!({"newParticipant": "crew", "source": "circles"})), "{sent:?}");
}

/// A group whose answer was lost is never asked for again, whatever time goes by: it may exist, so
/// the whole list is read, and it shows.
#[test]
fn a_group_whose_answer_was_lost_is_never_made_twice() {
    let two = || vec![pick(TalkSource::User, "bruno"), pick(TalkSource::User, "carl")];
    let mut h = ready(vec![room("abc123", 1..=1)]);
    h.server().data.lock().unwrap().chat.membership.lose_next_make = true;
    let answer = start(&mut h, 1, two(), "Roof quote");
    assert_eq!(answer, Err(NotStarted::MayExist));
    h.w.work();
    let listed = h.take().iter().any(|e| matches!(e, Event::Rooms { full: true, rooms, .. } if rooms.iter().any(|r| r.name == "Roof quote")));
    assert!(listed, "the list is read again at once");
    h.pass_time(900);
    h.settle();
    assert_eq!((posts(&h, "v4/room"), made(&h).len(), said_anywhere(&h, "Good morning")), (1, 1, 0));
    // A server that failed, or a gateway that gave up, may have made it too.
    for status in [500, 502, 504] {
        answer_the_making(&h, status, json!({}));
        assert_eq!(start(&mut h, u64::from(status), two(), ""), Err(NotStarted::MayExist), "{status}");
    }
    // One that asks to wait, or says no, made nothing.
    answer_the_making(&h, 503, json!({}));
    assert_eq!(start(&mut h, 2, two(), ""), Err(NotStarted::Offline));
    h.pass_time(61);
    answer_the_making(&h, 403, json!({"error": "permissions"}));
    assert_eq!(start(&mut h, 3, two(), ""), Err(NotStarted::Refused { status: 403 }));
}

/// The server answers with a conversation that isn't a new group: nothing goes to it.
#[test]
fn a_message_never_goes_to_another_conversation_than_the_one_asked_for() {
    let two = || vec![pick(TalkSource::User, "bruno"), pick(TalkSource::User, "carl")];
    let of = |token: &str, kind: i64| json!({"token": token, "type": kind, "name": "Two", "displayName": "Two"});
    let mut elsewhere = of("new12345", 2);
    elsewhere["remoteServer"] = json!("https://cloud.example.org");
    // One there already, others' (public, of two, one's notes), another server's, no token.
    for answer in [of("abc123", 2), of("new12345", 3), of("new12345", 1), of("new12345", 6), elsewhere, of("../abc123", 2), of("", 2), json!([])] {
        let mut h = ready(vec![room("abc123", 1..=1)]);
        answer_the_making(&h, 201, answer.clone());
        assert_eq!(start(&mut h, 1, two(), "Two"), Err(NotStarted::MayExist), "{answer}");
        h.settle();
        assert_eq!((said_anywhere(&h, "Good morning"), posts(&h, "v1/chat/abc123")), (0, 0), "{answer}");
    }
    // The same for a conversation of two that is with someone else.
    let mut h = ready(vec![room("abc123", 1..=1)]);
    let other = json!({"ocs": {"data": {"token": "new12345", "type": 1, "name": "carl"}}});
    h.server().data.lock().unwrap().next.push_back((200, other.to_string()));
    assert_eq!(start(&mut h, 1, vec![pick(TalkSource::User, "bruno")], ""), Err(NotStarted::Refused { status: 0 }));
    h.settle();
    assert_eq!(said_anywhere(&h, "Good morning"), 0);
}

#[test]
fn a_server_without_groups_is_not_asked_for_one() {
    let mut h = ready(vec![room("abc123", 1..=1)]);
    h.server().data.lock().unwrap().chat.membership.no_groups = true;
    assert_eq!(start(&mut h, 1, vec![pick(TalkSource::Group, "studio")], ""), Err(NotStarted::OnlyOne));
    assert_eq!(posts(&h, "v4/room"), 0);
    assert!(start(&mut h, 2, vec![pick(TalkSource::User, "bruno")], "").is_ok(), "one person still is");
}

/// What can't be asked is refused here, before anything is.
#[test]
fn a_conversation_that_cannot_be_is_not_asked_for() {
    let mut h = ready(vec![room("abc123", 1..=1)]);
    let bruno = || pick(TalkSource::User, "bruno");
    let before = h.calls();
    let many: Vec<TalkPick> = (0..21).map(|i| pick(TalkSource::User, &format!("u{i}"))).collect();
    let cases: Vec<(Vec<TalkPick>, String, &str)> = vec![
        (vec![], "Hi".into(), "l"),
        (vec![bruno(), bruno()], "Hi".into(), "l"),
        (many, "Hi".into(), "l"),
        (vec![pick(TalkSource::User, "Ana")], "Hi".into(), "l"),
        (vec![bruno(), pick(TalkSource::User, "ana")], "Hi".into(), "l"),
        (vec![pick(TalkSource::Guest, "g")], "Hi".into(), "l"),
        (vec![bruno()], "  \n".into(), "l"),
        (vec![bruno()], "x".repeat(MAX_TEXT + 1), "l"),
        (vec![bruno()], "Hi".into(), ""),
    ];
    for (people, text, local) in cases {
        let room = NewRoom { people, name: String::new() };
        h.job(Job::StartRoom { account: ACCOUNT.into(), ask: 1, room: room.clone(), local: local.into(), text });
        let told = h.take();
        assert!(matches!(told.as_slice(), [Event::RoomStarted { result: Err(NotStarted::Refused { status: 0 }), .. }]), "{room:?}: {told:?}");
    }
    assert_eq!(h.calls(), before);
}
