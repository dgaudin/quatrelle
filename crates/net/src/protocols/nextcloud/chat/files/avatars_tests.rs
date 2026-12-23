// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The avatars of conversations, on the fake server: what is asked and how, what is taken of an
//! answer, what is refused, and what the copy keeps.

use std::time::Duration;

use quatrelle_model::pim::talk::{AVATAR_FOR, AVATAR_MAX, AVATAR_SVG, AVATARS_BYTES, AvatarLook, Event, Job};
use quatrelle_store::Store;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::super::store::account_name;
use super::super::worker_tests::{ACCOUNT, Harness, connecting, harness, harness_with, room};
use super::avatar_emoji_of;
use crate::fake_nextcloud::{ChatRoom, FakePreview};

const CRANE: &str = "\u{1F3D7}\u{FE0F}";

/// What a PNG starts with, then `len` bytes of `filler`: the worker looks at the first bytes only.
fn png(filler: u8, len: usize) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.resize(bytes.len() + len, filler);
    bytes
}

fn hash_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn image(bytes: &[u8]) -> Option<AvatarLook> {
    Some(AvatarLook::Image { hash: hash_of(bytes) })
}

fn svg(inside: &str) -> Vec<u8> {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg">{inside}</svg>"#).into_bytes()
}

/// A group with an avatar of its own.
fn pictured(token: &str) -> ChatRoom {
    ChatRoom { avatar_version: "v1".into(), custom_avatar: true, ..room(token, 1..=1) }
}

/// A conversation of two.
fn of_two(token: &str) -> ChatRoom {
    ChatRoom { avatar_version: "v1".into(), ..ChatRoom::new(token, "Bruno", 1) }
}

fn give(h: &Harness, token: &str, answer: FakePreview) {
    h.server().data.lock().unwrap().chat.avatars.given.insert(token.into(), answer);
}

fn serving(rooms: Vec<ChatRoom>, given: &[(&str, FakePreview)]) -> Harness {
    let mut h = harness(rooms);
    for (token, answer) in given {
        give(&h, token, answer.clone());
    }
    h.settle();
    h.take();
    h
}

fn found(bytes: Vec<u8>) -> FakePreview {
    FakePreview::found("image/png", bytes)
}

fn ask(h: &mut Harness, room: &str, version: &str) {
    h.job(Job::Avatar { account: ACCOUNT.into(), room: room.into(), version: version.into() });
}

/// The next answer about `room`.
fn answer(h: &mut Harness, room: &str) -> (String, Option<AvatarLook>, Vec<u8>) {
    match h.hear_until(|e| matches!(e, Event::Avatar { room: r, .. } if r == room)) {
        Event::Avatar { version, look, bytes, .. } => (version, look, bytes),
        other => panic!("{other:?}"),
    }
}

fn asked(h: &mut Harness, room: &str, version: &str) -> (Option<AvatarLook>, Vec<u8>) {
    ask(h, room, version);
    let (v, look, bytes) = answer(h, room);
    assert_eq!(v, version);
    (look, bytes)
}

fn requests(h: &Harness) -> usize {
    h.routes_matching("/avatar").len()
}

fn copy_of(h: &Harness) -> String {
    account_name(&h.server().base, "ana")
}

/// Another worker over the same copy and server.
fn restarted(h: Harness) -> Harness {
    let (store, server, clock) = (h.store.clone(), h.server.clone().unwrap(), h.clock.clone());
    drop(h);
    let base = server.base.clone();
    let mut h = harness_with(store, Some(server.clone()), connecting(&server), clock, &base, "ana");
    h.settle();
    h.take();
    h
}

/// An avatar asked for gets its answer, and one asked twice is fetched once.
#[test]
fn an_avatar_is_always_answered() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    ask(&mut h, "abc123", "v1");
    ask(&mut h, "abc123", "v1");
    answer(&mut h, "abc123");
    h.settle();
    assert!(!h.take().iter().any(|e| matches!(e, Event::Avatar { .. })));
    assert_eq!(requests(&h), 1);
    for (room, version) in [("../x", "v1"), ("abc123", ""), ("abc123", "a/b"), ("unlisted1", "v1")] {
        assert_eq!(asked(&mut h, room, version), (Some(AvatarLook::None), vec![]), "{room:?} {version:?}");
    }
    assert_eq!(requests(&h), 1, "nothing was asked for those");
}

#[test]
fn an_image_is_asked_with_the_accounts_own_sign_in_and_named_by_its_content() {
    let picture = png(7, 300);
    let mut h = serving(vec![pictured("abc123")], &[("abc123", found(picture.clone()))]);
    assert_eq!(asked(&mut h, "abc123", "v1"), (image(&picture), picture));
    let calls = h.server().calls();
    let call = calls.iter().find(|c| c.target.contains("/avatar")).unwrap();
    assert_eq!(call.route(), "GET /ocs/v2.php/apps/spreed/api/v1/room/abc123/avatar");
    assert!(call.shows(crate::fake_nextcloud::LOGIN, crate::fake_nextcloud::APP_PASSWORD), "the account's own sign-in");
    assert!(call.headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("OCS-APIRequest") && v == "true"), "{:?}", call.headers);
}

/// Of a drawing, its emoji alone goes on: not a byte of the drawing.
#[test]
fn a_drawing_gives_its_emoji_and_nothing_else() {
    let drawing = svg(&format!(r##"<rect fill="#ddd"/><text x="50%">{CRANE}</text>"##));
    let mut h = serving(vec![pictured("abc123")], &[("abc123", FakePreview::found("image/svg+xml", drawing))]);
    assert_eq!(asked(&mut h, "abc123", "v1"), (Some(AvatarLook::Emoji { emoji: CRANE.into() }), vec![]));
}

#[test]
fn only_an_emoji_alone_is_read_in_a_drawing() {
    let said = |inside: &str| avatar_emoji_of(&svg(inside));
    let crane = Some(CRANE.to_string());
    for good in [
        format!("<text>{CRANE}</text>"),
        format!("<title>Site</title><g><text>\n {CRANE} </text></g><text>later</text>"),
        "<text>&#x1F3D7;&#xFE0F;</text>".into(),
        "<text>&#127959;&#65039;</text>".into(),
        format!("<text><tspan>{CRANE}</tspan></text>"),
        format!("<text><![CDATA[{CRANE}]]></text>"),
    ] {
        assert_eq!(said(&good), crane, "{good}");
    }
    let long = format!("<text>{CRANE}</text><!--{}-->", "x".repeat(AVATAR_SVG));
    let deep = format!("{}<text>{CRANE}</text>", "<g>".repeat(5_000));
    for bad in [
        "".into(),
        "<text>AE</text>".into(),
        "<text></text>".into(),
        format!("<text>{CRANE}\u{1F6A7}</text>"),
        // The first text is the one that counts.
        format!("<text>AE</text><text>{CRANE}</text>"),
        format!("<script>alert(1)</script><text>{CRANE}</text>"),
        format!("<text>{CRANE}</text><SCRIPT>alert(1)</SCRIPT>"),
        format!("<text><image href=\"https://far.example/a.png\"></image>{CRANE}</text>"),
        "<text>&crane;</text>".into(),
        "<text>&#xD800;</text>".into(),
        "<text>&#99999999999;</text>".into(),
        format!("<text>{CRANE}"),
        format!("<text>{}{CRANE}</text>", " ".repeat(5_000)),
        long,
        deep,
    ] {
        assert_eq!(said(&bad), None, "{}", bad.chars().take(80).collect::<String>());
    }
    let whole = String::from_utf8(svg(&format!("<text>{CRANE}</text>"))).unwrap();
    assert_eq!(avatar_emoji_of(format!("\u{FEFF}<?xml version=\"1.0\"?>{whole}").as_bytes()), crane);
    for declared in ["<!DOCTYPE svg>", "<!doctype svg [<!ENTITY a \"b\">]>"] {
        assert_eq!(avatar_emoji_of(format!("{declared}{whole}").as_bytes()), None, "{declared}");
    }
    assert_eq!(avatar_emoji_of(format!("<html><text>{CRANE}</text></html>").as_bytes()), None, "not a drawing");
    let mut bad = whole.into_bytes();
    bad.push(0xFF);
    assert_eq!(avatar_emoji_of(&bad), None, "not text");
}

#[test]
fn what_is_not_a_small_picture_shows_nothing() {
    let page = b"<html>sign in</html>".to_vec();
    for (what, bytes) in [("too big", png(1, AVATAR_MAX)), ("3 MiB", png(1, 3 << 20)), ("a page said to be a picture", page), ("nothing", vec![])] {
        let mut h = serving(vec![pictured("abc123")], &[("abc123", found(bytes))]);
        assert_eq!(asked(&mut h, "abc123", "v1"), (Some(AvatarLook::None), vec![]), "{what}");
        assert_eq!(asked(&mut h, "abc123", "v1"), (Some(AvatarLook::None), vec![]), "{what}");
        assert_eq!(requests(&h), 1, "{what}: not asked again");
    }
    // As big as one may be is taken.
    let whole = png(1, AVATAR_MAX - 8);
    let mut h = serving(vec![pictured("abc123")], &[("abc123", found(whole.clone()))]);
    assert_eq!(asked(&mut h, "abc123", "v1").0, image(&whole));
}

#[test]
fn a_redirect_is_not_followed() {
    let there = png(2, 40);
    let mut h = serving(vec![pictured("abc123"), pictured("def456")], &[("def456", found(there))]);
    let to = format!("{}/ocs/v2.php/apps/spreed/api/v1/room/def456/avatar", h.server().base);
    give(&h, "abc123", FakePreview { status: 302, content_type: "text/html".into(), bytes: vec![], location: Some(to) });
    assert_eq!(asked(&mut h, "abc123", "v1"), (Some(AvatarLook::None), vec![]));
    assert!(h.routes_matching("def456/avatar").is_empty(), "nowhere else was asked");
}

/// At most two are asked at once; the others wait for their turn, and all are answered.
#[test]
fn two_at_once_and_the_others_after() {
    let tokens: Vec<String> = (0..6).map(|i| format!("room000{i}")).collect();
    let mut h = serving(tokens.iter().map(|t| pictured(t)).collect(), &[]);
    for t in &tokens {
        give(&h, t, found(png(3, 20)));
        ask(&mut h, t, "v1");
    }
    // The worker hears nothing yet: no third one starts.
    let first = [h.rx.recv_timeout(Duration::from_secs(60)).unwrap(), h.rx.recv_timeout(Duration::from_secs(60)).unwrap()];
    assert!(h.rx.recv_timeout(Duration::from_millis(500)).is_err(), "a third was asked");
    for m in first {
        h.w.hear(m);
    }
    for t in &tokens {
        assert!(answer(&mut h, t).1.is_some());
    }
    assert_eq!(requests(&h), 6);
}

/// The copy answers while the version holds, restarted or not; a new version is asked for.
#[test]
fn the_copy_answers_until_the_version_changes() {
    let (one, two) = (png(1, 50), png(2, 60));
    let mut h = serving(vec![pictured("abc123")], &[("abc123", found(one.clone()))]);
    asked(&mut h, "abc123", "v1");
    let mut h = restarted(h);
    h.advance(10 * 86_400);
    assert_eq!(asked(&mut h, "abc123", "v1"), (image(&one), one.clone()));
    assert_eq!(requests(&h), 1);
    give(&h, "abc123", found(two.clone()));
    assert_eq!(asked(&mut h, "abc123", "v2"), (image(&two), two));
    assert_eq!(requests(&h), 2);
    assert_eq!(h.store.account_files(&copy_of(&h), "avatars").unwrap().len(), 1, "the old one is gone");
}

/// A photo may change without its version: in a conversation of two it is asked again after a day.
#[test]
fn a_photo_is_asked_again_after_a_day() {
    let photo = png(1, 50);
    let mut h = serving(vec![of_two("abc123")], &[("abc123", found(photo.clone()))]);
    asked(&mut h, "abc123", "v1");
    h.advance(u64::try_from(AVATAR_FOR).unwrap() - 60);
    asked(&mut h, "abc123", "v1");
    assert_eq!(requests(&h), 1);
    h.advance(120);
    let new = png(9, 50);
    give(&h, "abc123", found(new.clone()));
    assert_eq!(asked(&mut h, "abc123", "v1"), (image(&new), new));
    assert_eq!(requests(&h), 2);
}

/// Out of reach: asked again later, and what the copy has is shown, under its own version.
#[test]
fn out_of_reach_the_copy_is_shown() {
    let picture = png(1, 50);
    let mut h = serving(vec![pictured("abc123"), pictured("def456")], &[("abc123", found(picture.clone()))]);
    asked(&mut h, "abc123", "v1");
    h.w.set_offline(true);
    ask(&mut h, "abc123", "v2");
    assert_eq!(answer(&mut h, "abc123"), ("v2".into(), None, vec![]));
    assert_eq!(answer(&mut h, "abc123"), ("v1".into(), image(&picture), picture));
    assert_eq!(asked(&mut h, "def456", "v1"), (None, vec![]));
    assert_eq!(requests(&h), 1);
}

/// A server failing on one keeps the picture there was, and isn't asked again and again.
#[test]
fn a_server_failing_keeps_the_picture() {
    let picture = png(1, 50);
    let mut h = serving(vec![pictured("abc123")], &[("abc123", found(picture.clone()))]);
    asked(&mut h, "abc123", "v1");
    give(&h, "abc123", FakePreview { status: 500, content_type: "text/html".into(), bytes: vec![], location: None });
    for _ in 0..3 {
        assert_eq!(asked(&mut h, "abc123", "v2"), (image(&picture), picture.clone()));
    }
    assert_eq!(requests(&h), 2);
    // Its next run asks again.
    let mut h = restarted(h);
    give(&h, "abc123", found(png(4, 4)));
    assert_eq!(asked(&mut h, "abc123", "v2").0, image(&png(4, 4)));
}

/// A server too busy is left alone, and the avatar asked again later.
#[test]
fn a_busy_server_is_asked_later() {
    let mut h = serving(vec![pictured("abc123")], &[]);
    give(&h, "abc123", FakePreview { status: 429, content_type: "text/html".into(), bytes: vec![], location: None });
    assert_eq!(asked(&mut h, "abc123", "v1"), (None, vec![]));
    assert_eq!(asked(&mut h, "abc123", "v1"), (None, vec![]));
    assert_eq!(requests(&h), 1, "not before its time");
}

/// The same image in two conversations is kept once, and stays while one has it.
#[test]
fn an_image_is_kept_once_by_what_it_is() {
    let same = png(5, 90);
    let mut h = serving(vec![pictured("abc123"), pictured("def456")], &[("abc123", found(same.clone())), ("def456", found(same.clone()))]);
    asked(&mut h, "abc123", "v1");
    asked(&mut h, "def456", "v1");
    let files = |h: &Harness| h.store.account_files(&copy_of(h), "avatars").unwrap();
    assert_eq!(files(&h), [format!("{}.bin", hash_of(&same))]);
    give(&h, "abc123", FakePreview::found("image/svg+xml", svg("<text>AE</text>")));
    assert_eq!(asked(&mut h, "abc123", "v2").0, Some(AvatarLook::None));
    assert_eq!(files(&h).len(), 1);
    assert_eq!(asked(&mut h, "def456", "v1"), (image(&same), same));
    assert_eq!(requests(&h), 3);
}

/// An image of the copy that is no longer what its name says isn't shown: it is asked for again.
#[test]
fn an_image_changed_in_the_copy_is_not_shown() {
    let picture = png(1, 50);
    let mut h = serving(vec![pictured("abc123")], &[("abc123", found(picture.clone()))]);
    asked(&mut h, "abc123", "v1");
    let key = format!("avatars/{}.bin", hash_of(&picture));
    h.store.write_account_files(&copy_of(&h), &[(key, png(6, 50))]).unwrap();
    assert_eq!(asked(&mut h, "abc123", "v1"), (image(&picture), picture));
    assert_eq!(requests(&h), 2);
}

fn write_index(h: &Harness, index: &Value) {
    h.store.write_account_files(&copy_of(h), &[("avatars.json".into(), index.to_string().into_bytes())]).unwrap();
}

/// A damaged index costs a request, never more, and what it can't be believed on is passed over.
#[test]
fn a_damaged_index_is_passed_over() {
    let picture = png(1, 50);
    let bad_look = |look: Value| json!({"abc123": {"version": "v1", "look": look, "hash": "../../x", "emoji": "two words", "at": 1, "size": 1}});
    for index in [json!([1]), json!({"abc123": 7}), bad_look(json!("image")), bad_look(json!("emoji")), bad_look(json!("other"))] {
        let mut h = serving(vec![pictured("abc123")], &[("abc123", found(picture.clone()))]);
        write_index(&h, &index);
        assert_eq!(asked(&mut h, "abc123", "v1").0, image(&picture), "{index}");
        assert_eq!(requests(&h), 1, "{index}");
    }
}

fn index_of(h: &Harness) -> serde_json::Map<String, Value> {
    let bytes = h.store.account_file(&copy_of(h), "avatars.json").unwrap().unwrap();
    serde_json::from_slice::<Value>(&bytes).unwrap().as_object().unwrap().clone()
}

fn entry(i: usize, size: usize) -> Value {
    json!({"version": "v1", "look": "image", "hash": format!("{i:064x}"), "at": 1_000 + i, "size": size})
}

/// What is of a conversation no longer listed, and an image nothing names, leave the copy.
#[test]
fn what_nothing_shows_leaves_the_copy() {
    let mut h = serving(vec![pictured("abc123"), pictured("def456")], &[("abc123", found(png(1, 10)))]);
    write_index(&h, &json!({"left0001": entry(9_999, 10), "def456": entry(1, 10)}));
    let at = |i: usize| format!("avatars/{i:064x}.bin");
    h.store.write_account_files(&copy_of(&h), &[(at(9_999), png(1, 1)), (at(7), png(1, 1)), (at(1), png(1, 1))]).unwrap();
    asked(&mut h, "abc123", "v1");
    assert_eq!(index_of(&h).keys().collect::<Vec<_>>(), ["abc123", "def456"]);
    let mut files = [format!("{}.bin", hash_of(&png(1, 10))), format!("{:064x}.bin", 1)];
    files.sort();
    let mut kept = h.store.account_files(&copy_of(&h), "avatars").unwrap();
    kept.sort();
    assert_eq!(kept, files);
}

/// The copy holds so many bytes, one image shared counted once: the oldest go first, with their
/// files.
#[test]
fn the_oldest_leave_a_full_copy() {
    let tokens: Vec<String> = (0..40).map(|i| format!("room{i:04}")).collect();
    let full = |named: &dyn Fn(usize) -> usize| {
        let mut h = serving(tokens.iter().map(|t| pictured(t)).collect(), &[(tokens[0].as_str(), found(png(1, 10)))]);
        let index: serde_json::Map<String, Value> = (1..=30).map(|i| (tokens[i].clone(), entry(named(i), AVATAR_MAX))).collect();
        write_index(&h, &index.into());
        asked(&mut h, &tokens[0], "v1");
        index_of(&h)
    };
    let kept = full(&|i| i);
    assert_eq!(kept.len(), AVATARS_BYTES / AVATAR_MAX, "one of the biggest left for the new one");
    assert!(kept.contains_key(&tokens[30]) && kept.contains_key(&tokens[0]) && !kept.contains_key(&tokens[1]));
    assert_eq!(full(&|_| 1).len(), 31);
}

/// What the copy has goes with it.
#[test]
fn the_avatars_go_with_the_copy() {
    let mut h = serving(vec![pictured("abc123")], &[("abc123", found(png(1, 50)))]);
    asked(&mut h, "abc123", "v1");
    let (account, store): (String, Store) = (copy_of(&h), h.store.clone());
    assert!(!h.w.job(Job::Stop { account: ACCOUNT.into(), forget: true }));
    assert!(store.account_files(&account, "avatars").unwrap().is_empty() && store.account_file(&account, "avatars.json").unwrap().is_none());
}
