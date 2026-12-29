// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the images shared in a space of Webex's, shown in their cards' place.

use quatrelle_engine::model::pim::talk::PreviewAnswer;
use quatrelle_engine::model::pim::teams::{Attachment, FileOutcome, FileWhy};

use super::super::super::pictures::{decoded, png};
use super::*;
use crate::conversations::TeamsAct;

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

/// The image on screen is asked for by itself, once, and drawn in its card's place: its name isn't written;
/// a click on it is "Open". A file of another kind, or whose size nobody said, is a card.
#[test]
fn an_image_is_shown_in_its_cards_place() {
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
    assert!((image.width() - 320.0).abs() < 1.5 && (image.height() - 240.0).abs() < 1.5, "{image:?}");
    let shown = texts(&ctx, &mut a);
    assert!(!shown.iter().any(|(t, _)| t == "roof.PNG"), "{shown:?}");
    assert_eq!(shown.iter().filter(|(t, _)| t == "Open").count(), 2, "the two others have their cards: {shown:?}");
    assert_eq!(previews(&jobs), ["UE5H"], "once");
    jobs.borrow_mut().clear();
    click_at(&ctx, &mut a, image.center(), 1, size());
    let opened = webex::Job::File { chat: ROOF.into(), message: "TTE".into(), attachment: "UE5H".into(), to: None, unscanned: false };
    assert!(jobs.borrow().contains(&Job::WebexChat { job: opened }), "{:?}", jobs.borrow());
    let _ = std::fs::remove_dir_all(dir);
}

/// Its name and size, and the button that saves it, are there for a screen reader, and under the pointer.
#[test]
fn an_image_says_its_name_and_saves_from_its_corner() {
    let mut m = from("TTE", KARIM, "Karim Exemple", 1, "The roof");
    m.attachments = vec![file("UE5H", "roof.PNG", Some(2_048))];
    let (mut a, dir, jobs) = sharing("webex-pictures-corner", m);
    let ctx = egui::Context::default();
    (0..4).for_each(|_| drop(drawn(&ctx, &mut a)));
    arrives(&mut a, &jobs, PreviewAnswer::Bytes { bytes: png(480, 360) });
    decoded(&ctx, &mut a);
    // The pane alone, once its own frames have settled.
    let seen = (0..4).map(|_| pane(&ctx, &mut a, vec![])).last().unwrap();
    let image = seen.control("Picture, roof.PNG, 2 KB").unwrap_or_else(|| panic!("{:?}", seen.named));
    let save = seen.control("Save as…").unwrap_or_else(|| panic!("{:?}", seen.named));
    assert!(image.contains_rect(save) && !seen.has("roof.PNG"), "{image:?} {save:?}");
    let acts = click(&ctx, &mut a, save.center());
    let saved = |x: &Action| matches!(x, Action::Teams(TeamsAct::SaveShared { attachment, name, unscanned: false, .. }) if attachment == "UE5H" && name == "roof.PNG");
    assert!(acts.iter().any(saved) && asked(&acts, "webex.download").is_empty(), "saved, not opened");
    let _ = std::fs::remove_dir_all(dir);
}

/// One that couldn't be fetched has its card back under it, which says why.
#[test]
fn an_image_that_didnt_open_says_why() {
    let mut m = from("TTE", KARIM, "Karim Exemple", 1, "The roof");
    m.attachments = vec![file("UE5H", "roof.png", Some(2_048))];
    let (mut a, dir, jobs) = sharing("webex-pictures-why", m);
    let ctx = egui::Context::default();
    (0..4).for_each(|_| drop(drawn(&ctx, &mut a)));
    arrives(&mut a, &jobs, PreviewAnswer::Bytes { bytes: png(480, 360) });
    decoded(&ctx, &mut a);
    a.run("webex.download", json!({"message": "TTE", "attachment": "UE5H"}));
    let failed = FileOutcome::Failed { why: FileWhy::Infected, code: None };
    super::list::says(&mut a, &jobs, webex::Event::File { chat: ROOF.into(), message: "TTE".into(), attachment: "UE5H".into(), outcome: failed });
    drawn(&ctx, &mut a);
    let shown = texts(&ctx, &mut a);
    assert!(shown.iter().any(|(t, _)| t == "This file couldn't be downloaded") && shown.iter().any(|(t, _)| t == "roof.png"), "{shown:?}");
    assert_eq!(drawn(&ctx, &mut a).len(), 1, "and the image stays");
    let _ = std::fs::remove_dir_all(dir);
}

/// One that can't be had gives its card back, with no word of it.
#[test]
fn an_image_that_cant_be_had_leaves_its_card() {
    let mut m = from("TTE", KARIM, "Karim Exemple", 1, "The roof");
    m.attachments = vec![file("UE5H", "roof.png", Some(2_048))];
    let (mut a, dir, jobs) = sharing("webex-pictures-none", m);
    let ctx = egui::Context::default();
    (0..4).for_each(|_| drop(drawn(&ctx, &mut a)));
    assert_eq!(previews(&jobs), ["UE5H"]);
    assert!(!texts(&ctx, &mut a).iter().any(|(t, _)| t == "roof.png"), "its place is held");
    arrives(&mut a, &jobs, PreviewAnswer::Refused);
    (0..2).for_each(|_| drop(drawn(&ctx, &mut a)));
    let shown = texts(&ctx, &mut a);
    assert!(["roof.png", "Open"].iter().all(|w| shown.iter().any(|(t, _)| t == w)), "{shown:?}");
    assert!(!shown.iter().any(|(t, _)| t.contains("downloaded")) && drawn(&ctx, &mut a).is_empty(), "{shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}
