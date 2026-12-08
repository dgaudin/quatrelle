// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A contact's picture (upstream issue #307): added from a file in the contact form, changed
//! and taken away, as Outlook's contact window does.

use super::*;
use crate::Action;

/// Services whose picture picker hands over files' bytes, the browser's way.
struct PicksPicture(std::rc::Rc<std::cell::RefCell<Vec<(String, String, Vec<u8>)>>>);

impl crate::Services for PicksPicture {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    fn open_path(&mut self, _: &std::path::Path) -> Result<(), String> {
        Err("not available".into())
    }
    fn pick_later(&mut self, purpose: &str) -> bool {
        assert_eq!(purpose, "contact-picture");
        true
    }
    fn take_picked(&mut self) -> Vec<(String, String, Vec<u8>)> {
        std::mem::take(&mut *self.0.borrow_mut())
    }
}

/// The texts a frame draws (a dialog fades in: drawn once it has).
fn drawn(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    let size = vec2(1280.0, 2000.0);
    for _ in 0..8 {
        let _ = frame_shapes(ctx, a, vec![], size);
    }
    let shapes = frame_shapes(ctx, a, vec![], size);
    shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

fn has(texts: &[String], what: &str) -> bool {
    texts.iter().any(|t| t.contains(what))
}

/// A picture `w` × `h` as PNG bytes: see-through (half its pixels) or not.
fn png_big(w: u32, h: u32, see_through: bool) -> Vec<u8> {
    let img = image::RgbaImage::from_fn(w, h, |x, _| image::Rgba([200, 80, 40, if see_through && x % 2 == 0 { 0 } else { 255 }]));
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(img).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    out
}

/// Upstream issue #307: a large photo chosen for a contact is shrunk to what a card keeps (256
/// pixels across at most, a JPEG), shown in the form's header and saved in the card, so the
/// person's photo shows wherever they are; Remove picture takes it away again. One with
/// see-through parts stays a PNG; a file that isn't a picture is refused with why, the form as
/// it was. None is offered for an Exchange account's contacts, which don't keep one.
#[test]
fn a_contacts_picture_is_chosen_shrunk_and_taken_away() {
    let (mut a, _dir) = app("contact-picture");
    let ctx = egui::Context::default();
    let picked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    a.services = Box::new(PicksPicture(picked.clone()));

    let mut f = crate::pim_dialogs::ContactForm { name: "Mira Chen".into(), ..Default::default() };
    f.emails[0] = "mira@colour.example".into();
    a.ui.dialog = Some(Dialog::Contact(Box::new(f)));
    let texts = drawn(&ctx, &mut a);
    assert!(has(&texts, "Picture") && has(&texts, "Add picture…") && !has(&texts, "Remove picture"), "{texts:?}");

    // A 1200×600 photo chosen: shrunk to 256 across, written again as a JPEG.
    picked.borrow_mut().push(("contact-picture".into(), "photo.png".into(), png_big(1200, 600, false)));
    a.act(Action::ContactPicture);
    frame(&ctx, &mut a, vec![]);
    let Some(Dialog::Contact(f)) = a.ui.dialog.as_ref() else { panic!("the form stays open") };
    let kept = f.photo.clone().expect("the picture chosen");
    assert!(kept.starts_with(&[0xff, 0xd8]), "written again as a JPEG");
    let size = image::load_from_memory(&kept).unwrap();
    assert_eq!((size.width(), size.height()), (256, 128), "shrunk to 256 across, its shape kept");
    let texts = drawn(&ctx, &mut a);
    assert!(has(&texts, "Change picture…") && has(&texts, "Remove picture"), "{texts:?}");

    // Saved: the card has it, so the person's photo shows wherever they are.
    let Some(Dialog::Contact(f)) = a.ui.dialog.clone() else { panic!() };
    a.act(Action::Submit("contact.create", f.params()));
    assert!(a.ui.dialog.is_none(), "saved: {:?}", a.session.notices);
    let uid = a.ui.person.clone().unwrap();
    let card = a.session.find_person(&uid).unwrap().card;
    assert_eq!(card.photo.as_ref().and_then(|p| p.bytes(1 << 20)).as_deref(), Some(&*kept), "in the card");

    // Edited, the form has it, and saving the form unchanged keeps the card's own.
    let f = crate::pim_dialogs::ContactForm::edit(&card);
    assert_eq!(f.photo.as_deref(), Some(&*kept));
    assert!(f.params().get("photo").is_none(), "not sent when it isn't changed");

    // Taken away.
    a.ui.dialog = Some(Dialog::Contact(Box::new(f)));
    if let Some(Dialog::Contact(f)) = a.ui.dialog.as_mut() {
        f.photo = None;
        f.photo_changed = true;
    }
    let Some(Dialog::Contact(f)) = a.ui.dialog.clone() else { panic!() };
    a.act(Action::Submit("contact.update", f.params()));
    assert!(a.session.find_person(&uid).unwrap().card.photo.is_none(), "taken away");

    // In an Exchange account's contacts, which don't keep one, none is offered.
    let account = a.session.find_person(&uid).unwrap().account;
    {
        let p = a.session.pim_mut(&account);
        p.carddav_home = Some("ews".into());
        if let Some(c) = p.cards.iter_mut().find(|c| c.card.uid == uid) {
            c.book = "contacts".into();
        }
    }
    let f = crate::pim_dialogs::ContactForm::edit(&a.session.find_person(&uid).unwrap().card);
    a.ui.dialog = Some(Dialog::Contact(Box::new(f)));
    let texts = drawn(&ctx, &mut a);
    assert!(has(&texts, "Full name") && !has(&texts, "Add picture…"), "{texts:?}");

    // See-through parts: kept as a PNG.
    picked.borrow_mut().push(("contact-picture".into(), "alpha.png".into(), png_big(40, 40, true)));
    a.ui.dialog = Some(Dialog::new_contact());
    a.act(Action::ContactPicture);
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(a.ui.dialog.as_ref(), Some(Dialog::Contact(f)) if f.photo.as_ref().is_some_and(|p| p.starts_with(b"\x89PNG"))));

    // Not a picture: refused, with why.
    picked.borrow_mut().push(("contact-picture".into(), "notes.txt".into(), b"not a picture at all".to_vec()));
    a.ui.dialog = Some(Dialog::new_contact());
    a.act(Action::ContactPicture);
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(a.ui.dialog.as_ref(), Some(Dialog::Contact(f)) if f.photo.is_none()));
    assert!(a.session.notices.iter().any(|n| n.text.contains("notes.txt") && n.text.contains("picture")), "{:?}", a.session.notices);
}

/// The picture chosen for a contact is read and decoded on the pictures lane, not in the
/// window: with the lane holding its work, the form changes only once the work has run and a
/// frame has taken its answer. A form closed in between stops the work and gets nothing; a form
/// opened in its place doesn't get the answer either; over 30 Mo is refused without a decode.
#[test]
fn a_contacts_picture_is_decoded_on_the_pictures_lane() {
    use super::threads::Held;
    use std::sync::atomic::Ordering;
    let (mut a, _dir) = app("contact-picture-lane");
    let ctx = egui::Context::default();
    let held = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    a.services = Box::new(Held(held.clone()));
    a.ui.dialog = Some(Dialog::new_contact());
    frame(&ctx, &mut a, vec![]);

    // Asked: the work goes to the pictures lane, first (a user's action); the form is unchanged.
    a.contact_picture_picked("photo.png", &png_big(1200, 600, false));
    frame(&ctx, &mut a, vec![]);
    {
        let held = held.lock().unwrap();
        assert_eq!(held.len(), 1, "one piece of work, held");
        assert_eq!(held[0].0, crate::Lane::Pictures, "on the pictures lane");
        assert!(held[0].1.first, "a user's action goes first");
        assert!(!held[0].1.cancelled.load(Ordering::Relaxed));
    }
    assert!(matches!(a.ui.dialog.as_ref(), Some(Dialog::Contact(f)) if f.photo.is_none()), "not decoded in the window");

    // The lane's thread runs it: the next frame takes the answer, the picture shrunk to 256.
    let work: Vec<_> = std::mem::take(&mut *held.lock().unwrap());
    for (_, w) in work {
        (w.run)();
    }
    frame(&ctx, &mut a, vec![]);
    let Some(Dialog::Contact(f)) = a.ui.dialog.as_ref() else { panic!("the form stays open") };
    let kept = f.photo.clone().expect("the picture arrived");
    let size = image::load_from_memory(&kept).unwrap();
    assert_eq!((size.width(), size.height()), (256, 128), "shrunk to 256 across, its shape kept");

    // Asked again, the form closed while the work waits: the work is stopped, the answer dropped.
    a.contact_picture_picked("other.png", &png_big(40, 40, false));
    frame(&ctx, &mut a, vec![]);
    a.ui.dialog = None;
    frame(&ctx, &mut a, vec![]);
    let work: Vec<_> = std::mem::take(&mut *held.lock().unwrap());
    assert_eq!(work.len(), 1);
    assert!(work[0].1.cancelled.load(Ordering::Relaxed), "stopped when the form closed");
    for (_, w) in work {
        (w.run)();
    }
    a.ui.dialog = Some(Dialog::new_contact());
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(a.ui.dialog.as_ref(), Some(Dialog::Contact(f)) if f.photo.is_none()), "a form opened in its place doesn't get the answer");

    // Over 30 Mo: refused without being decoded, with why.
    a.contact_picture_picked("huge.png", &vec![0u8; (30 << 20) + 1]);
    frame(&ctx, &mut a, vec![]);
    let work: Vec<_> = std::mem::take(&mut *held.lock().unwrap());
    for (_, w) in work {
        (w.run)();
    }
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(a.ui.dialog.as_ref(), Some(Dialog::Contact(f)) if f.photo.is_none()), "over 30 Mo refused");
    assert!(a.session.notices.iter().any(|n| n.text.contains("huge.png") && n.text.contains("picture")), "{:?}", a.session.notices);
}
