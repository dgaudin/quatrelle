// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin

use super::*;

fn png(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_fn(w, h, |x, y| image::Rgba(f(x, y))).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

fn photo(data: &[u8]) -> Photo {
    Photo { media: "image/png".into(), base64: quatrelle_engine::model::vcard::base64_encode(data) }
}

/// One frame at `scale` that draws `draw`, then the pictures' work done here.
fn frame(ctx: &egui::Context, scale: f32, mut draw: impl FnMut(&mut Ui)) -> Vec<egui::Shape> {
    let mut input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 200.0))), ..Default::default() };
    input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(scale);
    let mut out = ctx.run_ui(input, |ui| draw(ui));
    out.textures_delta.clear();
    end_frame(ctx, &mut crate::NullServices(0));
    out.shapes.into_iter().map(|c| c.shape).collect()
}

/// At any scale and any place, a round picture's texture has the very pixels it covers, on whole
/// pixels of the screen: nothing is left for the graphics card to skip.
#[test]
fn a_round_picture_is_a_pixel_for_a_pixel() {
    let p = photo(&png(240, 200, |x, y| [x as u8, y as u8, 0, 255]));
    for scale in [1.0, 1.25, 1.5, 2.0] {
        for radius in [10.0, 12.0, 17.0, 22.0] {
            let ctx = egui::Context::default();
            let draw = |ui: &mut Ui| {
                if let Some(p) = person(ui, &p, Cut::Round, radius * 2.0) {
                    p.round(ui, Pos2::new(50.3, 61.7), radius);
                }
            };
            frame(&ctx, scale, draw);
            let shapes = frame(&ctx, scale, draw);
            let shown = shapes.iter().find_map(|s| match s {
                egui::Shape::Rect(r) if r.fill_texture_id() != egui::TextureId::default() => Some(r.clone()),
                _ => None,
            });
            let shown = shown.expect("drawn in the frame after it was asked for");
            let size = ctx.tex_manager().read().meta(shown.fill_texture_id()).unwrap().size;
            for (points, pixels) in [(shown.rect.width(), size[0]), (shown.rect.height(), size[1])] {
                assert!((points * scale - pixels as f32).abs() < 0.01, "{points} points at {scale}: {pixels} pixels");
            }
            for at in [shown.rect.min.x * scale, shown.rect.min.y * scale] {
                assert!((at - at.round()).abs() < 0.01, "on whole pixels at {scale}: {at}");
            }
            assert!(f32::from(shown.corner_radius.nw) >= shown.rect.width() / 2.0 - 0.01, "a whole round");
        }
    }
}

/// A picture that isn't square shows its middle square in a round, and keeps its shape whole.
#[test]
fn a_wide_picture_keeps_its_middle_or_its_shape() {
    let colour = |x: usize| if (25..75).contains(&x) { Color32::RED } else { Color32::BLUE };
    let image = ColorImage::new([100, 50], (0..5_000).map(|i| colour(i % 100)).collect());
    let round = shrunk(&image, Cut::Round, [20, 20]);
    assert_eq!(round.size, [20, 20]);
    assert!(round.pixels.iter().all(|p| *p == Color32::RED), "the middle alone");
    assert_eq!(whole_size(&image, [40, 40]), [40, 20]);
    assert_eq!(shrunk(&image, Cut::Whole, [40, 20]).size, [40, 20]);
    // One smaller than its round isn't enlarged here: the screen does it, smoothly.
    assert_eq!(shrunk(&image, Cut::Round, [88, 88]).size, [50, 50]);
}

/// What's see-through doesn't bleed its hidden colour, and no colour goes past its opacity.
#[test]
fn a_see_through_picture_keeps_clean_edges() {
    let img = ColorImage::from_rgba_unmultiplied(
        [64, 64],
        &(0..64 * 64).flat_map(|i| if i % 64 < 31 { [255, 0, 0, 0] } else { [0, 0, 255, 255] }).collect::<Vec<u8>>(),
    );
    for p in shrunk(&img, Cut::Whole, [15, 15]).pixels {
        let [r, g, b, a] = p.to_array();
        assert!(r == 0 && g == 0 && b <= a, "{p:?}");
    }
}

/// Kept by what they are: the same length and the same person, another picture is another; the
/// same picture is decoded once.
#[test]
fn pictures_are_kept_by_their_content() {
    let ctx = egui::Context::default();
    let mut a = png(40, 40, |_, _| [200, 0, 0, 255]);
    let mut b = png(40, 40, |_, _| [0, 0, 200, 255]);
    let len = a.len().max(b.len());
    a.resize(len, 0);
    b.resize(len, 0);
    let (a, b) = (photo(&a), photo(&b));
    let draw = |ui: &mut Ui| {
        for p in [&a, &b, &a] {
            person(ui, p, Cut::Round, 20.0);
        }
    };
    frame(&ctx, 1.0, draw);
    frame(&ctx, 1.0, draw);
    let shelf = shelf(&ctx);
    let shelf = lock(&shelf);
    let middles: Vec<Color32> = shelf
        .entries
        .iter()
        .map(|e| match &e.state {
            State::Person(p) => p.0.image.pixels[820],
            _ => panic!("made"),
        })
        .collect();
    assert_eq!(middles, [Color32::from_rgb(200, 0, 0), Color32::from_rgb(0, 0, 200)]);
}

/// Hostile pictures (not one, one saying a huge size, one past the bytes a photo may have) show
/// nothing, once, and don't stop the others.
#[test]
fn a_hostile_picture_shows_nothing() {
    let ctx = egui::Context::default();
    // A PNG's header saying 60,000 by 60,000 pixels.
    let mut huge = png(1, 1, |_, _| [0; 4]);
    huge[16..24].copy_from_slice(&[0, 0, 0xEA, 0x60, 0, 0, 0xEA, 0x60]);
    let bad = [photo(b"not a picture"), photo(&huge), Photo { media: String::new(), base64: "%%%".into() }];
    let too_long = Photo { media: String::new(), base64: "A".repeat(MAX_PHOTO * 2 + 1) };
    let good = photo(&png(40, 40, |_, _| [9, 9, 9, 255]));
    for _ in 0..6 {
        frame(&ctx, 1.0, |ui| {
            assert!(bad.iter().chain([&too_long]).all(|p| person(ui, p, Cut::Round, 20.0).is_none()));
            person(ui, &good, Cut::Round, 20.0);
        });
    }
    frame(&ctx, 1.0, |ui| assert!(person(ui, &good, Cut::Round, 20.0).is_some()));
    assert_eq!(lock(&shelf(&ctx)).entries.len(), 4, "the one too long isn't held");
}

/// Nothing is decoded in the window where there's a lane: only so many are with it at once, one
/// scrolled by before its turn isn't made, and past what's kept the least recently shown go.
#[test]
fn the_work_and_what_is_kept_are_bounded() {
    struct Held(Vec<Work>);
    impl Services for Held {
        fn clock(&self) -> (i64, i32) {
            (0, 0)
        }
        fn open_path(&mut self, _: &std::path::Path) -> Result<(), String> {
            Ok(())
        }
        fn background(&mut self, lane: Lane, work: Work) -> Result<(), Work> {
            assert_eq!(lane, Lane::Pictures);
            self.0.push(work);
            Ok(())
        }
    }
    let ctx = egui::Context::default();
    let people: Vec<Photo> = (0..OUT + 5).map(|i| photo(&png(40, 40, |_, _| [i as u8, 0, 0, 255]))).collect();
    let mut held = Held(Vec::new());
    let draw = |held: &mut Held, these: &[Photo]| {
        let mut n = 0;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            n = these.iter().filter(|p| person(ui, p, Cut::Round, 20.0).is_some()).count();
        });
        out.textures_delta.clear();
        end_frame(&ctx, held);
        n
    };
    assert_eq!(draw(&mut held, &people), 0);
    assert_eq!(held.0.len(), OUT, "so many at once");
    assert_eq!(draw(&mut held, &people), 0, "nothing made in the window");
    // The last ones scrolled by; the lane makes the others.
    assert_eq!(draw(&mut held, &people[..OUT]), 0);
    held.0.drain(..).for_each(|w| (w.run)());
    draw(&mut held, &people[..OUT]);
    assert_eq!(draw(&mut held, &people[..OUT]), OUT);
    assert!(held.0.is_empty(), "not asked for again, nor those scrolled by");
    let shelf = shelf(&ctx);
    let mut shelf = lock(&shelf);
    let (last, one) = (shelf.frame - 1, shelf.entries[0].bytes);
    shelf.entries[3].used = last - 1;
    shelf.entries[7].used = last - 2;
    shelf.let_go(last, one * (OUT - 1), ENTRIES);
    assert_eq!(shelf.entries.len(), OUT - 1);
    assert!(shelf.entries.iter().all(|e| e.used >= last - 1), "the least recently shown went");
    shelf.let_go(last, 0, 0);
    assert_eq!(shelf.entries.len(), OUT - 2, "those on screen stay");
}

/// A web picture's file is the session's while it holds it; once it's let go of there, what keeps
/// it here counts, once whatever the sizes that share it, and makes room as the rest does.
#[test]
fn a_web_pictures_file_counts_once_only_this_holds_it() {
    let entry = |look: u64, file: &Arc<Vec<u8>>, used: u64| Entry {
        look,
        source: Source::Web(file.clone()),
        want: Want::Fit(64),
        state: State::Failed,
        bytes: 10,
        used,
        asked: used,
    };
    let (one, two) = (Arc::new(vec![1; 1_000]), Arc::new(vec![2; 1_000]));
    let mut shelf = Shelf::default();
    shelf.entries.extend([entry(1, &one, 1), entry(1, &one, 2), entry(2, &two, 3)]);
    shelf.let_go(9, 100, ENTRIES);
    assert_eq!(shelf.entries.len(), 3, "the session holds both files");
    drop(one);
    shelf.let_go(9, 1_040, ENTRIES);
    assert_eq!(shelf.entries.len(), 3, "the first file, counted once");
    shelf.let_go(9, 500, ENTRIES);
    assert_eq!(shelf.entries.iter().map(|e| e.look).collect::<Vec<_>>(), [2], "it goes, with both its sizes");
    drop(two);
    shelf.let_go(9, 500, ENTRIES);
    assert!(shelf.entries.is_empty());
}

/// A picture of a message is shrunk only when it's shown much smaller than it is, to one of a few
/// sizes; a small drawing never is.
#[test]
fn a_messages_picture_is_reduced_to_a_few_sizes() {
    let ctx = egui::Context::default();
    assert_eq!(reduced(&ctx, [900, 450], vec2(900.0, 450.0)), None);
    assert_eq!(reduced(&ctx, [900, 450], vec2(640.0, 320.0)), None, "hardly smaller");
    assert_eq!(reduced(&ctx, [900, 450], vec2(100.0, 50.0)), Some(128));
    assert_eq!(reduced(&ctx, [900, 450], vec2(120.0, 60.0)), Some(128), "the same, a little wider");
    assert_eq!(reduced(&ctx, [900, 450], vec2(130.0, 65.0)), Some(192));
    assert_eq!(reduced(&ctx, [900, 450], vec2(20.0, 10.0)), Some(64));
    // Stretched: as many pixels as its longer reach needs.
    assert_eq!(reduced(&ctx, [900, 900], vec2(100.0, 500.0)), Some(512));
    assert_eq!(reduced(&ctx, [64, 64], vec2(16.0, 16.0)), None);
    assert_eq!(reduced(&ctx, [900, 450], vec2(f32::NAN, 0.0)), None);
}

/// A picture from the web, one carried with what's drawn and a conversation's are shrunk too:
/// whole first, which says how big it is, then about the pixels it covers, and the whole one is
/// let go; one that isn't a picture is said not to be.
#[test]
fn web_and_carried_pictures_are_shrunk() {
    let ctx = egui::Context::default();
    let web_png = Arc::new(png(400, 200, |x, _| [x as u8, 0, 0, 255]));
    let plain = png(300, 300, |_, y| [0, y as u8, 0, 255]);
    let file: Arc<[u8]> = plain.clone().into();
    let bad = Arc::new(b"no picture".to_vec());
    let at = |side: f32| move |own: egui::Vec2| Some(Place { at: own * (side / own.max_elem()), near: true });
    let size = |got: Got| match got {
        Got::Ready(t, own) => Some((t.size(), own)),
        _ => None,
    };
    let mut sizes = Vec::new();
    let mut failed = false;
    for i in 0..8 {
        frame(&ctx, 1.0, |_| {
            let bad = web(&ctx, &bad, 900, at(100.0));
            failed = matches!(bad, Got::Failed);
            let shown = [size(web(&ctx, &web_png, 900, at(100.0))), size(carried(&ctx, &plain, 900, at(50.0)))];
            if i > 1 {
                assert!(shown.iter().all(Option::is_some), "one size or another, always");
            }
            sizes = shown.into_iter().flatten().collect();
            sizes.extend(file_fit(&ctx, &file, 128).map(|t| (t.size(), vec2(300.0, 300.0))));
        });
    }
    assert!(failed);
    assert_eq!(sizes, [([128, 64], vec2(400.0, 200.0)), ([64, 64], vec2(300.0, 300.0)), ([128, 128], vec2(300.0, 300.0))]);
    let shelf = shelf(&ctx);
    let wants: Vec<Want> = lock(&shelf).entries.iter().filter(|e| matches!(e.state, State::Fit(..))).map(|e| e.want).collect();
    assert_eq!(wants.len(), 3, "the whole ones let go");
}

/// A message's picture far from what's in sight keeps its room only: its size is known, and it's
/// not made again once let go.
#[test]
fn a_picture_far_from_sight_is_not_made() {
    let ctx = egui::Context::default();
    let data = Arc::new(png(400, 200, |x, _| [x as u8, 0, 0, 255]));
    let mut last = None;
    let mut go = |near: bool, frames: usize| {
        for _ in 0..frames {
            frame(&ctx, 1.0, |_| last = Some(web(&ctx, &data, 900, |own| Some(Place { at: own / 4.0, near }))));
        }
        last.take()
    };
    assert!(matches!(go(true, 4), Some(Got::Ready(..))));
    // Let go for room, once it's far.
    go(false, 1);
    let shelf = shelf(&ctx);
    let now = lock(&shelf).frame;
    lock(&shelf).let_go(now, 0, 0);
    assert!(matches!(go(false, 3), Some(Got::Unseen(own)) if own == vec2(400.0, 200.0)));
    assert!(lock(&shelf).entries.is_empty(), "not made again");
    assert!(matches!(go(true, 4), Some(Got::Ready(..))), "made again once near");
}
