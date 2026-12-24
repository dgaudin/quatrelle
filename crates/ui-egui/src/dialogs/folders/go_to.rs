// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! *Go to folder* (Ctrl+Y): the folders of every account, found by their names and opened. The
//! arrows go through them from the search's box, Enter opens the one picked (the first found).

use super::*;

/// The window's state.
#[derive(Clone, Debug, Default)]
pub struct GoTo {
    filter: String,
    /// The folder picked: its account and its path.
    chosen: Option<(String, String)>,
    /// It's to be scrolled into sight: picked by a key, or the folder open as the window opens.
    reveal: bool,
}

impl Dialog {
    /// Ctrl+Y: the folder shown is picked to begin with.
    pub fn go_to_folder(s: &Session) -> Dialog {
        let chosen = match &s.view {
            quatrelle_engine::View::Folder { account, folder } => Some((account.clone(), folder.clone())),
            _ => None,
        };
        Dialog::GoToFolder(GoTo { filter: String::new(), chosen, reveal: true })
    }
}

/// The window; `false` once it's done with.
pub(super) fn draw(ui: &mut Ui, s: &Session, t: &Tokens, acts: &mut Vec<Action>, form: &mut GoTo) -> bool {
    ui.set_width(340.0);
    title(ui, t, "Go to folder");
    // Up and Down go through the folders, before the box takes them for its text.
    let step = ui.input_mut(|i| {
        let down = i.count_and_consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown);
        let up = i.count_and_consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp);
        i64::try_from(down).unwrap_or(0).saturating_sub(i64::try_from(up).unwrap_or(0))
    });
    let r = ui.add(egui::TextEdit::singleline(&mut form.filter).hint_text(tl!("Search folders")).desired_width(f32::INFINITY));
    r.ctx.accesskit_node_builder(r.id, |n| n.set_label(tl!("Search folders")));
    r.request_focus();
    let needle = form.filter.trim().to_lowercase();
    let found = |f: &Folder| {
        let name = crate::i18n::folder(f);
        f.selectable
            && (needle.is_empty()
                || name.to_lowercase().contains(&needle)
                || quatrelle_engine::model::utf7::decode(&f.path).to_lowercase().contains(&needle))
    };
    let shown: Vec<(&quatrelle_engine::AccountState, Vec<&Folder>)> = s
        .accounts
        .iter()
        .map(|a| (a, a.folders.iter().filter(|f| found(f)).collect::<Vec<_>>()))
        .filter(|(_, folders)| !folders.is_empty())
        .collect();
    let rows: Vec<(&str, &str)> = shown.iter().flat_map(|(a, fs)| fs.iter().map(|f| (a.config.id.as_str(), f.path.as_str()))).collect();
    let at = |c: &Option<(String, String)>| c.as_ref().and_then(|(a, p)| rows.iter().position(|(x, y)| x == a && y == p));
    // What the search leaves out isn't opened unseen: the first one found is picked.
    if at(&form.chosen).is_none() || r.changed() && !needle.is_empty() {
        form.chosen = rows.first().map(|(a, p)| (a.to_string(), p.to_string()));
        form.reveal = true;
    }
    if step != 0 {
        let last = i64::try_from(rows.len()).unwrap_or(i64::MAX).saturating_sub(1).max(0);
        let now = at(&form.chosen).and_then(|i| i64::try_from(i).ok()).unwrap_or(0);
        let to = usize::try_from(now.saturating_add(step).clamp(0, last)).unwrap_or(0);
        form.chosen = rows.get(to).map(|(a, p)| (a.to_string(), p.to_string()));
        form.reveal = true;
    }
    let reveal = std::mem::take(&mut form.reveal);
    let mut twice = false;
    egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
        if shown.is_empty() {
            ui.label(RichText::new(tl!("No folder matches.")).color(t.dim));
        }
        for (i, (a, folders)) in shown.iter().enumerate() {
            if i > 0 {
                ui.add_space(6.0);
            }
            ui.label(RichText::new(a.shown_name()).strong().color(t.dim));
            for f in folders {
                let on = form.chosen.as_ref().is_some_and(|(x, p)| *x == a.config.id && *p == f.path);
                let r = ui.selectable_label(on, format!("{}{}", "    ".repeat(f.depth()), crate::i18n::folder(f)));
                if on && reveal {
                    r.scroll_to_me(None);
                    // The keyboard stays in the box: a screen reader is told of the row.
                    r.ctx.accesskit_node_builder(r.id, |n| n.set_live(egui::accesskit::Live::Polite));
                }
                if r.clicked() {
                    form.chosen = Some((a.config.id.clone(), f.path.clone()));
                }
                twice |= r.double_clicked();
            }
        }
    });
    let (ok, cancel) = buttons(ui, t, tl!("Open"), form.chosen.is_some());
    if let Some((account, folder)) = form.chosen.clone().filter(|_| ok || twice) {
        acts.push(Action::Run("view.mail", json!({})));
        acts.push(Action::Run("folder.open", json!({"account": account, "folder": folder})));
        return false;
    }
    !cancel
}
