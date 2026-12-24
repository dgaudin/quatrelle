// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the named signatures in the window: another chosen from the message's ribbon takes
//! the place of the one there, and Undo brings that one back with its code and its logo; the
//! list edited in its dialog, which changes nothing until Save and stays when it's refused.

use super::*;
use crate::dialogs::SignatureForm;

/// Wide, for the reading pane's ribbon to draw every group in full.
const SIZE: egui::Vec2 = egui::vec2(2600.0, 1200.0);

/// The sample mailbox with three signatures: its own ("Work": in HTML, with a logo), one of
/// words, and another; a new message being written in the reading pane.
fn writing(name: &str) -> (MailApp, egui::Context, std::path::PathBuf) {
    let (mut a, dir) = app(name);
    a.session.prefs.new_mail_window = false;
    let ctx = egui::Context::default();
    let mut list = a.session.signatures().as_ref().clone();
    let own = list.first().cloned().unwrap();
    let logo = quatrelle_engine::mime::InlinePicture {
        cid: "logo@x".into(),
        name: "logo.png".into(),
        mime: "image/png".into(),
        data: quatrelle_engine::sample::sample_png(),
    };
    let code = "<table><tr><td><img src=\"cid:logo@x\" width=\"40\"></td><td><b>Riley Moreno</b><br>Studio Lantern</td></tr></table>";
    let work = quatrelle_engine::signature_from_html(code, vec![logo]).unwrap();
    list[0] = quatrelle_engine::NamedSignature { id: own.id, name: "Work".into(), ..work };
    a.session.save_signatures(list, &[]).unwrap();
    a.run("signatures.save", json!({"name": "Short", "signature": "Riley"}));
    a.run("signatures.save", json!({"name": "Holiday", "signature": "Riley\nBack on Monday"}));
    a.run("mail.new", json!({}));
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    (a, ctx, dir)
}

fn click_text(ctx: &egui::Context, a: &mut MailApp, label: &str) {
    let at = settled_text_at(ctx, a, label, SIZE).unwrap_or_else(|| panic!("no {label} drawn"));
    click_at(ctx, a, at, 1, SIZE);
}

fn drawn(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    frame_shapes(ctx, a, vec![], SIZE)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

fn keys(ctx: &egui::Context, a: &mut MailApp, event: Event) {
    for _ in 0..2 {
        frame_sized(ctx, a, vec![], SIZE);
    }
    frame_sized(ctx, a, vec![event], SIZE);
}

fn form(a: &mut MailApp) -> &mut SignatureForm {
    match a.ui.dialog.as_mut() {
        Some(crate::Dialog::Signature(f)) => f,
        _ => panic!("the signatures' dialog"),
    }
}

fn names(a: &MailApp) -> Vec<String> {
    a.session.signatures().iter().map(|s| s.name.clone()).collect()
}

/// The names of what the sample account uses: (new messages, replies).
fn uses(a: &MailApp) -> (Option<String>, Option<String>) {
    let of = |reply| a.session.account_signature("sample", reply).map(|s| s.name.clone());
    (of(false), of(true))
}

#[test]
fn a_signature_chosen_takes_the_place_of_the_one_there_and_undo_brings_it_back() {
    use quatrelle_engine::mime::rich::SIGNATURE;
    let (mut a, ctx, dir) = writing("signatures-menu");
    let here = |a: &MailApp| a.session.compose.clone().unwrap();
    let work = here(&a);
    assert!(work.body.contains(SIGNATURE) && work.inline.len() == 1, "{work:?}");
    if let Some(ed) = a.ui.editor.as_mut() {
        ed.refocus = Some(0..0);
    }
    keys(&ctx, &mut a, Event::Text("Hello".into()));
    click_text(&ctx, &mut a, "Signature");
    let menu = drawn(&ctx, &mut a);
    for name in ["Work", "Short", "Holiday", "None", "Signatures…"] {
        assert!(menu.iter().any(|s| s == name), "{name}: {menu:?}");
    }
    click_text(&ctx, &mut a, "Holiday");
    let c = here(&a);
    assert_eq!(c.body, "Hello\n\nRiley\nBack on Monday");
    assert!(c.signature_html.is_empty() && c.inline.is_empty(), "its code and its logo went: {c:?}");
    // Written on from there: the keyboard is the text's again, the cursor where it was.
    keys(&ctx, &mut a, Event::Text(" all".into()));
    assert_eq!(here(&a).body, "Hello all\n\nRiley\nBack on Monday");
    click_text(&ctx, &mut a, "Signature");
    click_text(&ctx, &mut a, "None");
    assert_eq!(here(&a).body, "Hello all\n\n");
    // Undone one by one: each signature as it was, the first with its code and its logo.
    keys(&ctx, &mut a, key(Key::Z, Modifiers::COMMAND));
    assert_eq!((here(&a).body.as_str(), here(&a).signature.as_str()), ("Hello all\n\nRiley\nBack on Monday", "Riley\nBack on Monday"));
    keys(&ctx, &mut a, key(Key::Z, Modifiers::COMMAND));
    assert_eq!(here(&a).body, "Hello\n\nRiley\nBack on Monday");
    keys(&ctx, &mut a, key(Key::Z, Modifiers::COMMAND));
    let c = here(&a);
    assert_eq!(c.body, format!("Hello\n\n{SIGNATURE}"));
    assert_eq!((c.signature_html, c.inline, c.signature_id), (work.signature_html, work.inline, work.signature_id));
    // And again.
    keys(&ctx, &mut a, key(Key::Y, Modifiers::COMMAND));
    let c = here(&a);
    assert_eq!(c.body, "Hello\n\nRiley\nBack on Monday");
    assert!(c.signature_html.is_empty() && c.inline.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// Many changes are remembered, and no more of them than their pictures are worth.
#[test]
fn the_changes_kept_to_undo_are_a_few() {
    let mut c = quatrelle_engine::Compose { body: "x".into(), ..Default::default() };
    let mut ed = crate::rich_edit::Editor::new(c.id);
    for n in 0..60 {
        ed.remember_signature(format!("{n}"), Default::default(), 0, Default::default());
    }
    let ctx = egui::Context::default();
    let mut back = Vec::new();
    for _ in 0..60 {
        crate::rich_edit::undo_for_test(&mut ed, &mut c, &ctx);
        back.push(c.body.clone());
    }
    back.dedup();
    assert_eq!((back.len(), back.first().map(String::as_str), back.last().map(String::as_str)), (20, Some("59"), Some("40")));
}

#[test]
fn the_dialog_changes_the_list_on_save_alone() {
    let (mut a, ctx, dir) = writing("signatures-dialog");
    a.session.compose = None;
    a.act(crate::Action::EditSignature { account: "sample".into(), insert: false });
    assert_eq!(form(&mut a).entry().map(|e| (e.name.clone(), e.code)), Some(("Work".into(), true)), "the account's own, shown as it's written");
    let shown = drawn(&ctx, &mut a);
    assert!(shown.iter().any(|s| s.starts_with("New messages: ")) && shown.iter().any(|s| s.starts_with("Replies and forwards: ")), "{shown:?}");
    assert!(shown.iter().any(|s| s == "Studio Lantern"), "its preview: {shown:?}");
    // Deleted: asked first, as an account uses it, then gone from its choices.
    click_text(&ctx, &mut a, "Delete");
    assert_eq!(form(&mut a).entries.len(), 3, "asked first");
    click_text(&ctx, &mut a, "Delete the signature");
    assert_eq!(form(&mut a).entries.len(), 2);
    // One that nobody uses goes at once; a copy and a new one come in, renamed.
    click_text(&ctx, &mut a, "Duplicate");
    assert_eq!(form(&mut a).entry().map(|e| e.name.clone()), Some("Short (2)".into()));
    click_text(&ctx, &mut a, "New");
    assert_eq!(form(&mut a).entry().map(|e| e.name.clone()), Some("Signature".into()));
    // A name taken, or none: said, and nothing else until it's put right.
    for (name, why) in [("short", "Another signature has that name."), (" ", "Give it a name.")] {
        form(&mut a).entry_mut().unwrap().name = name.into();
        assert!(drawn(&ctx, &mut a).iter().any(|s| s == why), "{why}");
        click_text(&ctx, &mut a, "Save");
        assert!(a.ui.dialog.is_some(), "not kept");
    }
    let e = form(&mut a).entry_mut().unwrap();
    e.name = "Fresh".into();
    e.compose.set_text("Riley, afresh".into());
    form(&mut a).uses[0].choice.replies = form(&mut a).entry().map(|e| e.id_for_test());
    assert_eq!(names(&a), ["Work", "Short", "Holiday"], "nothing kept yet");
    // Cancel: all as it was.
    click_text(&ctx, &mut a, "Cancel");
    assert!(a.ui.dialog.is_none());
    assert_eq!((names(&a), uses(&a)), (vec!["Work".into(), "Short".into(), "Holiday".into()], (Some("Work".into()), Some("Work".into()))));
    // The same, saved.
    a.act(crate::Action::EditSignature { account: "sample".into(), insert: false });
    click_text(&ctx, &mut a, "New");
    let e = form(&mut a).entry_mut().unwrap();
    e.name = "Fresh".into();
    e.compose.set_text("Riley, afresh".into());
    let id = e.id_for_test();
    form(&mut a).uses[0].choice.replies = Some(id);
    click_text(&ctx, &mut a, "Save");
    assert!(a.ui.dialog.is_none(), "kept, and closed");
    assert_eq!(names(&a), ["Work", "Short", "Holiday", "Fresh"]);
    assert_eq!(uses(&a), (Some("Work".into()), Some("Fresh".into())));
    let work = a.session.signature_named("Work").unwrap();
    assert!(work.is_html() && work.pictures.len() == 1, "only looked at: as it was");
    let _ = std::fs::remove_dir_all(dir);
}

/// What can't be kept stays written, saying why; the signature it's about is the one shown.
#[test]
fn signatures_refused_stay_written_and_say_why() {
    let (mut a, ctx, dir) = writing("signatures-refused");
    a.session.compose = None;
    a.act(crate::Action::EditSignature { account: "sample".into(), insert: false });
    form(&mut a).entries[1].compose.set_text(" \n".into());
    form(&mut a).entries[2].compose.set_text("Riley\nBack on Friday".into());
    click_text(&ctx, &mut a, "Save");
    assert_eq!(form(&mut a).entry().map(|e| e.name.clone()), Some("Short".into()), "the one with no words");
    assert!(drawn(&ctx, &mut a).iter().any(|s| s == "a signature needs some words"));
    assert_eq!(a.session.signature_named("Holiday").unwrap().text, "Riley\nBack on Monday", "nothing kept by halves");
    form(&mut a).entry_mut().unwrap().compose.set_text("R.".into());
    // The disk refusing: a folder where the file goes.
    let path = a.session.store.as_ref().unwrap().root().join("signatures.json");
    let kept = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir_all(path.join("x")).unwrap();
    click_text(&ctx, &mut a, "Save");
    assert!(form(&mut a).error.as_ref().is_some_and(|e| e.starts_with("your signatures couldn't be kept")), "{:?}", form(&mut a).error);
    assert_eq!(form(&mut a).entries[2].compose.body, "Riley\nBack on Friday", "what was written is still there");
    std::fs::remove_dir_all(&path).unwrap();
    std::fs::write(&path, kept).unwrap();
    click_text(&ctx, &mut a, "Save");
    assert!(a.ui.dialog.is_none());
    assert_eq!(a.session.signature_named("Holiday").unwrap().text, "Riley\nBack on Friday");
    let _ = std::fs::remove_dir_all(dir);
}

/// From a message: saved alone, the message is left as it is; saved and inserted, the one shown
/// goes in it. An account with no signature yet starts a new one, to be added everywhere.
#[test]
fn from_a_message_it_is_put_in_only_when_asked() {
    let (mut a, ctx, dir) = writing("signatures-from-message");
    a.run("signatures.remove", json!({"name": "Work"}));
    a.run("compose.insertSignature", json!({"signature": null}));
    a.act(crate::Action::EditSignature { account: "sample".into(), insert: true });
    assert!(a.ui.dialog.as_ref().is_some_and(crate::Dialog::for_compose), "over the message");
    assert_eq!(form(&mut a).entries.len(), 3, "a new one, as the account has none");
    form(&mut a).entry_mut().unwrap().compose.set_text("Riley, first".into());
    click_text(&ctx, &mut a, "Save");
    assert!(a.ui.dialog.is_none());
    assert_eq!(uses(&a), (Some("Signature".into()), Some("Signature".into())));
    assert_eq!(a.session.compose.as_ref().map(|c| c.body.as_str()), Some(""), "the message as it was");
    a.act(crate::Action::EditSignature { account: "sample".into(), insert: true });
    click_text(&ctx, &mut a, "Save and insert");
    assert_eq!(a.session.compose.as_ref().map(|c| c.body.as_str()), Some("\n\nRiley, first"));
    // Opened and left blank: nothing is made.
    a.run("signatures.remove", json!({"name": "Signature"}));
    a.act(crate::Action::EditSignature { account: "sample".into(), insert: false });
    click_text(&ctx, &mut a, "Save");
    assert!(a.ui.dialog.is_none());
    assert_eq!((names(&a), uses(&a)), (vec!["Short".into(), "Holiday".into()], (None, None)));
    let _ = std::fs::remove_dir_all(dir);
}

/// The menu and the dialog, as they look: light and dark, right to left, in a small window (its
/// buttons still in it), and what a screen reader is told of each list to choose from.
/// `QUATRELLE_FRAME_PNG=<folder>` keeps the pictures.
#[test]
fn the_menu_and_the_dialog_in_every_dress() {
    use crate::i18n::{Lang, set_current};
    use crate::tests::list::follow_up::{Textures, frame_with_size};
    let (mut a, _, dir) = writing("signatures-dress");
    a.run("account.add", json!({"email": "riley@home.example", "password": "pw"}));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut tex = Textures::default();
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    let cases = [
        ("light", "en", false, (1500, 900)),
        ("dark", "en", true, (1500, 900)),
        ("french", "fr", false, (1500, 900)),
        ("hebrew", "he", false, (1500, 900)),
        ("small", "de", false, (700, 560)),
    ];
    for (name, lang, dark, size) in cases {
        a.ui.language = lang.into();
        set_current(Lang::from_code(lang).unwrap_or(Lang::EN));
        a.ui.dark = Some(dark);
        let mut shot = |a: &mut MailApp, what: &str| {
            for _ in 0..8 {
                frame_with_size(&ctx, a, &mut tex, vec![], None, size);
            }
            frame_with_size(&ctx, a, &mut tex, vec![], pictures.as_ref().map(|d| d.join(format!("signatures-{what}-{name}.png"))), size)
        };
        a.ui.dialog = None;
        // The dialog: the one written in HTML with its preview, one of words, and a question.
        a.act(crate::Action::EditSignature { account: "sample".into(), insert: true });
        let (told, _) = shot(&mut a, "html");
        for label in [tl!("Signature"), tl!("Account"), tl!("New messages"), tl!("Replies and forwards"), tl!("Name"), tl!("HTML code")] {
            assert!(told.iter().any(|t| t == label), "{name}: {label} said to a screen reader: {told:?}");
        }
        form(&mut a).at = 2;
        let (_, shapes) = shot(&mut a, "words");
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size.0 as f32, size.1 as f32));
        let save = shapes.iter().find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text() == tl!("Save and insert") => Some(t.galley.rect.translate(t.pos.to_vec2())),
            _ => None,
        });
        assert!(save.is_some_and(|r| screen.contains_rect(r)), "{name}: its buttons in the window: {save:?}");
        a.ui.dialog = None;
        // The menu, over a wide window's ribbon.
        if size.0 > 1000 {
            let wide = (2600, 900);
            let mut frame =
                |a: &mut MailApp, events: Vec<Event>, png: Option<std::path::PathBuf>| frame_with_size(&ctx, a, &mut tex, events, png, wide);
            for _ in 0..4 {
                frame(&mut a, vec![], None);
            }
            let (_, shapes) = frame(&mut a, vec![], None);
            let at = shapes.iter().rev().find_map(|s| match s {
                egui::Shape::Text(t) if t.galley.text() == tl!("Signature") => Some(t.galley.rect.translate(t.pos.to_vec2()).center()),
                _ => None,
            });
            let at = at.expect("the ribbon's button");
            let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            frame(&mut a, vec![Event::PointerMoved(at)], None);
            frame(&mut a, vec![press(true)], None);
            frame(&mut a, vec![press(false)], None);
            for _ in 0..6 {
                frame(&mut a, vec![], None);
            }
            let (told, _) = frame(&mut a, vec![], pictures.as_ref().map(|d| d.join(format!("signatures-menu-{name}.png"))));
            assert!(told.iter().any(|t| t == "Holiday") && told.iter().any(|t| t == crate::i18n::tc("signature", "None")), "{name}: {told:?}");
            frame(&mut a, vec![key(Key::Escape, Modifiers::NONE)], None);
        }
    }
    set_current(Lang::EN);
    let _ = std::fs::remove_dir_all(dir);
}

/// File › Options › Mail opens them, on the first account's.
#[test]
fn the_options_open_the_signatures() {
    use crate::tests::list::follow_up::{Textures, frame_with_size};
    let (mut a, ctx, dir) = writing("signatures-options");
    a.session.compose = None;
    a.ui.backstage = Some(crate::backstage::Backstage::at(crate::backstage::Page::Options, "mail"));
    let tall = egui::vec2(1300.0, 3000.0);
    if let Some(d) = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from) {
        let ctx = egui::Context::default();
        let mut tex = Textures::default();
        for _ in 0..4 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, (1300, 3000));
        }
        frame_with_size(&ctx, &mut a, &mut tex, vec![], Some(d.join("signatures-options.png")), (1300, 3000));
    }
    let at = settled_text_at(&ctx, &mut a, "Signatures…", tall).expect("the button");
    click_at(&ctx, &mut a, at, 1, tall);
    assert_eq!(form(&mut a).entry().map(|e| e.name.clone()), Some("Work".into()));
    let _ = std::fs::remove_dir_all(dir);
}
