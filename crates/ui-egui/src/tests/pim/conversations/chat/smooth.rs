// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a conversation's pictures in pixels. A thumbnail, and the picture opened big, are
//! shrunk to the pixels they cover without grain; a person's photo fills its round on a screen at
//! three times, its edge smooth.

use super::*;
use crate::tests::pictures::raster::{Screen, assert_smooth, fine, picture_of, png_from, save_under_each_other, scene};

const WINDOW: egui::Vec2 = egui::vec2(1280.0, 800.0);

/// The window at `scale`, a few frames on.
pub(super) fn settle(ctx: &egui::Context, a: &mut MailApp, scale: f32) -> Screen {
    a.ui.dark = Some(false);
    let mut screen = Screen::new(WINDOW, scale);
    for _ in 0..8 {
        screen.frame(ctx, |ui| a.ui(ui));
    }
    screen
}

/// What the picture drawn `w` by `h` points shows once decoded, `inset` points in from its edges.
pub(super) fn drawn_at(ctx: &egui::Context, a: &mut MailApp, screen: &mut Screen, (w, h): (f32, f32), inset: f32) -> image::RgbaImage {
    let started = std::time::Instant::now();
    let mut quiet = 0;
    while quiet < 8 && started.elapsed() < std::time::Duration::from_secs(10) {
        screen.frame(ctx, |ui| a.ui(ui));
        quiet = if a.ui.teams_queue.pictures.busy() { 0 } else { quiet + 1 };
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let out = screen.frame(ctx, |ui| a.ui(ui));
    let at = picture_of(&out, w, h);
    screen.pixels(ctx, out, at.shrink(inset))
}

/// The chat with one picture come, `png`.
fn with_picture(name: &str, png: Vec<u8>, scale: f32) -> (MailApp, std::path::PathBuf, egui::Context, Screen, Picture) {
    let run = Run { hosted: Some("h1".into()), ..Default::default() };
    let m = said("m1", user("u-ana", "Ana Exemple"), NOW, para(vec![words("A picture"), run]));
    let (mut a, dir, _) = chat_app(name, group_row(), TEAMS_LINK, vec![m]);
    let ctx = egui::Context::default();
    let screen = settle(&ctx, &mut a, scale);
    let picture = Picture::Hosted { chat: CHAT.into(), message: "m1".into(), hosted: "h1".into() };
    a.session.teams_apply(teams::Event::Picture { picture: picture.clone(), bytes: png });
    (a, dir, ctx, screen, picture)
}

#[test]
fn a_thumbnail_is_shrunk_without_grain() {
    for scale in [1.0, 1.25, 1.5] {
        let (mut a, dir, ctx, mut screen, _) = with_picture("chat-smooth-thumb", fine(480, 360, 1), scale);
        assert_smooth(&format!("a thumbnail at {scale}"), &drawn_at(&ctx, &mut a, &mut screen, (240.0, 180.0), 3.0));
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn the_picture_opened_big_is_shrunk_without_grain() {
    for (scale, squares) in [(1.0, 1), (1.25, 1)] {
        let (mut a, dir, ctx, mut screen, picture) = with_picture("chat-smooth-whole", fine(1600, 1200, squares), scale);
        drawn_at(&ctx, &mut a, &mut screen, (240.0, 180.0), 0.0);
        a.ui.conversations.viewing = Some(picture);
        assert_smooth(&format!("opened big at {scale}"), &drawn_at(&ctx, &mut a, &mut screen, (746.7, 560.0), 3.0));
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A photo as big as the directory gives it stays big enough for a screen at three times: in the
/// list of conversations (a round of 108 of its pixels), lines of less than two of them are there.
#[test]
fn a_persons_photo_is_as_sharp_as_a_screen_at_three_times() {
    let lines = png_from(216, 216, |x, _| if (x / 3) % 2 == 0 { [255; 3] } else { [0; 3] });
    let rows = vec![one_to_one("19:p@thread.v2", "Paul Durand", "u-paul", NOW)];
    let (mut a, dir, _) = module_app("chat-smooth-photo", rows);
    let ctx = egui::Context::default();
    let mut screen = settle(&ctx, &mut a, 3.0);
    let picture = Picture::Photo { user: "u-paul".into() };
    a.run("teams.picture", json!({"kind": "photo", "user": "u-paul"}));
    a.session.teams_apply(teams::Event::Picture { picture, bytes: lines });
    let shown = drawn_at(&ctx, &mut a, &mut screen, (36.0, 36.0), 0.0);
    let y = shown.height() / 2;
    let row: Vec<f32> = (20..shown.width() - 20).map(|x| f32::from(shown.get_pixel(x, y).0[1])).collect();
    let mean = row.iter().sum::<f32>() / row.len() as f32;
    let spread = (row.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / row.len() as f32).sqrt();
    eprintln!("lines: mean {mean:.1}, spread {spread:.1}");
    assert!(spread > 75.0, "the lines are blurred away: spread {spread:.1}");
    // Its corners are the pane's, its middle the photo: a round.
    let corner = shown.get_pixel(0, 0).0;
    assert!(corner[1] > 200, "round: {corner:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A thumbnail and a picture opened big with a scene, saved to look at (`QUATRELLE_REDUCED_CHAT`).
#[test]
#[ignore = "writes a picture to look at"]
fn save_them_to_look_at() {
    let Some(path) = std::env::var_os("QUATRELLE_REDUCED_CHAT") else { return };
    let (mut a, dir, ctx, mut screen, picture) = with_picture("chat-smooth-look", scene(1600, 1200), 1.25);
    let thumb = drawn_at(&ctx, &mut a, &mut screen, (240.0, 180.0), 0.0);
    a.ui.conversations.viewing = Some(picture);
    let whole = drawn_at(&ctx, &mut a, &mut screen, (746.7, 560.0), 0.0);
    save_under_each_other(&[thumb, whole], std::path::Path::new(&path));
    let _ = std::fs::remove_dir_all(dir);
}
