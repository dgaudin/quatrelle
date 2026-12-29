// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the images shared in a space of Webex's, shown above their cards.

use quatrelle_engine::model::pim::talk::PreviewAnswer;
use quatrelle_engine::model::pim::teams::Attachment;

use super::super::super::pictures::{decoded, png};
use super::*;

fn file(id: &str, name: &str, size: Option<u64>) -> Attachment {
    Attachment::Shared {
        id: id.into(),
        name: name.into(),
        path: Some(format!("https://api.studio.example/v1/contents/{id}")),
        link: None,
        size,
        mime: None,
        preview: None,
        audio: false,
        voice: false,
        no_save: false,
    }
}

/// The group "Roof" open on `m`, and the jobs asked for since the app started.
fn sharing(name: &str, m: ChatMessage) -> (MailApp, std::path::PathBuf, Shared<Job>) {
    let (mut a, dir, jobs) = webex_app(name);
    let w = &mut a.session.webex_chats;
    w.rows = vec![space(ROOF, "Roof", 0)];
    w.open = Some(ROOF.into());
    w.window = vec![m].into();
    (a, dir, jobs)
}

/// The images drawn: the rectangles painted with a texture, wider than an icon.
fn drawn(ctx: &egui::Context, a: &mut MailApp) -> Vec<egui::Rect> {
    let shapes = frame_shapes(ctx, a, vec![], size());
    let image = |s: &egui::Shape| match s {
        egui::Shape::Rect(r) if r.brush.is_some() && r.rect.width() > 30.0 => Some(r.rect),
        _ => None,
    };
    shapes.iter().filter_map(image).collect()
}

/// The worker says what came of the image.
fn arrives(a: &mut MailApp, jobs: &Shared<Job>, answer: PreviewAnswer) {
    super::list::says(a, jobs, webex::Event::Preview { chat: ROOF.into(), attachment: "UE5H".into(), answer });
}

fn previews(jobs: &Shared<Job>) -> Vec<String> {
    let of = |j: &Job| match j {
        Job::WebexChat { job: webex::Job::Preview { attachment, .. } } => Some(attachment.clone()),
        _ => None,
    };
    jobs.borrow().iter().filter_map(of).collect()
}

/// The image on screen is asked for by itself, once, and drawn above its card, which stays; a click on it
/// is "Open". A file of another kind, or whose size nobody said, is a card alone.
#[test]
fn an_image_is_shown_above_its_card() {
    let mut m = from("TTE", KARIM, "Karim Exemple", 1, "The roof");
    m.attachments = vec![file("UE5H", "roof.PNG", Some(2_048)), file("UERG", "plan.pdf", Some(2_048)), file("Tk8", "later.png", None)];
    let (mut a, dir, jobs) = sharing("webex-pictures", m);
    let ctx = egui::Context::default();
    for _ in 0..4 {
        assert!(drawn(&ctx, &mut a).is_empty(), "nothing before it comes");
    }
    assert_eq!(previews(&jobs), ["UE5H"]);
    arrives(&mut a, &jobs, PreviewAnswer::Bytes { bytes: png(480, 360) });
    decoded(&ctx, &mut a);
    drawn(&ctx, &mut a);
    let images = drawn(&ctx, &mut a);
    let [image] = images[..] else { panic!("{images:?}") };
    assert!((image.width() - 240.0).abs() < 1.5 && (image.height() - 180.0).abs() < 1.5, "{image:?}");
    let shown = texts(&ctx, &mut a);
    let card = rect_of(&shown, |t| t == "roof.PNG").unwrap();
    assert!(image.bottom() <= card.top(), "{image:?} above {card:?}");
    assert_eq!(previews(&jobs), ["UE5H"], "once");
    jobs.borrow_mut().clear();
    click_at(&ctx, &mut a, image.center(), 1, size());
    let opened = webex::Job::File { chat: ROOF.into(), message: "TTE".into(), attachment: "UE5H".into(), to: None, unscanned: false };
    assert!(jobs.borrow().contains(&Job::WebexChat { job: opened }), "{:?}", jobs.borrow());
    let _ = std::fs::remove_dir_all(dir);
}

/// One that can't be had leaves its card alone, with no word of it.
#[test]
fn an_image_that_cant_be_had_leaves_its_card() {
    let mut m = from("TTE", KARIM, "Karim Exemple", 1, "The roof");
    m.attachments = vec![file("UE5H", "roof.png", Some(2_048))];
    let (mut a, dir, jobs) = sharing("webex-pictures-none", m);
    let ctx = egui::Context::default();
    let top = |ctx: &egui::Context, a: &mut MailApp| {
        let shown = texts(ctx, a);
        assert!(rect_of(&shown, |t| t == "Open").is_some() && !shown.iter().any(|(t, _)| t.contains("downloaded")), "{shown:?}");
        rect_of(&shown, |t| t == "roof.png").unwrap().top()
    };
    (0..4).for_each(|_| drop(drawn(&ctx, &mut a)));
    assert_eq!(previews(&jobs), ["UE5H"]);
    let held = top(&ctx, &mut a);
    arrives(&mut a, &jobs, PreviewAnswer::Refused);
    (0..2).for_each(|_| drop(drawn(&ctx, &mut a)));
    assert!(top(&ctx, &mut a) < held - 20.0 && drawn(&ctx, &mut a).is_empty(), "its place isn't held any more");
    let _ = std::fs::remove_dir_all(dir);
}
