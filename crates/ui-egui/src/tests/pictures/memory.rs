// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a message of 200 pictures takes: the bytes of the textures there are, at most and once it
//! has settled, its pictures inside it, attached to it or on the web.

use quatrelle_engine::mime::InlinePicture;

use super::*;

const MANY: usize = 200;

/// A photo of 1200 by 900 pixels: 4 MiB of texture whole.
fn photo() -> Vec<u8> {
    super::raster::png_from(1200, 900, |x, y| [(x / 5) as u8, (y / 4) as u8, ((x + y) / 9) as u8])
}

/// The bytes of the textures there are, fonts and icons aside (none of these is as big).
fn textures(ctx: &egui::Context) -> usize {
    ctx.tex_manager().read().allocated().filter(|(id, _)| **id != egui::TextureId::default()).map(|(_, m)| m.bytes_used()).sum()
}

/// The message shown, scrolled from its top to its end: the most bytes of textures in any frame,
/// and those once settled.
fn shown(a: &mut MailApp, what: &str) -> (usize, usize) {
    let ctx = egui::Context::default();
    let mut most = 0;
    let started = std::time::Instant::now();
    for i in 0..450 {
        let events = if i < 230 { Vec::new() } else { wheel(-60.0) };
        frame(&ctx, a, events);
        most = most.max(textures(&ctx));
    }
    let settled = textures(&ctx);
    eprintln!("{what}: {:.1} MiB at most, {:.1} MiB settled, {:.1?}", mib(most), mib(settled), started.elapsed());
    (most, settled)
}

fn wheel(by: f32) -> Vec<Event> {
    let at = egui::pos2(900.0, 500.0);
    let wheel = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, by),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Trackpad,
        modifiers: Default::default(),
    };
    vec![Event::PointerMoved(at), wheel]
}

fn mib(bytes: usize) -> f64 {
    bytes as f64 / f64::from(1 << 20)
}

/// Two hundred pictures in a message, whichever way they come, stay well within what's kept of
/// pictures at once: those near what's in sight, at the size they show at.
#[test]
fn a_message_of_two_hundred_pictures_stays_small() {
    let photo = photo();
    // (What follows a PNG's end isn't read: each is another file.)
    let file = |i: usize| photo.iter().copied().chain((i as u32).to_be_bytes()).collect::<Vec<u8>>();

    let (mut a, dir) = app("memory-attached");
    let k = with_files(&mut a, 9301, (0..MANY).map(|i| (format!("p{i}.png"), "image/png", file(i))).collect());
    a.run("list.open", json!({"key": k.to_id()}));
    let attached = shown(&mut a, "200 pictures attached");
    let _ = std::fs::remove_dir_all(dir);

    let (mut a, dir) = app("memory-inside");
    let inside =
        (0..MANY).map(|i| InlinePicture { cid: format!("p{i}@x"), name: format!("p{i}.png"), mime: "image/png".into(), data: file(i) }).collect();
    let html: String = (0..MANY).map(|i| format!("<p><img src=\"cid:p{i}@x\" width=\"400\"></p>")).collect();
    let k = with_files_and_html(&mut a, 9302, Vec::new(), Some(html), inside);
    a.run("list.open", json!({"key": k.to_id()}));
    let inside = shown(&mut a, "200 pictures inside it");
    let _ = std::fs::remove_dir_all(dir);

    let (mut a, dir) = app("memory-web");
    let urls: Vec<String> = (0..MANY).map(|i| format!("https://cdn.example.com/{i}.png")).collect();
    let imgs: String = urls.iter().map(|u| format!("<p><img src=\"{u}\" width=\"400\"></p>")).collect();
    let raw = format!("From: Shop <news@example.com>\r\nSubject: Sale\r\nContent-Type: text/html\r\n\r\n{imgs}");
    let k = with_raw(&mut a, 9303, raw.as_bytes());
    a.run("list.open", json!({"key": k.to_id()}));
    a.run("message.showPictures", json!({}));
    for (i, u) in urls.iter().enumerate() {
        a.session.apply(MailEvent::Fetched { url: u.clone(), data: Some(file(i)), error: None });
    }
    let web = shown(&mut a, "200 pictures on the web");
    let _ = std::fs::remove_dir_all(dir);

    let most = [attached.0, inside.0, web.0].into_iter().max().unwrap_or(0);
    assert!(most <= 110 << 20, "{:.1} MiB", mib(most));
}
