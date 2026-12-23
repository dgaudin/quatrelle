// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: files sent together in a Talk conversation, and what is sent there without notifying
//! anyone.

use super::*;
use crate::conversations::TeamsAct;

/// Files of the test's, of a few bytes each, in a folder of its own.
fn files(dir: &std::path::Path, names: &[&str]) -> Vec<std::path::PathBuf> {
    names
        .iter()
        .map(|n| {
            let path = dir.join(n);
            std::fs::write(&path, b"a few bytes").unwrap();
            path
        })
        .collect()
}

/// A conversation where nobody is notified stays so, and the one beside it isn't: each text says how
/// it goes.
#[test]
fn a_text_goes_as_its_conversation_was_set_to() {
    let (mut a, dir, jobs) = capable("talk-send-quiet");
    let ctx = egui::Context::default();
    a.ui.conversations.sendings.silent.insert(r1());
    let write = |a: &mut MailApp, words: &str| {
        let hint = rect_of(&texts(&ctx, a), "Write a message").expect("the box").center();
        let press = |pressed| Event::PointerButton { pos: hint, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        for e in [Event::PointerMoved(hint), press(true), press(false), Event::Text(words.into()), key(Key::Enter, Modifiers::NONE)] {
            frame(&ctx, a, vec![e]);
        }
        frame(&ctx, a, vec![]);
    };
    write(&mut a, "quietly");
    open(&mut a, "r2");
    write(&mut a, "aloud");
    let sent: Vec<(String, bool)> = jobs
        .borrow()
        .iter()
        .filter_map(|j| match j {
            Job::Talk { job: talk::Job::Send { text, place, .. } } => Some((text.clone(), place.silent)),
            _ => None,
        })
        .collect();
    assert_eq!(sent, [("quietly".to_string(), true), ("aloud".to_string(), false)]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Files dropped on the conversation, or copied and pasted in its box, go with the message as those
/// picked do; and what wasn't taken of them comes back with its words.
#[test]
fn files_come_to_the_box_and_come_back_to_it() {
    let (mut a, dir, _) = capable("talk-send-files-back");
    let paths = files(&dir, &["plan.pdf", "roof.jpg"]);
    a.act(Action::Teams(TeamsAct::Files { chat: r1(), paths: paths.clone() }));
    assert_eq!(held(&a), (String::new(), vec!["plan.pdf".to_string(), "roof.jpg".into()]));
    a.ui.conversations.drafts.clear();

    // Another conversation opened meanwhile: the engine refuses, and nothing is lost.
    open(&mut a, "r2");
    let named: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    let params = json!({"chat": r1(), "paths": named, "text": "The @Bob plan", "mentions": [[4, 8, "bob"]]});
    a.act(Action::Run("talk.sendFiles", params.clone()));
    assert_eq!(held(&a), ("The @Bob plan".to_string(), vec!["plan.pdf".to_string(), "roof.jpg".into()]));
    let d = a.ui.conversations.drafts.get(&r1()).unwrap();
    assert_eq!((d.said(), d.mentions.len()), (Some("These files couldn't be shared"), 1));
    // Without a word, the files alone, before what was written since.
    let mut alone = params;
    alone.as_object_mut().unwrap().retain(|k, _| matches!(k.as_str(), "chat" | "paths"));
    a.ui.conversations.drafts.clear();
    a.act(Action::Run("talk.sendFiles", alone));
    assert_eq!(held(&a), (String::new(), vec!["plan.pdf".to_string(), "roof.jpg".into()]));
    let _ = std::fs::remove_dir_all(dir);
}
