// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a file of the message being written opens, as one in a message read does.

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
