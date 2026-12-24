// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the typeface and colour messages are written in (File › Options › Mail): what's
//! typed has them wherever the text says nothing, and no longer than the writer wants.

use super::*;
use crate::rich_edit::{Editor, Op, apply};

const BLUE: [u8; 3] = [0x00, 0x20, 0x60];

fn typed(a: &MailApp, words: &str) -> (Option<String>, Option<[u8; 3]>) {
    let c = a.session.compose.as_ref().expect("a message is written");
    let at = c.body.find(words).and_then(|b| c.body.get(..b)).map(|p| p.chars().count()).expect(words);
    let s = c.styles.style(at);
    (s.font, s.color)
}

/// What's typed into a new message has the look chosen, on its first line, on a new line and once
/// everything was taken out; Automatic and another typeface change it, Clear goes back to it.
#[test]
fn what_is_typed_has_the_look_chosen() {
    let (mut a, dir) = app("look-typed");
    a.session.prefs.new_mail_window = false;
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.run("options.writingLook", json!({"font": "Georgia", "color": "#002060"}));
    a.run("mail.new", json!({}));
    a.run("compose.update", json!({"to": "ann@x.example", "subject": "Plan"}));
    frame(&ctx, &mut a, vec![]);
    let id = crate::rich_edit::body_id(a.session.compose.as_ref().unwrap());
    ctx.memory_mut(|m| m.request_focus(id));
    frame(&ctx, &mut a, vec![]);
    for e in ["Hello", "\n", "again"] {
        let e = if e == "\n" { key(Key::Enter, Modifiers::NONE) } else { egui::Event::Text(e.into()) };
        frame(&ctx, &mut a, vec![e]);
    }
    let want = (Some("Georgia".to_string()), Some(BLUE));
    assert_eq!((typed(&a, "Hello"), typed(&a, "again")), (want.clone(), want.clone()));

    // The ribbon's choices on some of it, then Clear.
    let mut c = a.session.compose.clone().unwrap();
    let mut ed = Editor::new(c.id);
    ed.sel = 0..5;
    apply(&mut ed, &mut c, Op::Color(None));
    apply(&mut ed, &mut c, Op::Font(None));
    apply(&mut ed, &mut c, Op::Bold);
    assert_eq!((c.styles.style(0).font, c.styles.style(0).color), (None, None), "Automatic is no colour");
    ed.sel = 0..5;
    apply(&mut ed, &mut c, Op::Clear);
    assert_eq!(c.styles.style(0), c.typed, "back to the look the message is written in");
    // Everything taken out, typed anew.
    let n = c.body.chars().count();
    ed.sel = 0..n;
    apply(&mut ed, &mut c, Op::Insert(String::new()));
    let mut ed = Editor::new(c.id);
    apply(&mut ed, &mut c, Op::Insert("Anew".into()));
    assert_eq!((c.body.as_str(), c.styles.style(0)), ("Anew", c.typed.clone()));
    let _ = std::fs::remove_dir_all(dir);
}

/// File › Options › Mail shows the look and, once replies have their own, theirs.
#[test]
fn the_options_show_both_looks() {
    let (mut a, dir) = app("look-options");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.run("options.writingLook", json!({"font": "Garamond", "size": 14}));
    crate::tests::tour::open_at(&mut a, crate::backstage::Page::Options, "mail");
    // Tall enough for the whole page to be drawn.
    let shown = |a: &mut MailApp| {
        let shapes = frame_shapes(&ctx, a, vec![], egui::vec2(1100.0, 3000.0));
        let texts = shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = s { Some(t.galley.text().to_string()) } else { None });
        texts.collect::<Vec<_>>().join("\n")
    };
    shown(&mut a);
    let page = shown(&mut a);
    assert!(page.contains("Font for new messages") && page.contains("Garamond"), "{page}");
    assert!(!page.contains("Font for replies and forwards"), "{page}");
    a.run("options.writingLook", json!({"for": "reply", "same": false}));
    shown(&mut a);
    assert!(shown(&mut a).contains("Font for replies and forwards"));
    assert_eq!(a.session.prefs.writing_look(true).font.as_deref(), Some("Garamond"), "from what it was");
    let _ = std::fs::remove_dir_all(dir);
}
