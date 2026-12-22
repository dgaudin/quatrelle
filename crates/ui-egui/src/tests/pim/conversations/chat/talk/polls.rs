// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: polls in a Talk conversation: the card, the window that makes one, the question
//! before one is ended.

use super::*;

/// A message that is only a poll is its question in the conversation, on one line.
#[test]
fn a_poll_shows_its_question() {
    let (mut a, dir, _) = talk_app("talk-poll-card");
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 100)], vec![]);
    open(&mut a, "r1");
    let poll = Attachment::Poll { id: "7".into(), question: "Which day\u{202E}\nfor the roof?".into() };
    messages(&mut a, "r1", vec![ChatMessage { attachments: vec![poll], ..from("r1", 5, super::super::user("bob", "Bruno Modèle"), "") }]);
    let ctx = egui::Context::default();
    let seen = texts(&ctx, &mut a);
    assert!(seen.iter().any(|(t, _)| t == "Which day for the roof?"), "{seen:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// What the worker and the engine say of a poll is said in the interface's language; any other
/// word is never drawn.
#[test]
fn what_is_said_of_a_poll_is_translated() {
    use quatrelle_engine::model::pim::talk::{POLL_SAID, VOICE_KEPT};
    for why in POLL_SAID.into_iter().chain([VOICE_KEPT]) {
        assert_eq!(crate::panes::talk::why_text(why), why);
    }
    assert_eq!(crate::panes::talk::why_text("a server's own words"), "Talk stopped: try again later");
}
