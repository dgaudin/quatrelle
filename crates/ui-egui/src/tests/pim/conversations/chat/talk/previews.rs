// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the previews of images shared in Talk. An image of the user's own server whose preview
//! the server has is asked for when its message is on screen (and only then), drawn in its card's place
//! in the room its shape held; a click on it is "Open", its name and what else can be done with it come under
//! the pointer.
//! A reply that quotes such an image shows it small beside the name. Without a preview, or when it
//! can't be had, the card alone is shown, with no word of error.

use quatrelle_engine::model::pim::talk::PreviewAnswer;
use quatrelle_engine::model::pim::teams::{Picture, Quote, QuotedImage, SharedPreview};

use super::super::super::pictures::{decoded, png};
use super::*;

fn image(id: &str, name: &str, shape: Option<(u32, u32)>) -> Attachment {
    Attachment::Shared {
        id: id.into(),
        name: name.into(),
        path: Some(format!("/Talk/{name}")),
        link: None,
        size: Some(2048),
        mime: Some("image/png".into()),
        preview: shape.map(|(width, height)| SharedPreview { width, height }),
        audio: false,
        voice: false,
        no_save: false,
    }
}

/// The Talk app with `r1` open and these files in message 5.
fn app_with(name: &str, files: Vec<Attachment>) -> (MailApp, std::path::PathBuf, Shared<Job>) {
    let (a, dir, jobs, _) = files_app(name, files);
    (a, dir, jobs)
}

/// The previews asked so far: the files.
fn asked(jobs: &Shared<Job>) -> Vec<String> {
    jobs.borrow()
        .iter()
        .filter_map(|j| match j {
            Job::Talk { job: talk::Job::Preview { file, .. } } => Some(file.clone()),
            _ => None,
        })
        .collect()
}

/// The images drawn: the rectangles painted with a texture, wider than an icon.
fn drawn(ctx: &egui::Context, a: &mut MailApp) -> Vec<egui::Rect> {
    for _ in 0..3 {
        frame(ctx, a, vec![]);
    }
    let shapes = frame_shapes(ctx, a, vec![], egui::vec2(SIZE.0 as f32, SIZE.1 as f32));
    shapes
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Rect(r) if r.brush.is_some() && r.rect.width() > 30.0 => Some(r.rect),
            _ => None,
        })
        .collect()
}

fn arrives(ctx: &egui::Context, a: &mut MailApp, file: &str, answer: PreviewAnswer) {
    a.session.apply(talk_event(talk::Event::Preview { account: "sample".into(), room: "r1".into(), file: file.into(), answer }));
    decoded(ctx, a);
}

fn bytes(w: u32, h: u32) -> PreviewAnswer {
    PreviewAnswer::Bytes { bytes: png(w, h) }
}

/// The frames that make the list ask for what it shows.
fn looked_at(ctx: &egui::Context, a: &mut MailApp) -> Vec<(String, egui::Rect)> {
    texts(ctx, a)
}

/// The message under the image's, to see whether the list moved.
const AFTER: &str = "the one after";

#[test]
fn an_image_on_screen_is_asked_once_and_drawn_in_its_cards_place_in_the_room_its_shape_held() {
    let (mut a, dir, jobs) =
        app_with("talk-preview-shown", vec![image("42", "cat.png", Some((480, 360))), shared("9", AFTER, Some("/Talk/x"), None)]);
    let ctx = egui::Context::default();
    let before = looked_at(&ctx, &mut a);
    let held_top = rect_of(&before, AFTER).unwrap().top();
    assert_eq!(asked(&jobs), ["42"], "asked once, though several frames went by");
    assert!(drawn(&ctx, &mut a).is_empty(), "nothing drawn before it comes");
    // It comes: a thumbnail at the shape's proportions, and what is under it has not moved.
    arrives(&ctx, &mut a, "42", bytes(480, 360));
    let images = drawn(&ctx, &mut a);
    let [thumb] = images[..] else { panic!("{images:?}") };
    assert!((thumb.width() - 320.0).abs() < 1.5 && (thumb.height() - 240.0).abs() < 1.5, "{thumb:?}");
    let shown = looked_at(&ctx, &mut a);
    let next = rect_of(&shown, AFTER).unwrap();
    assert!(thumb.bottom() <= next.top() && (next.top() - held_top).abs() < 1.0, "the list didn't jump: {held_top} then {next:?}");
    // No card: its name isn't written, and there is one "Open" (the other file's).
    assert!(rect_of(&shown, "cat.png").is_none(), "{shown:?}");
    assert_eq!(shown.iter().filter(|(t, _)| t == "Open").count(), 1, "{shown:?}");
    assert_eq!(asked(&jobs), ["42"], "not asked again");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn without_a_shape_a_fixed_place_is_held_and_the_image_takes_its_own() {
    let (mut a, dir, jobs) = app_with("talk-preview-noshape", vec![image("42", "cat.png", Some((0, 0)))]);
    let ctx = egui::Context::default();
    looked_at(&ctx, &mut a);
    assert_eq!(asked(&jobs), ["42"]);
    arrives(&ctx, &mut a, "42", bytes(100, 50));
    let images = drawn(&ctx, &mut a);
    let [thumb] = images[..] else { panic!("{images:?}") };
    assert!((thumb.width() - 100.0).abs() < 1.5 && (thumb.height() - 50.0).abs() < 1.5, "{thumb:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_click_on_the_image_is_open() {
    let (mut a, dir, jobs) = app_with("talk-preview-click", vec![image("42", "cat.png", Some((480, 360)))]);
    let ctx = egui::Context::default();
    looked_at(&ctx, &mut a);
    arrives(&ctx, &mut a, "42", bytes(480, 360));
    let images = drawn(&ctx, &mut a);
    let [thumb] = images[..] else { panic!("{images:?}") };
    jobs.borrow_mut().clear();
    click_at(&ctx, &mut a, thumb.center(), 1, egui::vec2(SIZE.0 as f32, SIZE.1 as f32));
    let opened = jobs
        .borrow()
        .iter()
        .any(|j| matches!(j, Job::Talk { job: talk::Job::Download { room, path, to: None, .. } } if room == "r1" && path == "/Talk/cat.png"));
    assert!(opened, "{:?}", jobs.borrow());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_file_without_a_preview_is_a_card_alone_and_asks_nothing() {
    let (mut a, dir, jobs) = app_with("talk-preview-none", vec![image("42", "cat.png", None)]);
    let ctx = egui::Context::default();
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "cat.png").is_some() && rect_of(&shown, "Open").is_some());
    assert!(asked(&jobs).is_empty(), "no request for a file the server has no preview of");
    assert!(drawn(&ctx, &mut a).is_empty());
    // No place is held for it either: the card is where a document's card is.
    let top = rect_of(&shown, "cat.png").unwrap().top();
    let (mut b, dir2, _) = app_with("talk-preview-none-doc", vec![shared("9", "cat.pdf", Some("/Talk/cat.pdf"), None)]);
    assert_eq!(rect_of(&texts(&ctx, &mut b), "cat.pdf").unwrap().top(), top);
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(dir2);
}

#[test]
fn a_preview_that_cant_be_had_leaves_the_card_alone_with_no_word_of_error() {
    let (mut a, dir, jobs) = app_with("talk-preview-refused", vec![image("42", "cat.png", Some((480, 360)))]);
    let ctx = egui::Context::default();
    assert!(rect_of(&looked_at(&ctx, &mut a), "cat.png").is_none(), "its place is held");
    arrives(&ctx, &mut a, "42", PreviewAnswer::Refused);
    let shown = texts(&ctx, &mut a);
    assert!(drawn(&ctx, &mut a).is_empty());
    assert!(rect_of(&shown, "cat.png").is_some(), "its card is back: {shown:?}");
    for said in ["Picture not available", "This picture can't be shown.", "Picture"] {
        assert!(rect_of(&shown, said).is_none(), "{said:?} in {shown:?}");
    }
    assert!(rect_of(&shown, "Open").is_some());
    assert_eq!(asked(&jobs), ["42"], "not asked again");
    // An image that can't be decoded is the same: the card alone.
    let (mut a, dir2, jobs) = app_with("talk-preview-undecodable", vec![image("43", "dog.png", Some((480, 360)))]);
    looked_at(&ctx, &mut a);
    arrives(&ctx, &mut a, "43", PreviewAnswer::Bytes { bytes: b"\x89PNG\r\n\x1a\nnot really".to_vec() });
    let shown = texts(&ctx, &mut a);
    assert!(drawn(&ctx, &mut a).is_empty());
    assert!(rect_of(&shown, "This picture can't be shown.").is_none() && rect_of(&shown, "dog.png").is_some(), "{shown:?}");
    assert_eq!(asked(&jobs), ["43"]);
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(dir2);
}

#[test]
fn only_the_messages_on_screen_ask_for_their_previews() {
    let (mut a, dir, jobs, _) = files_app("talk-preview-screen", vec![]);
    let bob = Sender::User { id: "bob".into(), name: "Bob".into(), identity_type: None, tenant_id: None };
    let many: Vec<ChatMessage> = (1..=40)
        .map(|i| ChatMessage {
            attachments: vec![image(&format!("{}", 100 + i), &format!("pic{i}.png"), Some((480, 360)))],
            ..from("r1", i, bob.clone(), "look")
        })
        .collect();
    messages(&mut a, "r1", many);
    let ctx = egui::Context::default();
    let _ = texts(&ctx, &mut a);
    let n = asked(&jobs).len();
    assert!(n >= 1, "the newest, on screen, are asked for");
    assert!(n <= 8, "not the forty: {n}");
    // They are the newest ones, those at the foot of the list.
    assert!(asked(&jobs).iter().all(|f| f.parse::<u32>().is_ok_and(|n| n > 130)), "{:?}", asked(&jobs));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_reply_to_an_image_shows_it_small_beside_the_quoted_name() {
    let (mut a, dir, jobs, _) = files_app("talk-preview-quote", vec![]);
    let bob = Sender::User { id: "bob".into(), name: "Bob".into(), identity_type: None, tenant_id: None };
    let ana = Sender::User { id: "ana".into(), name: "Ana".into(), identity_type: None, tenant_id: None };
    let quote = Quote {
        id: "5".into(),
        sender: bob.clone(),
        line: "cat.png".into(),
        deleted: false,
        image: Some(QuotedImage { file: "55".into(), preview: SharedPreview { width: 640, height: 480 } }),
        expires: None,
    };
    let reply = ChatMessage { quoted: Some(quote), ..from("r1", 6, ana, "So cute") };
    // The quoted message itself carries the same image, shown big where it is.
    let shared = ChatMessage { attachments: vec![image("55", "cat.png", Some((640, 480)))], ..from("r1", 5, bob, "") };
    messages(&mut a, "r1", vec![shared, reply]);
    let ctx = egui::Context::default();
    let _ = texts(&ctx, &mut a);
    assert_eq!(asked(&jobs), ["55"], "once for the message and its quote: one file, one preview");
    arrives(&ctx, &mut a, "55", bytes(640, 480));
    let images = drawn(&ctx, &mut a);
    assert_eq!(images.len(), 2, "the thumbnail and the small one: {images:?}");
    let small = images.iter().min_by(|x, y| x.width().total_cmp(&y.width())).unwrap();
    assert!(small.width() <= 40.0 && small.width() > 30.0, "{small:?}");
    let shown = texts(&ctx, &mut a);
    let quoted_name = shown.iter().filter(|(t, _)| t == "Bob").map(|(_, r)| *r).next_back().unwrap();
    assert!(small.right() <= quoted_name.left() + 1.0, "left of the name: {small:?} {quoted_name:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_pictures_circuit_is_the_one_of_teams() {
    // The side a preview is asked at is the one the thumbnails are kept at.
    assert_eq!(crate::panes::conversations::THUMB_SIDE, talk::PREVIEW_SIDE);
    let p = Picture::Shared { room: "r1@sample".into(), file: "42".into() };
    assert_eq!(p, p.clone());
}

/// The thumbnail and the small one in a quote are shrunk without grain (a preview comes with 640
/// pixels on a side at most).
#[test]
fn previews_are_shrunk_without_grain() {
    use super::super::smooth::{drawn_at, settle};
    use crate::tests::pictures::raster::{assert_smooth, fine};
    for scale in [1.0, 1.25, 1.5] {
        let (mut a, dir, _, _) = files_app("talk-preview-smooth", vec![]);
        let bob = Sender::User { id: "bob".into(), name: "Bob".into(), identity_type: None, tenant_id: None };
        let image_of = QuotedImage { file: "55".into(), preview: SharedPreview { width: 640, height: 480 } };
        let quote = Quote { id: "5".into(), sender: bob.clone(), line: "cat.png".into(), deleted: false, image: Some(image_of), expires: None };
        let reply = ChatMessage { quoted: Some(quote), ..from("r1", 6, bob.clone(), "So cute") };
        let shared = ChatMessage { attachments: vec![image("55", "cat.png", Some((640, 480)))], ..from("r1", 5, bob, "") };
        messages(&mut a, "r1", vec![shared, reply]);
        let ctx = egui::Context::default();
        let mut screen = settle(&ctx, &mut a, scale);
        let answer = PreviewAnswer::Bytes { bytes: fine(640, 480, 1) };
        a.session.apply(talk_event(talk::Event::Preview { account: "sample".into(), room: "r1".into(), file: "55".into(), answer }));
        assert_smooth(&format!("a preview at {scale}"), &drawn_at(&ctx, &mut a, &mut screen, (320.0, 240.0), 3.0));
        assert_smooth(&format!("a quote's preview at {scale}"), &drawn_at(&ctx, &mut a, &mut screen, (38.0, 28.5), 3.0));
        let _ = std::fs::remove_dir_all(dir);
    }
}
