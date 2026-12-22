// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! People's pictures, in pixels: shrunk smoothly to the size they're shown at, whatever the
//! screen's scale, their round edge drawn on the screen rather than cut in the picture.

use super::raster::Screen;
use super::*;

/// The side of the picture in a message's header, in points.
const HEADER: f32 = 44.0;

fn png_from(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_fn(w, h, |x, y| image::Rgb(f(x, y))).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// The app with Zoe's message open and `photo` as the picture her directory keeps.
fn reading_zoe(name: &str, photo: Vec<u8>) -> (MailApp, std::path::PathBuf) {
    let (mut a, dir) = app(name);
    a.session.apply(MailEvent::Photo { email: "zoe@studio.example".into(), contact: None, media: "image/png".into(), data: photo, error: None });
    let from_zoe = a.session.list.iter().find(|m| m.from.email == "zoe@studio.example").map(|m| m.key.to_id()).expect("one from Zoe");
    a.run("list.open", json!({ "key": from_zoe }));
    (a, dir)
}

/// Where a picture about `side` points across is drawn in what a frame drew (not text).
fn picture_at(out: &egui::FullOutput, side: f32) -> Option<Rect> {
    fn walk(s: &Shape, side: f32, at: &mut Option<Rect>) {
        let (r, tex) = match s {
            Shape::Vec(v) => return v.iter().for_each(|s| walk(s, side, at)),
            Shape::Mesh(m) => (m.calc_bounds(), m.texture_id),
            Shape::Rect(r) => (r.rect, r.fill_texture_id()),
            _ => return,
        };
        if tex != egui::TextureId::default() && (r.width() - side).abs() < 1.0 && (r.height() - side).abs() < 1.0 {
            *at = Some(r);
        }
    }
    let mut at = None;
    out.shapes.iter().for_each(|c| walk(&c.shape, side, &mut at));
    at
}

/// The header's picture as the screen shows it at `scale`, four pixels of the page around it.
fn header(name: &str, photo: Vec<u8>, scale: f32) -> image::RgbaImage {
    let (mut a, dir) = reading_zoe(name, photo);
    a.ui.dark = Some(false);
    let ctx = egui::Context::default();
    let mut screen = Screen::new(WINDOW, scale);
    for _ in 0..12 {
        screen.frame(&ctx, |ui| a.ui(ui));
    }
    let out = screen.frame(&ctx, |ui| a.ui(ui));
    let at = picture_at(&out, HEADER).expect("the picture in the header");
    let shown = screen.pixels(&ctx, out, at.expand(4.0 / scale));
    let _ = std::fs::remove_dir_all(dir);
    shown
}

fn grey(img: &image::RgbaImage, x: u32, y: u32) -> f32 {
    f32::from(img.get_pixel(x, y).0[1])
}

/// The edge of the round is smooth on the screen: each pixel along it is as dark as the part of
/// it a true disc covers, with no steps (a black picture on the pane's plain ground).
#[test]
fn a_headers_picture_has_a_smooth_round_edge() {
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let shown = header("portrait-edge", png_from(240, 240, |_, _| [0, 0, 0]), scale);
        let ground = grey(&shown, 0, 0);
        assert!(ground > 200.0, "the pane is light: {ground}");
        let (c, r) = (shown.width() as f32 / 2.0, HEADER * scale / 2.0);
        let (mut worst, mut sum, mut n) = (0.0f32, 0.0f32, 0u32);
        for (x, y, px) in shown.enumerate_pixels() {
            let far = ((x as f32 + 0.5 - c).powi(2) + (y as f32 + 0.5 - c).powi(2)).sqrt();
            if (far - r).abs() > 1.5 {
                continue;
            }
            let within = |k: u32| {
                let (dx, dy) = ((k % 8) as f32 / 8.0 + 1.0 / 16.0, (k / 8) as f32 / 8.0 + 1.0 / 16.0);
                (x as f32 + dx - c).powi(2) + (y as f32 + dy - c).powi(2) <= r * r
            };
            let covered = (0..64).filter(|k| within(*k)).count() as f32 / 64.0;
            let off = (1.0 - f32::from(px.0[1]) / ground - covered).abs();
            worst = worst.max(off);
            sum += off * off;
            n += 1;
        }
        let rms = (sum / n as f32).sqrt();
        eprintln!("edge at {scale}: worst {worst:.3}, rms {rms:.3}");
        assert!(rms < 0.09 && worst < 0.3, "steps along the edge at {scale}: worst {worst:.3}, rms {rms:.3}");
    }
}

/// A picture of fine detail (squares of two or three pixels) shrunk to the header is the even grey it is
/// from afar, not the grain of the few pixels read.
#[test]
fn a_headers_picture_is_shrunk_without_grain() {
    // Squares too fine for the screen to show at each scale (under a pixel and a half for two).
    for (scale, squares) in [(1.0, 3), (2.0, 2)] {
        let fine = png_from(240, 240, |x, y| if (x / squares + y / squares) % 2 == 0 { [255; 3] } else { [0; 3] });
        let shown = header("portrait-grain", fine, scale);
        let c = shown.width() as f32 / 2.0;
        let inner: Vec<f32> = shown
            .enumerate_pixels()
            .filter(|(x, y, _)| (*x as f32 + 0.5 - c).hypot(*y as f32 + 0.5 - c) < HEADER * scale / 2.0 - 3.0)
            .map(|(_, _, p)| f32::from(p.0[1]))
            .collect();
        let mean = inner.iter().sum::<f32>() / inner.len() as f32;
        let spread = (inner.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / inner.len() as f32).sqrt();
        eprintln!("grain at {scale}: mean {mean:.1}, spread {spread:.1}");
        assert!((mean - 127.5).abs() < 12.0 && spread < 16.0, "grain at {scale}: mean {mean:.1}, spread {spread:.1}");
    }
}

/// A picture smaller than its round (48 pixels in 88) is enlarged smoothly, not in squares.
#[test]
fn a_small_picture_is_enlarged_smoothly() {
    let ramp = png_from(48, 48, |x, _| [(x * 5) as u8; 3]);
    let shown = header("portrait-small", ramp, 2.0);
    let y = shown.height() / 2;
    let row: Vec<f32> = (10..shown.width() - 10).map(|x| grey(&shown, x, y)).collect();
    let most = row.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    eprintln!("steps of at most {most}");
    assert!(most <= 4.0, "steps of {most} where the picture goes up 2.7 a pixel: {row:?}");
}

/// The header with the sample's picture saved for someone to look at (`QUATRELLE_PORTRAIT=out.png`):
/// at the scales 1, 1.25, 1.5 and 2, one under the other, then the picture alone four times as big.
#[test]
#[ignore = "writes a picture to look at"]
fn save_the_header_to_look_at() {
    let Some(path) = std::env::var_os("QUATRELLE_PORTRAIT") else { return };
    let mut strips = Vec::new();
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let (mut a, dir) = reading_zoe("portrait-look", quatrelle_engine::sample::sample_photo_png());
        a.ui.dark = Some(false);
        let ctx = egui::Context::default();
        let mut screen = Screen::new(WINDOW, scale);
        for _ in 0..12 {
            screen.frame(&ctx, |ui| a.ui(ui));
        }
        let out = screen.frame(&ctx, |ui| a.ui(ui));
        let at = picture_at(&out, HEADER).expect("the picture in the header");
        let of = Rect::from_min_size(at.min - vec2(12.0, 12.0), vec2(360.0, 68.0));
        let strip = screen.pixels(&ctx, out, of);
        let side = (68.0 * scale) as u32;
        let near = image::imageops::crop_imm(&strip, 0, 0, side, side).to_image();
        strips.push(strip);
        strips.push(image::imageops::resize(&near, side * 4, side * 4, image::imageops::FilterType::Nearest));
        let _ = std::fs::remove_dir_all(dir);
    }
    let (w, h) = (strips.iter().map(|s| s.width()).max().unwrap(), strips.iter().map(|s| s.height()).sum());
    let mut all = image::RgbaImage::from_pixel(w, h, image::Rgba([255; 4]));
    let mut y = 0i64;
    for s in &strips {
        image::imageops::replace(&mut all, s, 0, y);
        y += i64::from(s.height());
    }
    all.save_with_format(path, image::ImageFormat::Png).unwrap();
}

/// A picture inside a message shown much smaller than it is (800 pixels in 100) is shrunk without
/// grain too.
#[test]
fn a_messages_picture_is_shrunk_without_grain() {
    let (mut a, dir) = app("picture-grain");
    a.ui.dark = Some(false);
    let fine = png_from(800, 800, |x, y| if (x / 5 + y / 5) % 2 == 0 { [255; 3] } else { [0; 3] });
    let inline = quatrelle_engine::mime::InlinePicture { cid: "fine@x".into(), name: "fine.png".into(), mime: "image/png".into(), data: fine };
    let html = "<p>Here:</p><img src=\"cid:fine@x\" width=\"100\">".to_string();
    let key = with_files_and_html(&mut a, 900, Vec::new(), Some(html), vec![inline]);
    a.run("list.open", json!({ "key": key.to_id() }));
    let ctx = egui::Context::default();
    let mut screen = Screen::new(WINDOW, 1.0);
    for _ in 0..20 {
        screen.frame(&ctx, |ui| a.ui(ui));
    }
    let out = screen.frame(&ctx, |ui| a.ui(ui));
    let at = picture_at(&out, 100.0).expect("the picture in the message");
    let shown = screen.pixels(&ctx, out, at.shrink(3.0));
    let all: Vec<f32> = shown.pixels().map(|p| f32::from(p.0[1])).collect();
    let mean = all.iter().sum::<f32>() / all.len() as f32;
    let spread = (all.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / all.len() as f32).sqrt();
    eprintln!("a message's picture: mean {mean:.1}, spread {spread:.1}");
    assert!((mean - 127.5).abs() < 12.0 && spread < 16.0, "grain: mean {mean:.1}, spread {spread:.1}");
    let _ = std::fs::remove_dir_all(dir);
}
