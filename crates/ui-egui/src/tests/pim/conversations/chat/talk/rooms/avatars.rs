// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the avatars of the conversations in the list: asked for the rows on screen only, drawn
//! once here, the drawing of the kind kept for what can't be shown, each image one texture.

use quatrelle_engine::model::pim::talk::AvatarLook;

use super::super::super::super::pictures::decoded;
use super::*;

/// Frames enough for what the list asks to have reached the worker.
fn drawn(ctx: &egui::Context, a: &mut MailApp) {
    for _ in 0..3 {
        frame(ctx, a, vec![]);
    }
}

/// The conversations whose avatar was asked for so far.
fn asked(jobs: &Shared<Job>) -> Vec<String> {
    let jobs = jobs.borrow();
    jobs.iter().filter_map(|j| if let Job::Talk { job: talk::Job::Avatar { room, .. } } = j { Some(room.clone()) } else { None }).collect()
}

fn hash(n: usize) -> String {
    format!("{n:064x}")
}

fn came(a: &mut MailApp, room: &str, look: AvatarLook, bytes: Vec<u8>) {
    let version = "v1".to_string();
    a.session.apply(talk_event(talk::Event::Avatar { account: "sample".into(), room: room.into(), version, look: Some(look), bytes }));
}

fn image(a: &mut MailApp, room: &str, n: usize, bytes: Vec<u8>) {
    came(a, room, AvatarLook::Image { hash: hash(n) }, bytes);
}

/// A PNG of `side` pixels, half of a color and half of another.
fn png(side: u32, one: [u8; 4], other: [u8; 4]) -> Vec<u8> {
    let img = image::RgbaImage::from_fn(side, side, |x, y| image::Rgba(if x + y < side { one } else { other }));
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(img).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    out
}

const BLUE: [u8; 4] = [40, 120, 200, 255];
const SAND: [u8; 4] = [230, 190, 120, 255];

fn size() -> egui::Vec2 {
    egui::vec2(SIZE.0 as f32, SIZE.1 as f32)
}

/// The round pictures of the rows: where each is, and its texture.
fn faces(ctx: &egui::Context, a: &mut MailApp) -> Vec<(egui::Rect, egui::TextureId)> {
    faces_of(ctx, a, 36.0)
}

/// The round pictures `side` points wide.
fn faces_of(ctx: &egui::Context, a: &mut MailApp, side: f32) -> Vec<(egui::Rect, egui::TextureId)> {
    frame_shapes(ctx, a, vec![], size())
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Rect(r) if (r.rect.width() - side).abs() < 1.0 && (r.rect.height() - side).abs() < 1.0 => {
                r.brush.as_ref().map(|b| (r.rect, b.fill_texture_id))
            }
            _ => None,
        })
        .collect()
}

fn pictured(token: &str, name: &str, at: i64) -> TalkRoom {
    TalkRoom { avatar: "v1".into(), custom_avatar: true, ..room(token, name, at) }
}

#[test]
fn a_row_on_screen_asks_for_its_avatar_once_and_shows_it() {
    let (mut a, dir, jobs) = capable("talk-avatar-rows");
    let ctx = egui::Context::default();
    drawn(&ctx, &mut a);
    assert_eq!(asked(&jobs), ["r1"], "once, and not for the one with the drawing of its kind");
    assert!(faces(&ctx, &mut a).is_empty());
    image(&mut a, "r1", 1, png(200, BLUE, SAND));
    decoded(&ctx, &mut a);
    assert_eq!(faces(&ctx, &mut a).len(), 1);
    assert_eq!(asked(&jobs), ["r1"]);
    let _ = std::fs::remove_dir_all(dir);
}

/// The same image in two conversations is one texture.
/// In a conversation of two, the small picture under the last message the other has read is the
/// list's: their photo, reduced to its own size.
#[test]
fn who_read_is_shown_by_the_same_picture() {
    let (mut a, dir, _) = capable("talk-avatar-read-by");
    let caps = NextcloudCaps { talk: true, chat: true, chat_read_status: true, avatars: true, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    let two = TalkRoom {
        kind: ChatKind::OneOnOne,
        last_common_read: 5,
        others_counted: Some(true),
        read_by_others: 5,
        ..pictured("r1", "Ana Exemple", 300)
    };
    rooms(&mut a, "sample", vec![two], vec![]);
    let own = Sender::User { id: "ana".into(), name: "Ana".into(), identity_type: None, tenant_id: None };
    messages(&mut a, "r1", vec![from("r1", 5, own, "On my way")]);
    let ctx = egui::Context::default();
    drawn(&ctx, &mut a);
    assert!(faces_of(&ctx, &mut a, 16.0).is_empty(), "initials until it is here");
    image(&mut a, "r1", 1, png(200, BLUE, SAND));
    decoded(&ctx, &mut a);
    let (row, under) = (faces(&ctx, &mut a), faces_of(&ctx, &mut a, 16.0));
    assert_eq!((row.len(), under.len()), (1, 1));
    assert!(under[0].0.left() > row[0].0.right() && under[0].1 != egui::TextureId::default(), "in the conversation: {under:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_same_image_twice_is_one_texture() {
    let (mut a, dir, _) = capable("talk-avatar-same");
    rooms(&mut a, "sample", vec![pictured("r1", "Agenda", 300), pictured("r2", "Budget", 200), pictured("r3", "Crew", 100)], vec![]);
    let ctx = egui::Context::default();
    drawn(&ctx, &mut a);
    let same = png(64, BLUE, SAND);
    image(&mut a, "r1", 1, same.clone());
    decoded(&ctx, &mut a);
    let before = faces(&ctx, &mut a);
    image(&mut a, "r2", 1, same);
    image(&mut a, "r3", 2, png(64, SAND, BLUE));
    decoded(&ctx, &mut a);
    let shown = faces(&ctx, &mut a);
    let [first, second, third] = shown[..] else { panic!("{shown:?}") };
    assert!(first.1 == second.1 && first.1 != third.1, "{shown:?}");
    assert_eq!(before.first().map(|b| b.1), Some(first.1), "decoded once: the texture there was");
    let _ = std::fs::remove_dir_all(dir);
}

/// What can't be shown keeps the drawing of its kind, and isn't asked for at every frame.
#[test]
fn what_cannot_be_shown_keeps_the_drawing_of_its_kind() {
    let (mut a, dir, jobs) = capable("talk-avatar-bad");
    let ctx = egui::Context::default();
    drawn(&ctx, &mut a);
    let mut cut = png(64, BLUE, SAND);
    cut.truncate(60);
    // Forty thousand on a side, says its header.
    let mut huge = png(8, BLUE, SAND);
    huge[16..24].copy_from_slice(&[0, 0, 0x9C, 0x40, 0, 0, 0x9C, 0x40]);
    for (n, bytes) in [cut, huge, b"<svg/>".to_vec()].into_iter().enumerate() {
        image(&mut a, "r1", n, bytes);
        decoded(&ctx, &mut a);
        assert!(faces(&ctx, &mut a).is_empty(), "{n}");
    }
    came(&mut a, "r1", AvatarLook::Emoji { emoji: "\u{2714}".into() }, vec![]);
    let seen = texts(&ctx, &mut a);
    assert!(rect_of(&seen, "\u{2714}").is_none(), "a letter to the emoji font: {seen:?}");
    came(&mut a, "r1", AvatarLook::Emoji { emoji: "\u{1F3D7}\u{FE0F}".into() }, vec![]);
    let seen = texts(&ctx, &mut a);
    assert!(rect_of(&seen, "\u{1F3D7}\u{FE0F}").is_some(), "{seen:?}");
    assert_eq!(asked(&jobs), ["r1"]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Five hundred conversations: only those on screen are asked for, a few at a time, and only
/// theirs are decoded.
#[test]
fn of_five_hundred_only_those_on_screen_are_asked_for() {
    let (mut a, dir, jobs) = capable("talk-avatar-many");
    rooms(&mut a, "sample", (0..500).map(|i| pictured(&format!("t{i}"), &format!("Room {i}"), 10_000 - i)).collect(), vec![]);
    let ctx = egui::Context::default();
    let mut answered = 0;
    for _ in 0..200 {
        drawn(&ctx, &mut a);
        let now = asked(&jobs);
        assert!(now.len() - answered <= 16, "at once: {}", now.len() - answered);
        if now.len() == answered {
            break;
        }
        for room in &now[answered..] {
            let n = room[1..].parse().unwrap();
            image(&mut a, room, n, png(16, BLUE, SAND));
        }
        answered = now.len();
    }
    decoded(&ctx, &mut a);
    let on_screen = SIZE.1 / 60 + 2;
    assert!(answered > 3 && answered <= on_screen, "{answered} asked, {on_screen} rows at most");
    assert!(faces(&ctx, &mut a).len() > 3);
    let _ = std::fs::remove_dir_all(dir);
}

/// Past what is kept, the images least recently shown are let go, and asked for again when their
/// rows are back on screen.
#[test]
fn an_avatar_let_go_for_room_is_asked_for_again() {
    let (mut a, dir, jobs) = capable("talk-avatar-let-go");
    rooms(&mut a, "sample", (0..500).map(|i| pictured(&format!("t{i}"), &format!("Room {i}"), 10_000 - i)).collect(), vec![]);
    let ctx = egui::Context::default();
    drawn(&ctx, &mut a);
    let big = png(128, BLUE, SAND);
    // The last row, seen once and gone from the screen; then as many as fill the room.
    for i in (0..500).rev() {
        image(&mut a, &format!("t{i}"), i, big.clone());
        if i % 25 == 0 {
            decoded(&ctx, &mut a);
        }
    }
    decoded(&ctx, &mut a);
    drawn(&ctx, &mut a);
    assert!(a.session.talk_wants_avatar(&row_id("sample", "t499")), "let go");
    assert!(a.ui.teams_queue.pictures.avatar(&hash(499)).is_none() && a.ui.teams_queue.pictures.avatar(&hash(0)).is_some());
    assert!(asked(&jobs).iter().all(|t| t[1..].parse::<usize>().unwrap() < 100), "none off screen is asked for");
    let _ = std::fs::remove_dir_all(dir);
}

/// Another Teams account signed in takes nothing of Talk's avatars away.
#[test]
fn the_avatars_are_not_the_teams_accounts() {
    let (mut a, dir, _) = capable("talk-avatar-teams");
    let ctx = egui::Context::default();
    drawn(&ctx, &mut a);
    image(&mut a, "r1", 1, png(64, BLUE, SAND));
    a.ui.teams_queue.pictures.take(&mut a.session);
    // While it waits to be decoded, then once it is.
    for other in ["someone-else", "a-third"] {
        a.session.prefs.teams.object_id = other.into();
        decoded(&ctx, &mut a);
        assert_eq!(faces(&ctx, &mut a).len(), 1, "{other}");
    }
    assert_eq!(a.session.talk_chats.avatar(&r1()), Some(&AvatarLook::Image { hash: hash(1) }));
    let _ = std::fs::remove_dir_all(dir);
}

/// The list painted, light, dark and mirrored: an image, one with see-through parts, an emoji, and
/// the drawings of the kinds.
#[test]
fn talk_avatars_light_dark() {
    let (mut a, dir, _) = capable("talk-avatar-frame");
    let two = |token: &str, name: &str, at: i64| TalkRoom { kind: ChatKind::OneOnOne, avatar: "v1".into(), ..room(token, name, at) };
    rooms(
        &mut a,
        "sample",
        vec![
            pictured("r1", "Chantier Nord", 600),
            two("p1", "Ana Exemple", 500),
            pictured("r2", "Travaux", 400),
            two("p2", "Bruno Exemple", 300),
            room("r3", "Budget", 200),
            pictured("r4", "Logo", 100),
        ],
        vec![],
    );
    image(&mut a, "r1", 1, png(256, BLUE, SAND));
    image(&mut a, "p1", 2, png(128, [120, 160, 110, 255], [70, 90, 80, 255]));
    came(&mut a, "r2", AvatarLook::Emoji { emoji: "\u{1F3D7}\u{FE0F}".into() }, vec![]);
    image(&mut a, "r4", 3, png(128, [200, 60, 60, 255], [0, 0, 0, 0]));
    let ctx = egui::Context::default();
    decoded(&ctx, &mut a);
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    let mut tex = Textures::default();
    for (dark, theme, language) in [(false, "light", "en"), (true, "dark", "en"), (false, "arabic", "ar")] {
        a.ui.dark = Some(dark);
        a.ui.language = language.into();
        for _ in 0..8 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
        }
        let png = pictures.as_ref().map(|d| d.join(format!("talk-avatars-{theme}.png")));
        let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, SIZE);
        assert!(rect_of(&texts_of(&shapes), "\u{1F3D7}\u{FE0F}").is_some(), "{theme}");
        let shown = faces(&ctx, &mut a);
        assert_eq!(shown.len(), 3, "{theme}");
        // The list stands on the side the language starts from.
        let half = SIZE.0 as f32 / 2.0;
        assert!(shown.iter().all(|(at, _)| (at.center().x > half) == (language == "ar")), "{theme}: {shown:?}");
    }
    a.ui.dark = Some(false);
    a.ui.language = "en".into();
    crate::i18n::set_current(crate::i18n::Lang::EN);
    let _ = std::fs::remove_dir_all(dir);
}
