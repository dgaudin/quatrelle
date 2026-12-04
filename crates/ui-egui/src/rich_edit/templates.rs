// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! My templates (upstream issue #327) on the message's ribbon, in Include beside Signature (on
//! the Message and Insert tabs): each template by its title, put in at the cursor in place of
//! the selection as one step Undo takes back; a new one, from the selection when there is one;
//! and the templates to edit.

use quatrelle_engine::Template;

use super::*;

/// How wide the menu gets: a long title is cut, its whole shown on hover.
const MENU_W: f32 = 320.0;

/// A template's `text` and `styles` put in at the cursor, in place of the selection, as one step
/// Undo takes back: with its look, or (a message sent as plain text, a template with none) in
/// the look typing would take there. The text box has the keyboard again after it.
pub(crate) fn insert(ed: &mut Editor, c: &mut Compose, text: &str, styles: &Styles) {
    c.styles.fit(&c.body);
    let n = c.body.chars().count();
    let sel = ed.sel.start.min(n)..ed.sel.end.min(n);
    if c.plain || styles.is_plain() {
        let style = ed.typing.clone().unwrap_or_else(|| typing_style(&c.body, &c.styles, sel.start));
        replace(ed, c, sel, text, style);
    } else {
        ed.remember(c, sel.end);
        rich::splice(&mut c.body, &mut c.styles, sel.clone(), text, styles);
        let end = sel.start.saturating_add(text.chars().count());
        ed.sel = end..end;
        ed.typing = None;
    }
    ed.refocus = Some(ed.sel.clone());
}

/// The My templates menu: each template by its title (its first words on hover), then a new one
/// (from what's selected, when something is) and the templates to edit.
pub(super) fn menu(ui: &mut Ui, ed: &mut Editor, c: &mut Compose, templates: &[Template], sel: &Range<usize>, acts: &mut Vec<Action>) {
    ui.set_max_width(MENU_W);
    let mut chosen = None;
    egui::ScrollArea::vertical().id_salt("my-templates").max_height(360.0).show(ui, |ui| {
        for (i, tm) in templates.iter().enumerate() {
            let first: String = tm.text.chars().take(200).collect();
            if ui.add(egui::Button::new(tm.title.as_str()).wrap_mode(egui::TextWrapMode::Truncate)).on_hover_text(first).clicked() {
                chosen = Some(i);
                ui.close();
            }
        }
    });
    if templates.is_empty() {
        ui.add_enabled(false, egui::Button::new(tl!("No templates yet")));
    }
    ui.separator();
    let picked = !sel.is_empty() && c.body.chars().skip(sel.start).take(sel.end.saturating_sub(sel.start)).any(|ch| !ch.is_whitespace());
    let label = if picked { tl!("New template from the selection…") } else { tl!("New template…") };
    if ui.button(label).clicked() {
        let text = picked.then(|| Box::new(rich::slice(&c.body, &c.styles, sel.clone())));
        acts.push(Action::Templates { new: true, text });
        ui.close();
    }
    if ui.add_enabled(!templates.is_empty(), egui::Button::new(tl!("Edit templates…"))).clicked() {
        acts.push(Action::Templates { new: false, text: None });
        ui.close();
    }
    if let Some(tm) = chosen.and_then(|i| templates.get(i)) {
        let (text, styles) = tm.parts();
        insert(ed, c, &text, &styles);
    }
}
