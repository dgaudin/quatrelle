// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: who is there in Talk. The list draws a dot at the avatar of a conversation of two whose
//! other person has a status (never for a group, a guest or a status the server didn't give) and
//! says its word to a screen reader; the bar names the status under the name with its message
//! (until its time is past); the participants' menu draws a dot, a name and a message for each,
//! a guest marked as one and without a dot. With `QUATRELLE_FRAME_PNG` set to a folder, the list,
//! the bar and the menu are painted there, light and dark.

use quatrelle_engine::model::pim::talk::{StatusKind, TalkPerson, TalkStatus};

use super::super::super::super::list::follow_up::{Textures, frame_with_size};
use super::*;

fn status(kind: StatusKind, icon: &str, message: &str, clear_at: i64) -> TalkStatus {
    TalkStatus { kind, icon: icon.into(), message: message.into(), clear_at }
}

fn pair(token: &str, name: &str, at: i64, status: Option<TalkStatus>) -> TalkRoom {
    TalkRoom { kind: ChatKind::OneOnOne, status, ..room(token, name, at) }
}

fn member(id: &str, name: &str, status: Option<TalkStatus>) -> TalkPerson {
    TalkPerson { who: Sender::User { id: id.into(), name: name.into(), identity_type: None, tenant_id: None }, status }
}

fn people(a: &mut MailApp, token: &str, people: Vec<TalkPerson>) {
    let count = u32::try_from(people.len()).unwrap();
    a.session.apply(talk_event(talk::Event::People { account: "sample".into(), room: token.into(), people, count }));
}

/// The size of the frames drawn.
fn size() -> egui::Vec2 {
    egui::vec2(SIZE.0 as f32, SIZE.1 as f32)
}

/// The dots of a frame: the filled circles of a dot's radius, with their colours.
fn dots(shapes: &[egui::Shape]) -> Vec<(egui::Pos2, egui::Color32)> {
    shapes
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Circle(c) if (c.radius - 4.5).abs() < 0.01 => Some((c.center, c.fill)),
            _ => None,
        })
        .collect()
}

fn settled_shapes(ctx: &egui::Context, a: &mut MailApp) -> Vec<egui::Shape> {
    for _ in 0..6 {
        frame(ctx, a, vec![]);
    }
    frame_shapes(ctx, a, vec![], size())
}

/// The list draws a dot for a conversation of two whose other person has a status, and its
/// accessible name says the word; a group, and a conversation of two with no status, have none.
#[test]
fn the_list_shows_a_dot_for_a_one_to_one_with_a_status() {
    let (mut a, dir, _) = talk_app("talk-presence-list");
    let away = status(StatusKind::Away, "", "", 0);
    rooms(
        &mut a,
        "sample",
        vec![
            pair("p1", "Bo Member", 400, Some(away)),
            pair("p2", "Cy Quiet", 300, None),
            TalkRoom { status: Some(status(StatusKind::Online, "", "", 0)), ..room("r1", "Agenda", 200) },
        ],
        vec![],
    );
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    for _ in 0..4 {
        frame(&ctx, &mut a, vec![]);
    }
    let named = labelled(&ctx, &mut a);
    let row = |who: &str| named.iter().find(|(l, _)| l.starts_with(who)).map(|(l, _)| l.clone()).unwrap_or_else(|| panic!("{who} in {named:?}"));
    assert!(row("Bo Member").contains("Away"), "the word of the presence: {}", row("Bo Member"));
    assert!(!row("Cy Quiet").contains("Away") && !row("Cy Quiet").contains("Offline"), "no status, no invented one: {}", row("Cy Quiet"));
    assert!(!row("Agenda").contains("Available"), "a group has no presence: {}", row("Agenda"));
    let warn = a.ui.tokens.warn;
    let dots = dots(&settled_shapes(&ctx, &mut a));
    assert_eq!(dots.iter().filter(|(_, c)| *c == warn).count(), 1, "one away dot: {dots:?}");
    assert_eq!(dots.len(), 1, "no other dot: {dots:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The bar of a conversation of two names the other person's status under their name, with the
/// message and its icon; a message past its time is gone and the word stays.
#[test]
fn the_bar_names_the_status_and_its_message() {
    let (mut a, dir, _) = talk_app("talk-presence-bar");
    let busy = status(StatusKind::Dnd, "\u{1F4C5}", "In a meeting", NOW + 3600);
    // The server still says a message whose time is past (the session's clock is the app's: NOW).
    let stale = status(StatusKind::Away, "\u{1F334}", "On holiday", NOW - 60);
    rooms(
        &mut a,
        "sample",
        vec![pair("p1", "Bo Member", 400, Some(busy)), pair("p2", "Cy Quiet", 300, Some(stale)), room("r1", "Agenda", 200)],
        vec![],
    );
    open(&mut a, "p1");
    let ctx = egui::Context::default();
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "Do not disturb").is_some(), "{shown:?}");
    assert!(rect_of(&shown, "\u{1F4C5} In a meeting").is_some(), "{shown:?}");
    let (word, message) = (rect_of(&shown, "Do not disturb").unwrap(), rect_of(&shown, "\u{1F4C5} In a meeting").unwrap());
    assert!((word.center().y - message.center().y).abs() < 6.0 && message.left() >= word.right(), "one line: {word:?} {message:?}");
    // A message past its time is gone and the word stays.
    open(&mut a, "p2");
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "Away").is_some() && rect_of(&shown, "\u{1F334} On holiday").is_none(), "{shown:?}");
    // A group has no status line.
    open(&mut a, "r1");
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "Do not disturb").is_none(), "{shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The participants' menu: a dot for each user with a status, a guest marked as one and with no
/// dot, a user of another server with the server, the messages beside the names.
#[test]
fn the_participants_menu_marks_guests() {
    let (mut a, dir, _) = talk_app("talk-presence-menu");
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 200)], vec![]);
    open(&mut a, "r1");
    let ctx = egui::Context::default();
    let shown = texts(&ctx, &mut a);
    assert!(!shown.iter().any(|(t, _)| t.starts_with("Participants")), "none said until their list has come: {shown:?}");
    people(
        &mut a,
        "r1",
        vec![
            member("bo", "Bo Member", Some(status(StatusKind::Online, "", "Back at two", 0))),
            member("cy", "Cy Quiet", None),
            TalkPerson { who: Sender::Guest { id: "g1".into(), name: "Visitor".into() }, status: None },
            TalkPerson { who: Sender::Federated { id: "f1".into(), name: "Remy".into(), server: "other.example".into() }, status: None },
        ],
    );
    let shown = texts(&ctx, &mut a);
    let at = text_at(&frame_shapes(&ctx, &mut a, vec![], size()), "Participants: 4").unwrap_or_else(|| panic!("the button in {shown:?}"));
    click_at(&ctx, &mut a, at, 1, size());
    let shapes = settled_shapes(&ctx, &mut a);
    let shown = texts_of(&shapes);
    for wanted in ["Bo Member", "Back at two", "Cy Quiet", "No status", "Visitor (guest)", "Remy (other.example)"] {
        assert!(rect_of(&shown, wanted).is_some(), "{wanted:?} in {shown:?}");
    }
    // The menu fades in: its colours aren't the tokens' yet, so the dots are counted, not coloured.
    assert_eq!(dots(&shapes).len(), 1, "one dot: Bo's, none for the guest, the stranger or Cy");
    let (bo, visitor) = (rect_of(&shown, "Bo Member").unwrap(), rect_of(&shown, "Visitor (guest)").unwrap());
    assert!(visitor.top() > bo.top(), "in the server's order: {bo:?} {visitor:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// More participants than are listed: the bar says how many there are, not how many are shown.
#[test]
fn a_crowd_is_counted_whole() {
    let (mut a, dir, _) = talk_app("talk-presence-crowd");
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 200)], vec![]);
    open(&mut a, "r1");
    let some: Vec<TalkPerson> = (0..100).map(|i| member(&format!("u{i}"), &format!("User {i}"), None)).collect();
    a.session.apply(talk_event(talk::Event::People { account: "sample".into(), room: "r1".into(), people: some, count: 150 }));
    let shown = texts(&egui::Context::default(), &mut a);
    assert!(rect_of(&shown, "Participants: 150").is_some(), "{shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The list, the bar and the menu painted, light and dark.
#[test]
fn talk_presence_light_dark() {
    let (mut a, dir, _) = talk_app("talk-presence-frame");
    let away = status(StatusKind::Away, "\u{1F334}", "On holiday", 0);
    let dnd = status(StatusKind::Dnd, "", "", 0);
    rooms(
        &mut a,
        "sample",
        vec![pair("p1", "Bo Member", 400, Some(away.clone())), pair("p2", "Cy Quiet", 300, Some(dnd)), room("r1", "Agenda", 200)],
        vec![],
    );
    open(&mut a, "p1");
    people(&mut a, "p1", vec![member("bo", "Bo Member", Some(away)), member("ana", "Ana", Some(status(StatusKind::Online, "", "", 0)))]);
    let ctx = egui::Context::default();
    let shown = texts(&ctx, &mut a);
    let at = text_at(&frame_shapes(&ctx, &mut a, vec![], size()), "Participants: 2").unwrap_or_else(|| panic!("the button in {shown:?}"));
    click_at(&ctx, &mut a, at, 1, size());
    let pictures_dir = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    let mut tex = Textures::default();
    for (dark, theme) in [(false, "light"), (true, "dark")] {
        a.ui.dark = Some(dark);
        for _ in 0..8 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
        }
        let png = pictures_dir.as_ref().map(|d| d.join(format!("talk-presence-{theme}.png")));
        let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, SIZE);
        let texts = texts_of(&shapes);
        for wanted in ["Bo Member", "Cy Quiet", "Away", "\u{1F334} On holiday"] {
            assert!(rect_of(&texts, wanted).is_some() || texts.iter().any(|(t, _)| t.contains(wanted)), "{theme}: {wanted:?} in {texts:?}");
        }
        assert!(dots(&shapes).len() >= 3, "{theme}: the rows' dots and the menu's: {:?}", dots(&shapes));
    }
    a.ui.dark = Some(false);
    let _ = std::fs::remove_dir_all(dir);
}
