// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A secret's box keeps nothing of what was typed in it; an ordinary masked box beside it, typed
//! the same way, is the witness that the probe sees what a history holds.

use egui::text_edit::TextEditState;

/// A box's undo history, as `TextEditState::undoer` gives it.
type TextEditUndoer = egui::util::undoer::Undoer<(egui::text::CCursorRange, String)>;

/// What the tests type: no one's password.
pub(crate) const TYPED: &str = "not-a-real-password";

/// What an undo history holds: the text of each of its undo points, newest first, and whether a
/// change is under way (its latest text kept where it can't be read back).
pub(crate) fn held(mut undoer: TextEditUndoer) -> (Vec<String>, bool) {
    let in_flux = undoer.is_in_flux();
    let mut texts = Vec::new();
    // Walked back from a state in none of them: each undo gives the point before.
    let mut at = (egui::text::CCursorRange::default(), "\u{1}".to_string());
    while let Some(point) = undoer.undo(&at).cloned() {
        if texts.len() > 64 {
            break;
        }
        texts.push(point.1.clone());
        at = point;
    }
    (texts, in_flux)
}

/// Types [`TYPED`] in a box, a secret's (`secret`) or an ordinary masked one, then leaves it alone
/// long enough for egui to make an undo point of it: what the box's state then holds.
fn typed_in(secret: bool) -> (Vec<String>, bool) {
    let ctx = egui::Context::default();
    let id = egui::Id::unique("secret-box-test");
    let mut text = String::new();
    let mut frame = |time: f64, events: Vec<egui::Event>| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 200.0))),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let edit = egui::TextEdit::singleline(&mut text).id(id);
            if secret {
                super::add(ui, edit, None);
            } else {
                ui.add(edit.password(true));
            }
        });
        out.textures_delta.clear();
    };
    frame(0.0, vec![]);
    ctx.memory_mut(|m| m.request_focus(id));
    frame(0.1, vec![]);
    for (n, c) in TYPED.chars().enumerate() {
        frame(0.2 + n as f64 * 0.05, vec![egui::Event::Text(c.to_string())]);
    }
    // Left alone past egui's second of quiet: the text becomes an undo point.
    frame(3.0, vec![]);
    frame(3.5, vec![]);
    assert_eq!(text, TYPED, "the box took what was typed");
    let state = TextEditState::load(&ctx, id).expect("the box's state");
    held(state.undoer())
}

#[test]
fn a_secrets_box_keeps_no_undo_history() {
    let (witness, _) = typed_in(false);
    assert!(witness.iter().any(|t| t == TYPED), "an ordinary box's history holds what was typed: {} points", witness.len());
    let (texts, in_flux) = typed_in(true);
    assert!(texts.is_empty() && !in_flux, "a secret's box kept {} undo points (under way: {in_flux})", texts.len());
}

/// Every masked box of the interface is a secret's box: none is made masked anywhere else (the
/// tests' own boxes aside, this witness's too).
#[test]
fn every_masked_box_is_a_secrets_box() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let here = src.join("look").join("secret_box.rs");
    let (mut folders, mut found, mut read) = (vec![src], Vec::new(), 0);
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).expect("the sources").flatten() {
            let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
            if path.is_dir() {
                if name != "tests" {
                    folders.push(path);
                }
            } else if name.ends_with(".rs") && name != "tests.rs" && path != here {
                read += 1;
                if std::fs::read_to_string(&path).expect("a source").contains(".password(") {
                    found.push(path.display().to_string());
                }
            }
        }
    }
    assert!(read > 100, "the sources weren't found: {read} files read");
    assert!(found.is_empty(), "a masked box made outside look/secret_box.rs: {found:?}");
}
