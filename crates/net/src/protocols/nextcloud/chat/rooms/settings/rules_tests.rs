// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The settings of a room, on the fake server: each reaches its route and comes back in the room
//! told, each refusal is said for what it is, a room is never left open without the password that
//! was wanted, and nothing waits, is asked twice or is written of them.

use quatrelle_model::pim::talk::{Event, Job, MentionAll, OpenTo, RoomRule, RuleError, TalkRoom};
use quatrelle_model::pim::teams::ChatKind;

use super::super::super::worker_tests::{ACCOUNT, Harness, harness, room};
use crate::fake_nextcloud::{ChatRoom, Mishap};

const PASSWORD: &str = "s3same-ouvre";
const WORDS: &str = "Ten characters at least";

fn moderated() -> ChatRoom {
    ChatRoom { participant_type: 1, ..room("abc123", 1..=3) }
}

fn listed(room: ChatRoom) -> Harness {
    let mut h = harness(vec![room]);
    h.settle();
    h.take();
    h
}

/// `rule` asked of the room: how it went, and the rooms told on the way.
fn ask(h: &mut Harness, rule: RoomRule) -> (Result<TalkRoom, RuleError>, Vec<TalkRoom>) {
    h.job(Job::Rule { account: ACCOUNT.into(), room: "abc123".into(), ask: 7, rule });
    let (mut done, mut told) = (Vec::new(), Vec::new());
    for e in h.take() {
        match e {
            Event::RuleDone { ask: 7, result, room, .. } if room == "abc123" => done.push(result.map(|r| *r)),
            Event::Rooms { rooms, full: false, .. } => {
                assert!(done.is_empty(), "the room is told before how it went");
                told.extend(rooms);
            }
            _ => {}
        }
    }
    assert_eq!(done.len(), 1, "one answer to one demand");
    (done.remove(0), told)
}

fn on_server<T>(h: &Harness, read: impl Fn(&mut ChatRoom) -> T) -> T {
    let mut data = h.server().data.lock().unwrap();
    read(data.chat.rooms.iter_mut().find(|r| r.token == "abc123").unwrap())
}

fn mishap(h: &Harness, method: &'static str, what: &'static str, how: Mishap) {
    h.server().data.lock().unwrap().chat.rules.mishaps.push((method, what, how));
}

fn older(h: &Harness, lacks: &'static str) {
    h.server().data.lock().unwrap().chat.features_off.push(lacks);
}

fn writes(h: &Harness) -> Vec<(String, String)> {
    h.server().data.lock().unwrap().chat.writes()
}

fn guests(password: Option<&str>) -> RoomRule {
    RoomRule::Guests { on: true, password: password.map(Into::into) }
}

/// A setting, and what a room says once it has it.
type Case = (RoomRule, fn(&TalkRoom) -> bool);

/// Each setting goes to its route, and what is told and kept is the room the server gave back.
#[test]
fn each_setting_is_made_and_the_room_given_back_told() {
    let until = 1_793_000_000 + 86_400;
    let cases: Vec<Case> = vec![
        (guests(None), |r| r.kind == ChatKind::Public && !r.has_password),
        (RoomRule::Password(Some(PASSWORD.into())), |r| r.has_password),
        (RoomRule::Password(None), |r| r.kind == ChatKind::Public && !r.has_password),
        (RoomRule::Guests { on: false, password: None }, |r| r.kind == ChatKind::Group),
        (guests(Some(PASSWORD)), |r| r.kind == ChatKind::Public && r.has_password),
        (RoomRule::ReadOnly(true), |r| r.read_only),
        (RoomRule::ReadOnly(false), |r| !r.read_only),
        (RoomRule::Lobby { on: true, until }, |r| r.lobby && r.lobby_until == 1_793_086_400),
        (RoomRule::Lobby { on: true, until: 0 }, |r| r.lobby && r.lobby_until == 0),
        (RoomRule::Lobby { on: false, until: 0 }, |r| !r.lobby),
        (RoomRule::Expire(28_800), |r| r.expire_after == 28_800),
        (RoomRule::Expire(0), |r| r.expire_after == 0),
        (RoomRule::MentionAll(MentionAll::Moderators), |r| r.mentions_moderators),
        (RoomRule::MentionAll(MentionAll::Everyone), |r| !r.mentions_moderators),
        (RoomRule::OpenTo(OpenTo::Users), |r| r.open_to == OpenTo::Users),
        (RoomRule::OpenTo(OpenTo::Everyone), |r| r.open_to == OpenTo::Everyone),
        (RoomRule::OpenTo(OpenTo::Participants), |r| r.open_to == OpenTo::Participants),
    ];
    let mut h = listed(moderated());
    h.server().data.lock().unwrap().chat.now = 1_793_000_000;
    for (i, (rule, made)) in cases.into_iter().enumerate() {
        let (done, told) = ask(&mut h, rule.clone());
        let now = done.unwrap_or_else(|e| panic!("{rule:?}: {e:?}"));
        assert!(made(&now), "{rule:?}: {now:?}");
        assert_eq!(told, [now], "{rule:?}");
        assert_eq!(writes(&h).len(), i + 1, "one call each");
        // What a listing says afterwards is the same.
        let kept = h.w.rooms.get("abc123").map(|r| r.room.clone()).unwrap();
        assert!(made(&kept));
    }
}

/// An answer without the room, and one about another room: the room is read, never guessed.
#[test]
fn an_answer_without_the_room_is_completed() {
    for how in [Mishap::Blank, Mishap::AnotherRoom] {
        let mut h = listed(moderated());
        mishap(&h, "PUT", "read-only", how);
        let (done, told) = ask(&mut h, RoomRule::ReadOnly(true));
        let now = done.unwrap();
        assert!(now.token == "abc123" && now.read_only, "{how:?}");
        assert_eq!(told, [now]);
    }
}

/// What the window wouldn't offer isn't sent either: the rule is the same.
#[test]
fn what_cannot_be_changed_is_not_sent() {
    let user = ChatRoom { participant_type: 3, ..moderated() };
    let far = ChatRoom { remote: "https://studio.example".into(), ..moderated() };
    let two = ChatRoom { kind: 1, ..moderated() };
    let kept = ChatRoom { attributes: 2, ..moderated() };
    let small = ChatRoom { object: ("room".into(), "xyz".into()), ..moderated() };
    let cases = [
        (user, RoomRule::ReadOnly(true), RuleError::NotModerator),
        (far, RoomRule::Expire(3_600), RuleError::Kind),
        (two, RoomRule::ReadOnly(true), RuleError::Kind),
        (kept, guests(None), RuleError::Preserved),
        (small, RoomRule::Lobby { on: true, until: 0 }, RuleError::Kind),
        (moderated(), RoomRule::Password(Some(PASSWORD.into())), RuleError::Kind),
        (moderated(), RoomRule::Lobby { on: true, until: 1_000 }, RuleError::Time),
        (moderated(), RoomRule::Expire(u32::MAX), RuleError::Refused { status: 0 }),
    ];
    for (room, rule, why) in cases {
        let mut h = listed(room);
        assert_eq!(ask(&mut h, rule.clone()).0, Err(why), "{rule:?}");
        assert!(writes(&h).is_empty(), "{rule:?}");
    }
    let mut h = listed(moderated());
    older(&h, "message-expiration");
    assert_eq!(ask(&mut h, RoomRule::Expire(3_600)).0, Err(RuleError::Kind));
    h.server().data.lock().unwrap().chat.force_passwords = true;
    assert_eq!(ask(&mut h, guests(None)).0, Err(RuleError::PasswordNeeded));
    assert!(writes(&h).is_empty());
    // A room that isn't there, or isn't one.
    for room in ["none1234", "../x"] {
        h.job(Job::Rule { account: ACCOUNT.into(), room: room.into(), ask: 1, rule: RoomRule::ReadOnly(true) });
        assert!(matches!(h.take().as_slice(), [Event::RuleDone { ask: 1, result: Err(RuleError::Gone), .. }]), "{room}");
    }
}

/// Each refusal is said for what it is, and the room is told as the server has it.
#[test]
fn each_refusal_is_said() {
    let cases = [
        (400, "forced", RoomRule::Expire(3_600), RuleError::Forced),
        (400, "forced", RoomRule::OpenTo(OpenTo::Users), RuleError::Forced),
        (403, "preserved", guests(None), RuleError::Preserved),
        (400, "classified", RoomRule::OpenTo(OpenTo::Users), RuleError::Preserved),
        (400, "breakout-room", guests(None), RuleError::Kind),
        (400, "type", RoomRule::ReadOnly(true), RuleError::Kind),
        (400, "object", RoomRule::Lobby { on: true, until: 0 }, RuleError::Kind),
        (400, "value", RoomRule::Expire(3_600), RuleError::Refused { status: 400 }),
        (403, "", RoomRule::MentionAll(MentionAll::Moderators), RuleError::NotModerator),
        (404, "", RoomRule::ReadOnly(true), RuleError::Refused { status: 404 }),
    ];
    for (status, word, rule, why) in cases {
        let mut h = listed(moderated());
        // Meanwhile another moderator renamed it: the refusal brings the room up to date.
        on_server(&h, |r| r.name = "Budget 2027".into());
        h.server().data.lock().unwrap().chat.rules.refuse_next = Some((status, word));
        let (done, told) = ask(&mut h, rule.clone());
        assert_eq!(done, Err(why), "{status} {word} {rule:?}");
        assert_eq!(told.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Budget 2027"]);
        assert_eq!(writes(&h).len(), 1, "asked once");
    }
    // The conversation went meanwhile.
    let mut h = listed(moderated());
    on_server(&h, |r| r.gone = true);
    h.job(Job::Rule { account: ACCOUNT.into(), room: "abc123".into(), ask: 7, rule: RoomRule::ReadOnly(true) });
    let events = h.take();
    assert!(events.iter().any(|e| matches!(e, Event::Gone { room, .. } if room == "abc123")), "{events:?}");
    assert!(events.iter().any(|e| matches!(e, Event::RuleDone { result: Err(RuleError::Gone), .. })), "{events:?}");
}

/// What the administrator imposes is shown in place of what was wanted; a value that can't be isn't.
#[test]
fn an_imposed_value_is_shown() {
    for (what, value, rule, shown) in [
        ("message-expiration", 604_800, RoomRule::Expire(3_600), 604_800),
        ("message-expiration", -5, RoomRule::Expire(3_600), 0),
        ("message-expiration", i64::MAX, RoomRule::Expire(3_600), 0),
    ] {
        let mut h = listed(moderated());
        h.server().data.lock().unwrap().chat.rules.forced = vec![(what, value)];
        let (done, told) = ask(&mut h, rule);
        assert_eq!(done, Err(RuleError::Forced));
        assert_eq!(told.last().unwrap().expire_after, shown, "{value}");
    }
    let mut h = listed(moderated());
    h.server().data.lock().unwrap().chat.rules.forced = vec![("mention-permissions", 1), ("listable", 1)];
    assert!(ask(&mut h, RoomRule::MentionAll(MentionAll::Everyone)).1.last().unwrap().mentions_moderators);
    assert_eq!(ask(&mut h, RoomRule::OpenTo(OpenTo::Participants)).1.last().unwrap().open_to, OpenTo::Users);
}

fn picky(h: &Harness, words: &str) {
    let mut data = h.server().data.lock().unwrap();
    (data.chat.rules.shortest, data.chat.rules.too_short) = (10, words.into());
}

/// A password refused leaves the room as it was, and says why in the server's words, which never
/// say the password again.
#[test]
fn a_refused_password_says_why_and_never_itself() {
    for rule in [guests(Some("court")), RoomRule::Password(Some("court".into()))] {
        let open = matches!(rule, RoomRule::Password(_));
        let mut h = listed(ChatRoom { kind: if open { 3 } else { 2 }, ..moderated() });
        picky(&h, WORDS);
        assert_eq!(ask(&mut h, rule.clone()).0, Err(RuleError::PasswordRefused { words: WORDS.into() }));
        assert_eq!(on_server(&h, |r| (r.kind, r.password.clone())), (if open { 3 } else { 2 }, String::new()));
        picky(&h, "“court” is too short");
        assert_eq!(ask(&mut h, rule).0, Err(RuleError::PasswordRefused { words: String::new() }));
    }
}

/// A Talk that takes no password with the opening: opened, then locked.
#[test]
fn an_older_talk_opens_then_locks() {
    let mut h = listed(moderated());
    older(&h, "conversation-creation-password");
    let now = ask(&mut h, guests(Some(PASSWORD))).0.unwrap();
    assert!(now.kind == ChatKind::Public && now.has_password);
    let calls: Vec<(String, String)> = writes(&h);
    assert_eq!(calls, [("POST", "v4/room/abc123/public"), ("PUT", "v4/room/abc123/password")].map(|(m, p)| (m.to_string(), p.to_string())));
}

/// Whatever goes wrong with the password, the room isn't left open without it.
#[test]
fn a_room_is_never_left_open_without_its_password() {
    // The password refused, the server failing, asking to wait, or not answering (done or not);
    // or the opening itself without an answer.
    let cases = [
        ("PUT", "password", None),
        ("PUT", "password", Some(Mishap::Status(403))),
        ("PUT", "password", Some(Mishap::Status(500))),
        ("PUT", "password", Some(Mishap::Status(429))),
        ("PUT", "password", Some(Mishap::Lost)),
        ("PUT", "password", Some(Mishap::DoneThenLost)),
        ("POST", "public", Some(Mishap::DoneThenLost)),
        ("POST", "public", Some(Mishap::Endless)),
        ("POST", "public", Some(Mishap::Page)),
        ("PUT", "password", Some(Mishap::Endless)),
    ];
    for (method, what, how) in cases {
        for cut in [false, true] {
            let mut h = listed(moderated());
            older(&h, "conversation-creation-password");
            match how {
                Some(how) => mishap(&h, method, what, how),
                None => picky(&h, WORDS),
            }
            if cut {
                mishap(&h, "DELETE", "public", Mishap::Lost);
            }
            let (done, told) = ask(&mut h, guests(Some("court")));
            let why = done.expect_err("not made");
            if how.is_none() {
                assert_eq!(why, RuleError::PasswordRefused { words: WORDS.into() });
            }
            assert_eq!(on_server(&h, |r| r.kind), 2, "{method} {what} {how:?}: left open");
            assert!(told.iter().all(|r| r.kind == ChatKind::Group), "{how:?}: never shown open");
        }
    }
    // One that was open stays so: its password alone wasn't taken.
    let mut h = listed(ChatRoom { kind: 3, ..moderated() });
    older(&h, "conversation-creation-password");
    picky(&h, WORDS);
    assert!(ask(&mut h, guests(Some("court"))).0.is_err());
    assert_eq!(on_server(&h, |r| r.kind), 3);
    // When it can't be closed, it is shown as it is: open.
    let mut h = listed(moderated());
    older(&h, "conversation-creation-password");
    picky(&h, WORDS);
    for _ in 0..2 {
        mishap(&h, "DELETE", "public", Mishap::Status(500));
    }
    let (done, told) = ask(&mut h, guests(Some("court")));
    assert!(done.is_err());
    assert_eq!(told.last().map(|r| (r.kind.clone(), r.has_password)), Some((ChatKind::Public, false)));
}

/// Nothing waits: refused at once without the network, and never sent when it is back.
#[test]
fn nothing_waits_for_the_network() {
    let mut h = listed(moderated());
    mishap(&h, "PUT", "read-only", Mishap::Lost);
    assert_eq!(ask(&mut h, RoomRule::ReadOnly(true)).0, Err(RuleError::Offline));
    assert_eq!(writes(&h).len(), 1);
    // The connection rests: the next is refused without a call.
    let before = h.calls();
    assert_eq!(ask(&mut h, guests(Some(PASSWORD))).0, Err(RuleError::Offline));
    assert_eq!(h.calls(), before);
    h.pass_time(600);
    h.settle();
    assert_eq!(writes(&h).len(), 1, "nothing is sent again");
    assert_eq!(on_server(&h, |r| (r.kind, r.read_only)), (2, false));
}

/// A change made whose answer was lost is seen at the next listing, a whole one.
#[test]
fn a_change_whose_answer_was_lost_is_seen_later() {
    let mut h = listed(moderated());
    mishap(&h, "POST", "message-expiration", Mishap::DoneThenLost);
    let (done, told) = ask(&mut h, RoomRule::Expire(3_600));
    assert!(done == Err(RuleError::Offline) && told.is_empty(), "nothing is shown before the server says it");
    h.pass_time(120);
    h.settle();
    let kept = h.w.rooms.get("abc123").map(|r| r.room.expire_after);
    assert_eq!(kept, Some(3_600));
    assert_eq!(writes(&h).len(), 1);
}

/// An answer that can't be read (a page in the server's place, one past what is read) says nothing: the
/// change may be made. It isn't said that the server refused it, and the list is read at once.
#[test]
fn an_answer_that_cannot_be_read_says_nothing_of_the_change() {
    for how in [Mishap::Endless, Mishap::Page] {
        let mut h = listed(moderated());
        mishap(&h, "PUT", "read-only", how);
        let (done, told) = ask(&mut h, RoomRule::ReadOnly(true));
        assert_eq!((done, told), (Err(RuleError::Offline), Vec::new()), "{how:?}");
        h.settle();
        assert_eq!(h.w.rooms.get("abc123").map(|r| r.room.read_only), Some(true), "{how:?}");
        assert_eq!(writes(&h).len(), 1, "{how:?}");
    }
}

/// The password is in no event, no job written out, and nothing of the copy.
#[test]
fn the_password_is_written_nowhere() {
    let mut h = listed(moderated());
    let rule = guests(Some(PASSWORD));
    let job = Job::Rule { account: ACCOUNT.into(), room: "abc123".into(), ask: 7, rule: rule.clone() };
    assert!(!format!("{job:?} {rule:?}").contains(PASSWORD));
    h.job(job);
    let events = format!("{:?}", h.take());
    assert!(events.contains("RuleDone") && !events.contains(PASSWORD), "{events}");
    assert_eq!(on_server(&h, |r| r.password.clone()), PASSWORD, "the server has it");
    let kept = format!("{:?}", h.w.rooms);
    assert!(!kept.contains(PASSWORD));
    assert!(!format!("{:?}", h.server().calls()).contains(PASSWORD));
    let files = h.store.snapshot(|_| true);
    assert!(!files.is_empty() && files.iter().all(|(_, bytes)| !String::from_utf8_lossy(bytes).contains(PASSWORD)));
}
