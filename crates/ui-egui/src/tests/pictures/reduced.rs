// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Pictures shown smaller than they are, in pixels: an attachment's thumbnail (a picture, a PDF,
//! a video's frame), its preview in the reading pane and in its dialog, a PDF's pages, the picture
//! behind a box. Each is shrunk to about the pixels it covers, without grain.

use super::raster::{Screen, assert_smooth, fine, picture_of, pictures_in, scene};
use super::*;

/// Frames of the window at `scale` until all is drawn, then what the picture `w` by `h` points
/// shows, `inset` points in from its edges.
fn shown(a: &mut MailApp, scale: f32, (w, h): (f32, f32), inset: f32) -> image::RgbaImage {
    shown_as(a, scale, |out| picture_of(out, w, h), inset).0
}

/// The same of the picture `pick` finds, and how wide it is.
fn shown_as(a: &mut MailApp, scale: f32, pick: impl Fn(&egui::FullOutput) -> Rect, inset: f32) -> (image::RgbaImage, f32) {
    a.ui.dark = Some(false);
    let ctx = egui::Context::default();
    let mut screen = Screen::new(WINDOW, scale);
    for _ in 0..30 {
        screen.frame(&ctx, |ui| a.ui(ui));
    }
    let out = screen.frame(&ctx, |ui| a.ui(ui));
    let at = pick(&out);
    let pane = Rect::from_min_size(Pos2::ZERO, WINDOW);
    (screen.pixels(&ctx, out, at.shrink(inset).intersect(pane)), at.width())
}

/// The widest picture drawn.
fn widest(out: &egui::FullOutput) -> Rect {
    pictures_in(out).into_iter().max_by(|a, b| a.width().total_cmp(&b.width())).expect("a picture")
}

fn opened(name: &str, file: (String, &str, Vec<u8>)) -> (MailApp, std::path::PathBuf, MessageKey) {
    let (mut a, dir) = app(name);
    let key = with_files(&mut a, 950, vec![file]);
    a.run("list.open", json!({ "key": key.to_id() }));
    (a, dir, key)
}

/// A picture's thumbnail on its chip.
fn chip(png: Vec<u8>, scale: f32, at: (f32, f32)) -> image::RgbaImage {
    let (mut a, dir, _) = opened("reduced-chip", ("fine.png".into(), "image/png", png));
    let img = shown(&mut a, scale, at, 0.0);
    let _ = std::fs::remove_dir_all(dir);
    img
}

/// A picture previewed in the reading pane.
fn preview(png: Vec<u8>, scale: f32) -> image::RgbaImage {
    let (mut a, dir, key) = opened("reduced-preview", ("fine.png".into(), "image/png", png));
    a.ui.attachment_view = Some((key, 0));
    let (img, w) = shown_as(&mut a, scale, widest, 2.0);
    assert!(w > 300.0, "previewed as wide as the pane: {w}");
    let _ = std::fs::remove_dir_all(dir);
    img
}

/// A picture previewed in its dialog, 960 points wide at most and 560 high in this window.
fn dialog(png: Vec<u8>, scale: f32, (w, h): (f32, f32)) -> image::RgbaImage {
    let (mut a, dir, key) = opened("reduced-dialog", ("fine.png".into(), "image/png", png));
    a.ui.dialog = Some(crate::Dialog::PicturePreview { key, index: 0, name: "fine.png".into() });
    let img = shown(&mut a, scale, (w, h), 2.0);
    let _ = std::fs::remove_dir_all(dir);
    img
}

/// A picture behind a box of a message, 300 points wide: the part above its words.
fn behind(png: Vec<u8>, scale: f32) -> image::RgbaImage {
    let (mut a, dir) = app("reduced-behind");
    let inline = quatrelle_engine::mime::InlinePicture { cid: "bg@x".into(), name: "bg.png".into(), mime: "image/png".into(), data: png };
    let html = "<p>Before</p><table width=\"300\" cellpadding=\"0\" cellspacing=\"0\"><tr><td width=\"300\" background=\"cid:bg@x\" \
                style=\"padding:100px 10px 20px 10px;color:#808080\">Sale</td></tr></table><p>After</p>";
    let key = with_files_and_html(&mut a, 951, Vec::new(), Some(html.into()), vec![inline]);
    a.run("list.open", json!({ "key": key.to_id() }));
    let (img, w) = shown_as(&mut a, scale, |out| Rect::from_min_size(widest(out).min, vec2(widest(out).width(), 95.0)), 3.0);
    assert!((w - 300.0).abs() < 2.0, "as wide as its box: {w}");
    let _ = std::fs::remove_dir_all(dir);
    img
}

/// A PDF's page (600 by 300 points) of upright stripes `wide` points wide.
fn striped_pdf(wide: f32) -> Vec<u8> {
    let n = (300.0 / wide) as u32;
    let content: String = (0..n).map(|i| format!("{:.3} 0 {wide:.3} 300 re ", i as f32 * 2.0 * wide)).collect::<String>() + "f";
    let text = String::from_utf8(pdf(1)).unwrap();
    let was = "0 0 1 rg 10 10 40 30 re f";
    let text = text.replace(&format!("/Length {}", was.len()), &format!("/Length {}", content.len())).replace(was, &content);
    text.replace("[0 0 100 50]", "[0 0 600 300]").into_bytes()
}

fn pdf_chip(scale: f32) -> image::RgbaImage {
    // Two pixels a stripe as the page was drawn for its chip (260 across).
    let (mut a, dir, key) = opened("reduced-pdf-chip", ("fine.pdf".into(), "application/pdf", striped_pdf(600.0 / 130.0)));
    ask_for_files(&mut a, &key);
    let img = shown(&mut a, scale, (30.0, 15.0), 0.0);
    let _ = std::fs::remove_dir_all(dir);
    img
}

/// A picture attached is shrunk to its chip without grain.
#[test]
fn a_chips_picture_is_shrunk_without_grain() {
    for scale in [1.0, 1.25, 1.5, 2.0] {
        assert_smooth(&format!("a chip at {scale}"), &chip(fine(160, 160, 2), scale, (30.0, 30.0)));
    }
}

/// So is a PDF's first page.
#[test]
fn a_chips_pdf_is_shrunk_without_grain() {
    for scale in [1.0, 1.25, 1.5, 2.0] {
        assert_smooth(&format!("a PDF's chip at {scale}"), &pdf_chip(scale));
    }
}

/// A picture attached is previewed in the reading pane without grain.
#[test]
fn a_previewed_picture_is_shrunk_without_grain() {
    for scale in [1.0, 1.25, 1.5] {
        assert_smooth(&format!("a preview at {scale}"), &preview(fine(2048, 1024, if scale > 1.0 { 1 } else { 2 }), scale));
    }
}

/// And in its dialog.
#[test]
fn a_picture_in_its_dialog_is_shrunk_without_grain() {
    assert_smooth("a dialog", &dialog(fine(2048, 1024, 1), 1.0, (960.0, 480.0)));
}

/// A picture behind a box is shrunk without grain.
#[test]
fn a_picture_behind_a_box_is_shrunk_without_grain() {
    for scale in [1.0, 1.25, 1.5] {
        assert_smooth(&format!("behind a box at {scale}"), &behind(fine(900, 450, if scale < 1.5 { 2 } else { 1 }), scale));
    }
}

/// A PDF's page in the reading pane shows the very pixels it was drawn with, at any scale: drawn
/// bigger and shrunk to its place, its fine lines came and went in waves.
#[test]
fn a_pdfs_page_shows_its_own_pixels() {
    let file = striped_pdf(1.0);
    for scale in [1.0, 1.25, 1.5] {
        let (mut a, dir, key) = opened("reduced-pdf-page", ("fine.pdf".into(), "application/pdf", file.clone()));
        a.ui.attachment_view = Some((key, 0));
        let (img, w) = shown_as(&mut a, scale, widest, 0.0);
        assert!(w > 300.0, "as wide as the pane: {w}");
        let (px, data) = ((w * scale).round() as u32, std::sync::Arc::new(file.clone()));
        let (page, _) = crate::thumbs::pdf_page(&data, 0, crate::thumbs::Fit::Width(px), 8192, a.ui.fonts.clone()).unwrap();
        // (Inside its frame.)
        let inside = |x: u32, y: u32| x > 3 && y > 3 && x + 4 < px.min(img.width()) && y + 4 < img.height().min(page.size[1] as u32);
        let unlike = img.enumerate_pixels().filter(|(x, y, _)| inside(*x, *y)).filter(|(x, y, p)| {
            let own = page.pixels[*y as usize * page.size[0] + *x as usize];
            p.0[1].abs_diff(own.g()) > 3
        });
        let (unlike, all) = (unlike.count(), img.width() * img.height());
        eprintln!("a PDF's page {w} points wide at {scale}: {unlike} pixels of {all} aren't its own");
        assert_eq!(unlike, 0, "at {scale}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The lane's work held until the test does it.
struct Held(std::rc::Rc<std::cell::RefCell<Vec<crate::Work>>>);

impl crate::Services for Held {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    fn open_path(&mut self, _: &std::path::Path) -> Result<(), String> {
        Ok(())
    }
    fn background(&mut self, lane: crate::Lane, work: crate::Work) -> Result<(), crate::Work> {
        if lane == crate::Lane::Pictures {
            self.0.borrow_mut().push(work);
            return Ok(());
        }
        Err(work)
    }
    fn has_background(&self) -> bool {
        true
    }
}

/// A picture from the web is decoded on the pictures lane, never in the window; one that isn't a
/// picture keeps its place's words, and the next is shown.
#[test]
fn a_web_picture_is_decoded_on_the_pictures_lane() {
    let (mut a, dir) = app("reduced-web-lane");
    let work = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    a.services = Box::new(Held(work.clone()));
    let ctx = egui::Context::default();
    let (good, bad) = ("https://cdn.example.com/a.png", "https://cdn.example.com/b.png");
    let raw = format!(
        "From: Shop <news@example.com>\r\nSubject: Sale\r\nContent-Type: text/html\r\n\r\n<p>Sale</p><img src=\"{good}\"><p><img src=\"{bad}\" alt=\"a chair\"></p>"
    );
    let k = with_raw(&mut a, 952, raw.as_bytes());
    a.run("list.open", json!({ "key": k.to_id() }));
    a.run("message.showPictures", json!({}));
    a.session.apply(MailEvent::Fetched { url: good.into(), data: Some(png(210, 130)), error: None });
    a.session.apply(MailEvent::Fetched { url: bad.into(), data: Some(b"\x89PNG\r\n\x1a\nnot really".to_vec()), error: None });
    let mut screen = Screen::new(WINDOW, 1.0);
    let mut last = |a: &mut MailApp| {
        for _ in 0..4 {
            screen.frame(&ctx, |ui| a.ui(ui));
        }
        let out = screen.frame(&ctx, |ui| a.ui(ui));
        pictures_in(&out).into_iter().any(|r| (r.width() - 210.0).abs() < 1.0)
    };
    assert!(!last(&mut a), "not decoded in the window");
    assert!(!work.borrow().is_empty(), "handed to the lane");
    let held: Vec<crate::Work> = work.borrow_mut().drain(..).collect();
    held.into_iter().for_each(|w| (w.run)());
    assert!(last(&mut a), "shown once made");
    let _ = std::fs::remove_dir_all(dir);
}

/// Each of them with a scene, saved to look at (`QUATRELLE_REDUCED=out.png`): the chip enlarged
/// eight times, the others as they are.
#[test]
#[ignore = "writes a picture to look at"]
fn save_them_to_look_at() {
    let Some(path) = std::env::var_os("QUATRELLE_REDUCED") else { return };
    let chip = chip(scene(1600, 1200), 1.25, (30.0, 22.5));
    let chip = image::imageops::resize(&chip, chip.width() * 8, chip.height() * 8, image::imageops::FilterType::Nearest);
    let preview = preview(scene(3200, 1600), 1.0);
    super::raster::save_under_each_other(&[chip, behind(scene(1800, 900), 1.0), preview], std::path::Path::new(&path));
}
