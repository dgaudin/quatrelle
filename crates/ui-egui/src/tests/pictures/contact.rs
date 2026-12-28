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
/// it was. None is offered for a Microsoft 365 account's contacts, which
/// don't keep one; an Exchange contact's is its server's.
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
    let card = a.session.find_person(a.ui.person.as_deref().unwrap()).unwrap().card;
    let uid = card.uid.clone();
    assert_eq!(card.photo.as_ref().and_then(|p| p.bytes(1 << 20)).as_deref(), Some(&*kept), "in the card");

    // Edited, the form has it, and saving the form unchanged keeps the card's own.
    let f = crate::pim_dialogs::ContactForm::edit(&card.uid, &card);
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

    // In a Microsoft 365 account's contacts, which don't keep one, none is offered.
    let account = a.session.find_person(&uid).unwrap().account;
    {
        let p = a.session.pim_mut(&account);
        p.carddav_home = Some("graph".into());
        if let Some(c) = p.cards.iter_mut().find(|c| c.card.uid == uid) {
            c.book = "contacts".into();
        }
    }
    let f = crate::pim_dialogs::ContactForm::edit(&uid, &a.session.find_person(&uid).unwrap().card);
    a.ui.dialog = Some(Dialog::Contact(Box::new(f)));
    let texts = drawn(&ctx, &mut a);
    assert!(has(&texts, "Full name") && !has(&texts, "Add picture…"), "{texts:?}");

    // An Exchange contact's is on its server, not in the card: the form shows it, and taking it
    // away is sent.
    {
        let p = a.session.pim_mut(&account);
        p.carddav_home = Some("ews".into());
        if let Some(c) = p.cards.iter_mut().find(|c| c.card.uid == uid) {
            c.href = "contact:C1".into();
        }
    }
    a.session.apply(quatrelle_engine::model::Event::Photo {
        email: "mira@colour.example".into(),
        contact: Some("C1".into()),
        media: "image/png".into(),
        data: png_big(40, 40, false),
        error: None,
    });
    let directorys = png_big(30, 30, false);
    a.session.apply(quatrelle_engine::model::Event::Photo {
        email: "mira@colour.example".into(),
        contact: None,
        media: "image/png".into(),
        data: directorys.clone(),
        error: None,
    });
    let card = a.session.find_person(&uid).unwrap().card;
    assert!(card.photo.is_none());
    a.act(Action::Dialog(Dialog::edit_contact(&card.uid, &card)));
    let texts = drawn(&ctx, &mut a);
    assert!(has(&texts, "Change picture…") && has(&texts, "Remove picture"), "{texts:?}");
    let Some(Dialog::Contact(f)) = a.ui.dialog.as_mut() else { panic!("in the main window") };
    assert!(f.params().get("photo").is_none(), "not sent as it stands");
    f.photo = None;
    f.photo_changed = true;
    assert_eq!(f.shown_photo().map(|p| p.to_vec()), Some(directorys.clone()), "the directory's in its place, in the form");
    let params = f.params();
    a.act(Action::Submit("contact.update", params));
    assert!(a.ui.dialog.is_none(), "saved: {:?}", a.session.notices);
    let shown = |a: &MailApp| a.session.card_photo(a.session.person_ref(&uid).unwrap()).and_then(|p| p.bytes(1 << 20));
    assert_eq!(shown(&a), Some(directorys), "gone from the window at once: the directory's shows");
    // The directory's isn't the contact's to take away.
    a.act(Action::Dialog(Dialog::edit_contact(&card.uid, &card)));
    let texts = drawn(&ctx, &mut a);
    assert!(has(&texts, "Add picture…") && !has(&texts, "Remove picture"), "{texts:?}");
    a.ui.dialog = None;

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
    // The header's picture of it is made on the lane too.
    let work: Vec<_> = std::mem::take(&mut *held.lock().unwrap());
    assert_eq!(work.len(), 1, "the header's picture, asked");
    for (_, w) in work {
        (w.run)();
    }
    frame(&ctx, &mut a, vec![]);
    assert_eq!(header_textures(&ctx).len(), 1, "shown in the header");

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

/// The textures made for the contact form's header picture, alive now.
fn header_textures(ctx: &egui::Context) -> Vec<(egui::TextureId, [usize; 2])> {
    let mut ids: Vec<_> = ctx.tex_manager().read().allocated().filter(|(_, m)| m.name == "contact-form-photo").map(|(id, m)| (*id, m.size)).collect();
    ids.sort_by_key(|(id, _)| format!("{id:?}"));
    ids
}

/// A card's picture (from its server, or a `.vcf` from anyone: up to 512 Ko that may say a
/// huge picture) is decoded on the pictures lane too, never in the window as the form is drawn:
/// the initials show until the work has run, then the picture, shrunk to what the header shows.
/// The work is asked for once, not again at each frame; the form closed, its picture goes.
#[test]
fn a_cards_picture_is_decoded_on_the_pictures_lane() {
    use super::threads::Held;
    let (mut a, _dir) = app("contact-card-picture-lane");
    let ctx = egui::Context::default();
    let held = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    a.services = Box::new(Held(held.clone()));
    let photo = quatrelle_engine::model::vcard::Photo {
        media: "image/png".into(),
        base64: quatrelle_engine::model::vcard::base64_encode(&png_big(1200, 600, false)),
    };
    let card = quatrelle_engine::model::vcard::Card { uid: "mira".into(), given: "Mira".into(), photo: Some(photo), ..Default::default() };
    a.ui.dialog = Some(Dialog::Contact(Box::new(crate::pim_dialogs::ContactForm::edit(&card.uid, &card))));
    for _ in 0..5 {
        frame(&ctx, &mut a, vec![]);
    }
    {
        let held = held.lock().unwrap();
        assert_eq!(held.len(), 1, "one piece of work, asked once");
        assert_eq!(held[0].0, crate::Lane::Pictures, "on the pictures lane");
        assert!(held[0].1.first, "a form opened goes first");
    }
    assert!(header_textures(&ctx).is_empty(), "nothing decoded in the window");
    let work: Vec<_> = std::mem::take(&mut *held.lock().unwrap());
    for (_, w) in work {
        (w.run)();
    }
    frame(&ctx, &mut a, vec![]);
    let shown = header_textures(&ctx);
    assert_eq!(shown.len(), 1, "the picture shown: {shown:?}");
    assert!(shown[0].1[0] <= 256 && shown[0].1[1] <= 256, "shrunk: {shown:?}");
    assert!(held.lock().unwrap().is_empty(), "not asked again once shown");
    // The form closed: its picture goes with it.
    a.ui.dialog = None;
    frame(&ctx, &mut a, vec![]);
    assert!(header_textures(&ctx).is_empty(), "let go with the form");
}

/// A uniform picture of `colour`, `len` bytes long (a PNG's reader stops at its end).
fn png_sized(colour: [u8; 3], len: usize) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(40, 40, image::Rgb(colour));
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    assert!(out.len() <= len);
    out.resize(len, 0);
    out
}

/// The header picture is kept by what it is, not by where its bytes are: a form opened after
/// another, whose picture is as long and at the same place in memory but another picture,
/// shows its own.
#[test]
fn a_contact_forms_picture_is_kept_by_its_content() {
    let (mut a, _dir) = app("contact-picture-content");
    let ctx = egui::Context::default();
    let photo: std::sync::Arc<[u8]> = std::sync::Arc::from(png_sized([200, 0, 0], 1024));
    a.ui.dialog =
        Some(Dialog::Contact(Box::new(crate::pim_dialogs::ContactForm { name: "Mira Chen".into(), photo: Some(photo), ..Default::default() })));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let first = header_textures(&ctx);
    assert_eq!(first.len(), 1, "the first picture shown: {first:?}");
    let Some(Dialog::Contact(f)) = a.ui.dialog.take() else { panic!("the form") };
    frame(&ctx, &mut a, vec![]);
    let mut photo = f.photo.expect("its picture");
    // The same place, another picture in it (as another card's may be given).
    std::sync::Arc::get_mut(&mut photo).expect("nothing else holds it").copy_from_slice(&png_sized([0, 0, 200], 1024));
    a.ui.dialog =
        Some(Dialog::Contact(Box::new(crate::pim_dialogs::ContactForm { name: "Zoe Park".into(), photo: Some(photo), ..Default::default() })));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let second = header_textures(&ctx);
    assert_eq!(second.len(), 1, "one picture shown: {second:?}");
    assert_ne!(first, second, "its own picture, not the one before");
}
