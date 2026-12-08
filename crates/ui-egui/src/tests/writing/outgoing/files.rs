// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a file of the message being written opens, as one in a message read does (asked
//! first when it can act by itself).

use super::*;

/// Services that remember the files handed to their app.
struct Opened(std::rc::Rc<std::cell::RefCell<Vec<std::path::PathBuf>>>);

impl crate::Services for Opened {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    fn open_path(&mut self, path: &std::path::Path) -> Result<(), String> {
        self.0.borrow_mut().push(path.to_path_buf());
        Ok(())
    }
}

/// Upstream #77ad7279f: a file of the message being written opens as one in a message read does:
/// a double-click on its chip, or Open in its right-click menu (a click on one did nothing: only
/// its × took a click).
#[test]
fn a_file_of_the_message_written_opens() {
    let (mut a, dir) = app("compose-file-opens");
    let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    a.services = Box::new(Opened(opened.clone()));
    a.ui.has_files = true;
    a.session.prefs.new_mail_window = false;
    let ctx = egui::Context::default();
    let size = egui::vec2(1280.0, 800.0);
    frame_sized(&ctx, &mut a, vec![], size);
    a.run("mail.new", json!({}));
    a.run("compose.attach", json!({"name": "plan.txt", "data": b"The plan".to_vec()}));
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, vec![], size);
    }
    let shapes = frame_shapes(&ctx, &mut a, vec![], size);
    let chip = shapes
        .iter()
        .find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text().starts_with("plan.txt") => Some(t.galley.rect.translate(t.pos.to_vec2())),
            _ => None,
        })
        .expect("the file's chip");
    // A double-click on it opens it in its app.
    click_at(&ctx, &mut a, chip.center(), 2, size);
    {
        let handed = opened.borrow();
        assert_eq!(handed.len(), 1, "one file handed to its app: {handed:?}");
        assert_eq!(std::fs::read(&handed[0]).unwrap(), b"The plan");
        assert!(handed[0].file_name().is_some_and(|n| n == "plan.txt"), "{:?}", handed[0]);
    }
    // Open in its right-click menu does the same.
    let press = |pressed| Event::PointerButton { pos: chip.center(), button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
    for _ in 0..20 {
        frame_sized(&ctx, &mut a, vec![], size);
    }
    frame_sized(&ctx, &mut a, vec![Event::PointerMoved(chip.center())], size);
    frame_sized(&ctx, &mut a, vec![press(true)], size);
    frame_sized(&ctx, &mut a, vec![press(false)], size);
    let shapes = frame_shapes(&ctx, &mut a, vec![], size);
    let open = text_at(&shapes, tl!("Open")).expect("Open in the menu");
    click_at(&ctx, &mut a, open, 1, size);
    assert_eq!(opened.borrow().len(), 2, "opened from the menu too");
    let _ = std::fs::remove_dir_all(dir);
}

/// A page, a document with macros or a file whose name says nothing, among the files of the
/// message being written (a forward's, from its sender), asks first, as one in a message read
/// does: nothing is handed to another program before the question's Open. A text file opens
/// straight away.
#[test]
fn a_risky_file_of_the_message_written_asks_before_it_opens() {
    use quatrelle_engine::mime::OpenRisk;
    let (mut a, dir) = app("compose-file-risky");
    let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    a.services = Box::new(Opened(opened.clone()));
    a.ui.has_files = true;
    a.session.prefs.new_mail_window = false;
    let ctx = egui::Context::default();
    let size = egui::vec2(1280.0, 800.0);
    frame_sized(&ctx, &mut a, vec![], size);
    a.run("mail.new", json!({}));
    for name in ["page.html", "budget.docm", "lisezmoi", "notes.txt"] {
        a.run("compose.attach", json!({"name": name, "data": b"<script>alert(1)</script>".to_vec()}));
    }
    let id = a.session.compose.as_ref().map(|c| c.id).expect("a message being written");
    for (i, file, why) in [(0, "page.html", OpenRisk::WebPage), (1, "budget.docm", OpenRisk::Macros), (2, "lisezmoi", OpenRisk::Unknown)] {
        a.ui.dialog = None;
        a.act(crate::Action::ForCompose(id, Box::new(crate::Action::OpenComposeAttachment(i))));
        assert!(opened.borrow().is_empty(), "{file} handed over unasked: {:?}", opened.borrow());
        match &a.ui.dialog {
            Some(Dialog::RiskyComposeAttachment { compose, index, name, risk }) => {
                assert_eq!((*compose, *index, name.as_str(), *risk), (id, i, file, why));
            }
            other => panic!("{file} asked: {other:?}"),
        }
    }
    // The question's Open: the file asked about goes to its program.
    let at = settled_text_at(&ctx, &mut a, "Open", size).expect("the question's Open");
    click_at(&ctx, &mut a, at, 1, size);
    assert!(a.ui.dialog.is_none(), "answered: {:?}", a.ui.dialog);
    {
        let handed = opened.borrow();
        assert_eq!(handed.len(), 1, "the file asked about, handed over: {handed:?}");
        assert!(handed[0].file_name().is_some_and(|n| n == "lisezmoi"), "{:?}", handed[0]);
    }
    // A text file is no risk: no question.
    a.act(crate::Action::ForCompose(id, Box::new(crate::Action::OpenComposeAttachment(3))));
    assert!(a.ui.dialog.is_none(), "no question for a text file: {:?}", a.ui.dialog);
    assert!(opened.borrow().last().is_some_and(|p| p.ends_with("notes.txt")), "{:?}", opened.borrow());
    let _ = std::fs::remove_dir_all(dir);
}
