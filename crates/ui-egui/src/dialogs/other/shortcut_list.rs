// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! *Keyboard shortcuts* (File › Options › General, `help.keys`): every key of the window with what it
//! does, the user's own (`keymap.json`) in place of those they changed, found by a word or a key.

use quatrelle_engine::store::keymap::{Bound, Keymap};

use super::*;

/// The keys, listed as the window opens.
#[derive(Clone, Debug, Default)]
pub struct ShortcutList {
    filter: String,
    rows: Vec<Row>,
    /// Drawn already: its search had the keyboard as it opened.
    drawn: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    keys: String,
    /// What it does, translated.
    does: String,
    /// The user's own.
    own: bool,
}

/// The keys the window sees to itself, that no command has.
const WINDOWS_OWN: [(&str, &str); 3] = [("Mod+F1", "Collapse the ribbon (Ctrl+F1)"), ("Mod+P", "Print"), ("Alt", "Show the ribbon's letters")];

/// A key as the user reads it, in their language and as it's written on it: `Mod+Shift+Delete` is
/// Ctrl+Shift+Delete, Ctrl+Maj+Suppr in French, and Cmd for Ctrl on a Mac. Two keys pressed one
/// after the other stay apart (`G I`).
pub(crate) fn spelled(combo: &str) -> String {
    let one = |keys: &str| keys.split('+').map(key_name).collect::<Vec<_>>().join("+");
    combo.split(' ').map(one).collect::<Vec<_>>().join(" ")
}

fn key_name(key: &str) -> &str {
    use crate::i18n::tc;
    match key {
        "Mod" if cfg!(target_os = "macos") => "Cmd",
        "Mod" | "Ctrl" => tc("key", "Ctrl"),
        "Shift" => tc("key", "Shift"),
        "Delete" => tc("key", "Delete"),
        "Backspace" => tc("key", "Backspace"),
        "Insert" => tc("key", "Insert"),
        "Enter" => tc("key", "Enter"),
        "Escape" => tc("key", "Escape"),
        "Space" => tc("key", "Space"),
        "Home" => tc("key", "Home"),
        "End" => tc("key", "End"),
        "PageUp" => tc("key", "PageUp"),
        "PageDown" => tc("key", "PageDown"),
        "Up" => tc("key", "Up"),
        "Down" => tc("key", "Down"),
        "Left" => tc("key", "Left"),
        "Right" => tc("key", "Right"),
        "Plus" => "+",
        "Minus" => "-",
        "Equals" => "=",
        other => other,
    }
}

impl ShortcutList {
    pub(crate) fn new(s: &Session, keymap: &Keymap) -> ShortcutList {
        let reg = s.registry();
        let name = |id: &str| reg.get(id).map(|c| tl!(c.label).to_string()).unwrap_or_else(|| id.to_string());
        let mut rows = Vec::new();
        for (combo, bound) in keymap.singles().map(|(k, b)| (spelled(k), b)).chain(keymap.pairs().map(|(k, b)| (spelled(&k), b))) {
            if let Bound::Run { id, .. } = bound {
                rows.push(Row { keys: combo, does: name(id), own: true });
            }
        }
        rows.sort_by(|a, b| a.keys.cmp(&b.keys));
        for c in reg.all().iter().filter(|c| !c.shortcut.is_empty()) {
            // Less those the user's file gave another command, or took away.
            let left: Vec<String> = c.shortcut.split(" / ").filter(|k| keymap.key(k).is_none() && !keymap.begins_pair(k)).map(spelled).collect();
            if !left.is_empty() {
                rows.push(Row { keys: left.join(" / "), does: tl!(c.label).to_string(), own: false });
            }
        }
        for (keys, does) in WINDOWS_OWN {
            // Alt alone isn't the ribbon's on a Mac, nor in the browser.
            let here = !(keys == "Alt" && cfg!(any(target_os = "macos", target_arch = "wasm32")));
            if here && keymap.key(keys).is_none() {
                rows.push(Row { keys: spelled(keys), does: crate::key_tips::letters::bare(tl!(does)).to_string(), own: false });
            }
        }
        ShortcutList { filter: String::new(), rows, drawn: false }
    }
}

/// The window; `false` once it's closed.
pub(super) fn draw(ui: &mut Ui, list: &mut ShortcutList, t: &Tokens) -> bool {
    ui.set_width(460.0);
    title(ui, t, "Keyboard shortcuts");
    let r = ui.add(egui::TextEdit::singleline(&mut list.filter).hint_text(tl!("Search")).desired_width(f32::INFINITY));
    r.ctx.accesskit_node_builder(r.id, |n| n.set_label(tl!("Search")));
    if !std::mem::replace(&mut list.drawn, true) {
        r.request_focus();
    }
    let needle = list.filter.trim().to_lowercase();
    let found = |r: &&Row| needle.is_empty() || r.does.to_lowercase().contains(&needle) || r.keys.to_lowercase().contains(&needle);
    ui.add_space(6.0);
    egui::ScrollArea::vertical().max_height(400.0).auto_shrink([false, true]).show(ui, |ui| {
        egui::Grid::new("shortcut-list").num_columns(2).spacing(vec2(18.0, 5.0)).striped(true).show(ui, |ui| {
            for row in list.rows.iter().filter(found) {
                ui.add(egui::Label::new(RichText::new(&row.keys).font(theme::bold(13.0)).color(if row.own { t.accent } else { t.text })));
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&row.does).color(t.text));
                    if row.own {
                        ui.label(RichText::new(tl!("Your own")).small().color(t.dim));
                    }
                });
                ui.end_row();
            }
        });
    });
    close_row(ui)
}
