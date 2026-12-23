// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the conversations' avatars (`talk.avatar`): which can be asked for and when again,
//! what is believed of an answer, and what is let go.

use quatrelle_model::pim::talk::{AVATAR_FOR, AVATAR_MAX, AvatarLook};
use quatrelle_model::pim::teams::{Picture, Status};

use super::*;
use crate::CmdError;

/// When the session of the tests is ([`started`]).
const NOW: i64 = 1_763_200_000;

fn avatars_on(s: &mut Session) {
    let caps = quatrelle_model::NextcloudCaps { talk: true, chat: true, avatars: true, ..Default::default() };
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
}

fn pictured(token: &str, version: &str) -> TalkRoom {
    TalkRoom { token: token.into(), name: token.into(), kind: ChatKind::Group, avatar: version.into(), custom_avatar: true, ..Default::default() }
}

fn of_two(token: &str) -> TalkRoom {
    TalkRoom { kind: ChatKind::OneOnOne, custom_avatar: false, ..pictured(token, "v1") }
}

fn list(s: &mut Session, rooms: Vec<TalkRoom>) {
    s.apply(event(talk::Event::Rooms { account: "sample".into(), rooms, invitations: vec![], full: true }));
}

fn with(name: &str, rooms: Vec<TalkRoom>) -> Session {
    let mut s = started(name);
    avatars_on(&mut s);
    list(&mut s, rooms);
    s.take_jobs();
    s
}

fn chat(token: &str) -> String {
    row_id("sample", token)
}

fn ask(s: &mut Session, token: &str) -> bool {
    s.run("talk.avatar", &json!({"chat": chat(token)})).unwrap()["asked"].as_bool().unwrap()
}

/// What the workers were asked: conversation and version.
fn asked(s: &mut Session) -> Vec<(String, String)> {
    let jobs = talk_jobs(s).into_iter();
    jobs.filter_map(|j| if let talk::Job::Avatar { room, version, .. } = j { Some((room, version)) } else { None }).collect()
}

fn came(s: &mut Session, room: &str, version: &str, look: Option<AvatarLook>, bytes: &[u8]) {
    s.apply(event(talk::Event::Avatar { account: "sample".into(), room: room.into(), version: version.into(), look, bytes: bytes.to_vec() }));
}

fn image(digit: char) -> AvatarLook {
    AvatarLook::Image { hash: digit.to_string().repeat(64) }
}

fn picture(digit: char) -> Picture {
    Picture::Avatar { hash: digit.to_string().repeat(64) }
}

#[test]
fn an_avatar_is_asked_for_a_listed_conversation_that_has_one() {
    let mut s = started("talk-avatar-params");
    for bad in [json!({}), json!({"chat": 7}), json!({"chat": chat("gone")}), json!({"chat": "../r1@sample"})] {
        assert!(matches!(s.run("talk.avatar", &bad), Err(CmdError::Params(_))), "{bad}");
    }
    let said = |s: &mut Session| s.run("talk.avatar", &json!({"chat": chat("r1")}));
    list(&mut s, vec![pictured("r1", "v1")]);
    assert!(matches!(said(&mut s), Err(CmdError::Disabled(_))), "this server has none");
    avatars_on(&mut s);
    list(&mut s, vec![TalkRoom { custom_avatar: false, ..pictured("r1", "v1") }]);
    assert!(matches!(said(&mut s), Err(CmdError::Disabled(_))), "a group with the drawing of its kind");
    assert!(!s.talk_wants_avatar(&chat("r1")) && !s.talk_wants_avatar("nonsense"));
    s.take_jobs();
    list(&mut s, vec![pictured("r1", "v1")]);
    assert!(s.talk_wants_avatar(&chat("r1")) && ask(&mut s, "r1"));
    assert!(!s.talk_wants_avatar(&chat("r1")) && !ask(&mut s, "r1"), "once");
    assert_eq!(asked(&mut s), [("r1".to_string(), "v1".to_string())]);
    done(s);
}

#[test]
fn one_known_is_asked_again_when_its_version_changes() {
    let mut s = with("talk-avatar-version", vec![pictured("r1", "v1")]);
    ask(&mut s, "r1");
    came(&mut s, "r1", "v1", Some(image('a')), b"picture");
    assert_eq!(s.talk_chats.avatar(&chat("r1")), Some(&image('a')));
    assert_eq!(s.talk_chats.take_avatars(), [(picture('a'), b"picture".to_vec())]);
    assert!(s.talk_chats.take_avatars().is_empty(), "once");
    s.set_clock(NOW + 10 * AVATAR_FOR, 0);
    assert!(!s.talk_wants_avatar(&chat("r1")));
    list(&mut s, vec![pictured("r1", "v2")]);
    assert!(s.talk_wants_avatar(&chat("r1")));
    assert_eq!(s.talk_chats.avatar(&chat("r1")), Some(&image('a')), "the one there was, meanwhile");
    // Taken off: the drawing of its kind is back.
    list(&mut s, vec![TalkRoom { custom_avatar: false, ..pictured("r1", "v3") }]);
    assert_eq!(s.talk_chats.avatar(&chat("r1")), None);
    done(s);
}

#[test]
fn the_other_persons_photo_is_asked_again_after_a_day() {
    let mut s = with("talk-avatar-day", vec![of_two("r1")]);
    ask(&mut s, "r1");
    came(&mut s, "r1", "v1", Some(image('a')), b"picture");
    let now = NOW;
    s.set_clock(now + AVATAR_FOR - 1, 0);
    assert!(!s.talk_wants_avatar(&chat("r1")));
    s.set_clock(now + AVATAR_FOR, 0);
    assert!(s.talk_wants_avatar(&chat("r1")));
    done(s);
}

/// One that couldn't be asked for waits for the server to be back, the copy's shown meanwhile.
#[test]
fn one_that_could_not_be_asked_waits_for_the_server() {
    let mut s = with("talk-avatar-later", vec![of_two("r1"), pictured("r2", "v2")]);
    ask(&mut s, "r1");
    ask(&mut s, "r2");
    came(&mut s, "r1", "v1", None, b"");
    came(&mut s, "r1", "v1", Some(image('a')), b"picture");
    came(&mut s, "r2", "v2", None, b"");
    assert_eq!(s.talk_chats.avatar(&chat("r1")), Some(&image('a')));
    assert!(!s.talk_wants_avatar(&chat("r1")) && !s.talk_wants_avatar(&chat("r2")) && !ask(&mut s, "r2"));
    s.apply(event(talk::Event::Status { account: "sample".into(), status: Status::UpToDate }));
    assert!(s.talk_wants_avatar(&chat("r1")), "the copy's is to be read again");
    assert!(ask(&mut s, "r2"));
    // Nothing says it is back: a while later all the same.
    came(&mut s, "r2", "v2", None, b"");
    s.set_clock(NOW + 299, 0);
    assert!(!s.talk_wants_avatar(&chat("r2")));
    s.set_clock(NOW + 300, 0);
    assert!(s.talk_wants_avatar(&chat("r2")));
    done(s);
}

#[test]
fn what_is_not_as_it_can_be_is_nothing() {
    let mut s = with("talk-avatar-unsound", vec![pictured("r1", "v1")]);
    let bad_hash = AvatarLook::Image { hash: "../x".into() };
    let words = AvatarLook::Emoji { emoji: "two words".into() };
    for (look, bytes) in [(bad_hash, vec![1]), (words, vec![]), (image('a'), vec![]), (image('a'), vec![0; AVATAR_MAX + 1])] {
        came(&mut s, "r1", "v1", Some(look), &bytes);
        assert_eq!(s.talk_chats.avatar(&chat("r1")), Some(&AvatarLook::None));
        assert!(s.talk_chats.take_avatars().is_empty());
    }
    came(&mut s, "unlisted", "v1", Some(image('a')), b"picture");
    assert!(s.talk_chats.take_avatars().is_empty() && s.talk_chats.avatar(&chat("unlisted")).is_none());
    done(s);
}

/// The same image in two conversations is handed over once; let go by the window, both are asked
/// for again.
#[test]
fn an_image_is_handed_over_once_whatever_shows_it() {
    let mut s = with("talk-avatar-shared", vec![pictured("r1", "v1"), pictured("r2", "v1"), pictured("r3", "v1")]);
    for (room, look) in [("r1", image('a')), ("r2", image('a')), ("r3", image('b'))] {
        ask(&mut s, room);
        came(&mut s, room, "v1", Some(look), b"picture");
    }
    assert_eq!(s.talk_chats.take_avatars().len(), 2);
    s.talk_chats.avatar_let_go(&"a".repeat(64));
    assert!(s.talk_wants_avatar(&chat("r1")) && s.talk_wants_avatar(&chat("r2")) && !s.talk_wants_avatar(&chat("r3")));
    done(s);
}

/// So many are asked at once, and so many bytes held: the oldest are to be asked for again.
#[test]
fn what_is_asked_and_held_is_bounded() {
    let tokens: Vec<String> = (0..40).map(|i| format!("t{i}")).collect();
    let mut s = with("talk-avatar-bounds", tokens.iter().map(|t| pictured(t, "v1")).collect());
    assert_eq!(tokens.iter().filter(|t| ask(&mut s, t)).count(), 16);
    assert!(!s.talk_wants_avatar(&chat("t20")));
    for (i, t) in tokens.iter().enumerate() {
        came(&mut s, t, "v1", Some(AvatarLook::Image { hash: format!("{i:064x}") }), &vec![0; AVATAR_MAX]);
    }
    assert!(s.talk_wants_avatar(&chat("t0")) && !s.talk_wants_avatar(&chat("t39")));
    let held: usize = s.talk_chats.take_avatars().iter().map(|(_, b)| b.len()).sum();
    assert!(held > 0 && held <= 64 << 20, "{held}");
    done(s);
}

#[test]
fn a_conversation_left_is_forgotten() {
    let mut s = with("talk-avatar-left", vec![pictured("r1", "v1"), pictured("r2", "v1")]);
    ask(&mut s, "r1");
    ask(&mut s, "r2");
    came(&mut s, "r1", "v1", Some(image('a')), b"picture");
    s.apply(event(talk::Event::Gone { account: "sample".into(), room: "r1".into() }));
    list(&mut s, vec![pictured("r1", "v1"), pictured("r2", "v1")]);
    assert!(s.talk_wants_avatar(&chat("r1")), "come back, it is asked for anew");
    assert!(!s.talk_wants_avatar(&chat("r2")), "still on its way");
    done(s);
}
