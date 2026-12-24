// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Signature on the message's ribbon (Include, on the Message and Insert tabs): the named
//! signatures, the one in the message marked; one picked takes its place, or goes in at the
//! cursor when there's none; none; and the signatures to edit.

use quatrelle_engine::{NamedSignature, mime::QuoteWords};

use super::*;

/// How wide the menu gets: a long name is cut, its whole shown on hover with its words.
const MENU_W: f32 = 320.0;

pub(in crate::rich_edit) fn menu(ui: &mut Ui, c: &Compose, signatures: &[NamedSignature], words: &QuoteWords, acts: &mut Vec<Action>) {
    ui.set_max_width(MENU_W);
    let there = c.signature_there(words);
    let mut line = |ui: &mut Ui, on: bool, name: &str, about: Option<String>, pick: Option<&str>| {
        let mut r = ui.add(egui::Button::selectable(on, name).wrap_mode(egui::TextWrapMode::Truncate));
        if let Some(about) = about {
            r = r.on_hover_text(about);
        }
        if r.clicked() {
            acts.push(Action::ChooseSignature(pick.map(str::to_string)));
            ui.close();
        }
    };
    egui::ScrollArea::vertical().id_salt("signatures").max_height(360.0).show(ui, |ui| {
        for s in signatures {
            let first: String = s.text.chars().filter(|c| *c != PICTURE).take(200).collect();
            line(ui, there == Some(s.id.as_str()), &s.name, Some(format!("{}\n{}", s.name, first.trim())), Some(&s.name));
        }
    });
    line(ui, there.is_none(), crate::i18n::tc("signature", "None"), None, None);
    ui.separator();
    if ui.button(tl!("Signatures…")).clicked() {
        acts.push(Action::EditSignature { account: c.account.clone(), insert: true });
        ui.close();
    }
}
