// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: files dropped on a conversation (Talk's and Teams'), and what Ctrl+V puts in the box:
//! files copied in the file manager, whose names come as text beside them, a picture, or text, which
//! is always pasted as text.

use super::*;
use crate::conversations::TeamsAct;
use crate::tests::pim::conversations::chat::{TEAMS_LINK, chat_app, group_row};

const DROP: &str = "Drop to add them to your message";

/// Held over the window, the conversation's edge says what letting go does; let go, they are chips,
/// once, and nothing is sent.
#[test]
fn files_dropped_wait_in_the_box() {
    let mut r = Rig::new("talk-drop");
    let paths = files(&r.dir, &["plan.pdf", "roof.jpg"]);
    let seen = r.hold_files(&paths);
    assert!(seen.iter().any(|(t, _)| t == DROP), "{seen:?}");
    assert!(held(&r.a).1.is_empty(), "nothing before they're let go");
    let mut dropped = paths.clone();
    dropped.push(PathBuf::from("no/full/path.txt"));
    r.drop_files(&dropped);
    assert_eq!(held(&r.a).1, ["plan.pdf", "roof.jpg"]);
    assert!(!r.sees(DROP) && r.sent.is_empty());
    // The words are typed at once.
    r.frame(vec![Event::Text("Both".into())]);
    assert_eq!(r.enter(), [("talk.sendFiles", json!({"chat": r1(), "text": "Both", "paths": named(&paths)}))]);
}

/// Under a window open over the conversation, nothing is taken.
#[test]
fn files_dropped_under_a_window_are_not_taken() {
    let mut r = Rig::new("talk-drop-under");
    let paths = files(&r.dir, &["plan.pdf"]);
    r.a.ui.conversations.sound.asking = Some(crate::conversations::writing::voice::Voice::Kept(9));
    r.texts();
    r.drop_files(&paths);
    assert!(held(&r.a).1.is_empty());
    r.a.ui.conversations.sound.asking = None;
    r.texts();
    r.drop_files(&paths);
    assert_eq!(held(&r.a).1, ["plan.pdf"]);
}

/// Teams' box takes a drop as Talk's does; the files copied and pasted there are still their names.
#[test]
fn teams_takes_files_dropped() {
    let (a, dir, _) = chat_app("teams-drop", group_row(), TEAMS_LINK, vec![]);
    let mut r = Rig::new("teams-drop-desk");
    let _ = std::fs::remove_dir_all(std::mem::replace(&mut r.dir, dir));
    r.a = a;
    r.a.services = Box::new(Desktop(r.desk.clone()));
    let paths = files(&r.dir, &["plan.pdf"]);
    assert!(r.hold_files(&paths).iter().any(|(t, _)| t == DROP));
    r.drop_files(&paths);
    let parts = |r: &Rig| r.a.ui.conversations.drafts.get(CHAT).map(|d| d.parts.len());
    assert_eq!(parts(&r), Some(1));
    r.desk.borrow_mut().files = paths.clone();
    r.write("See ");
    r.frame(vec![Event::Paste("/home/ana/plan.pdf".into())]);
    r.frame(vec![]);
    assert_eq!(r.a.ui.conversations.drafts.get(CHAT).map(|d| d.text.as_str()), Some("See /home/ana/plan.pdf"));
    assert_eq!((r.desk.borrow().reads, r.sent.len()), (0, 0));
}

/// Files copied in the file manager: their names, pasted as text beside them, don't go in the box.
#[test]
fn files_copied_are_pasted_as_files() {
    let mut r = Rig::new("talk-paste-files");
    let paths = files(&r.dir, &["plan.pdf", "roof.jpg"]);
    r.write("Here: ");
    r.desk.borrow_mut().files = paths.clone();
    r.frame(vec![Event::Paste(named(&paths).join("\n")), Event::Text("both".into())]);
    r.frame(vec![]);
    assert_eq!(held(&r.a), ("Here: both".to_string(), vec!["plan.pdf".to_string(), "roof.jpg".into()]));
    assert!(r.sent.is_empty());
}

/// Text is pasted as text, where the caret is, before what came after it in the same frame: an Enter
/// right behind sends it whole.
#[test]
fn text_is_pasted_as_text() {
    let mut r = Rig::new("talk-paste-text");
    r.write("See ");
    r.frame(vec![
        Event::Text("page ".into()),
        Event::Paste("file:///home/ana/plan.pdf".into()),
        Event::Text("!".into()),
        key(Key::Enter, Modifiers::NONE),
    ]);
    r.frame(vec![]);
    r.frame(vec![]);
    let words: Vec<_> = r.sent.iter().map(|(id, p)| (*id, p["text"].as_str().unwrap_or_default().to_string())).collect();
    assert_eq!(words, [("talk.send", "See page file:///home/ana/plan.pdf!".to_string())]);
    assert_eq!((held(&r.a).0.as_str(), r.desk.borrow().reads), ("", 1));
}

/// Ctrl+Shift+V is the text alone, files there or not.
#[test]
fn pasting_the_text_alone_never_asks_for_files() {
    let mut r = Rig::new("talk-paste-plain");
    r.write("x");
    r.desk.borrow_mut().files = files(&r.dir, &["plan.pdf"]);
    let mut raw = RawInput { events: vec![key(Key::V, Modifiers::COMMAND | Modifiers::SHIFT)], ..Default::default() };
    crate::plain_paste_input(&r.ctx, &mut raw);
    r.input(raw);
    r.frame(vec![Event::Paste("/home/ana/plan.pdf".into())]);
    r.frame(vec![]);
    assert_eq!((held(&r.a), r.desk.borrow().reads), (("x/home/ana/plan.pdf".to_string(), vec![]), 0));
    // The next is a paste as any other.
    r.frame(vec![Event::Paste("/home/ana/plan.pdf".into())]);
    r.frame(vec![]);
    assert_eq!(held(&r.a), ("x/home/ana/plan.pdf".to_string(), vec!["plan.pdf".to_string()]));
}

/// Files copied with no text beside them (Windows): egui says nothing, the window finds out, for the
/// box that has the keyboard only.
#[test]
fn a_paste_egui_says_nothing_of_is_found_out() {
    let mut r = Rig::new("talk-paste-unseen");
    r.desk.borrow_mut().files = files(&r.dir, &["plan.pdf"]);
    r.desk.borrow_mut().unseen = true;
    r.frame(vec![]);
    assert!(held(&r.a).1.is_empty(), "the keyboard is elsewhere");
    r.write("Here");
    r.desk.borrow_mut().unseen = true;
    r.frame(vec![]);
    r.frame(vec![]);
    assert_eq!(held(&r.a), ("Here".to_string(), vec!["plan.pdf".to_string()]));
    // Another conversation's box, never drawn as the one with the keyboard, gets nothing.
    open(&mut r.a, "r2");
    r.a.ui.conversations.drafts.clear();
    r.frame(vec![]);
    r.desk.borrow_mut().unseen = true;
    r.frame(vec![]);
    assert!(r.a.ui.conversations.drafts.values().all(|d| d.parts.is_empty()));
}

/// "Paste" in the box's own menu asks too, for a clipboard with files alone.
#[test]
fn paste_in_the_menu_takes_the_files() {
    let mut r = Rig::new("talk-paste-menu");
    r.write("Here");
    r.desk.borrow_mut().files = files(&r.dir, &["plan.pdf"]);
    for _ in 0..4 {
        r.window(vec![]);
    }
    let words = r.window(vec![]);
    let at = words.iter().find(|(t, _)| t == "Here").expect("the words").1.center();
    let press = |pos, button, pressed| Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
    for (pos, button) in [(at, egui::PointerButton::Primary), (at, egui::PointerButton::Secondary)] {
        for events in [vec![Event::PointerMoved(pos)], vec![press(pos, button, true)], vec![press(pos, button, false)], vec![]] {
            r.window(events);
        }
    }
    let menu = r.window(vec![]);
    let paste = menu.iter().find(|(t, _)| t == "Paste").unwrap_or_else(|| panic!("{menu:?}")).1.center();
    for events in [
        vec![Event::PointerMoved(paste)],
        vec![press(paste, egui::PointerButton::Primary, true)],
        vec![press(paste, egui::PointerButton::Primary, false)],
    ] {
        r.window(events);
    }
    r.window(vec![]);
    assert_eq!(held(&r.a), ("Here".to_string(), vec!["plan.pdf".to_string()]));
}

/// A picture pasted is a file of the user's own, a chip as the others, sent with them in the order
/// they came; its cross removes the file.
#[test]
fn a_picture_pasted_goes_as_a_file() {
    let mut r = Rig::new("talk-paste-picture");
    let paths = files(&r.dir, &["plan.pdf"]);
    r.write("Look");
    let shot = || Event::PasteImage(std::sync::Arc::new(egui::ColorImage::filled([4, 3], egui::Color32::RED)));
    r.frame(vec![shot()]);
    r.a.act(Action::Teams(TeamsAct::Files { chat: r1(), paths: paths.clone() }));
    let pasted = r.draft().parts[0].path.clone();
    assert!(pasted.starts_with(&r.dir) && pasted.exists());
    assert_eq!(r.enter(), [("talk.sendFiles", json!({"chat": r1(), "text": "Look", "paths": named(&[pasted.clone(), paths[0].clone()])}))]);
    assert!(pasted.exists(), "the worker reads it when its turn comes");
    r.frame(vec![shot()]);
    r.frame(vec![]);
    let name = held(&r.a).1.remove(0);
    let again = r.draft().parts[0].path.clone();
    r.click(&format!("Remove: {name}"));
    assert!(held(&r.a).1.is_empty() && !again.exists());
}
