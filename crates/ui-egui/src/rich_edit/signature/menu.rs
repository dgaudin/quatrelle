// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Signature on the message's ribbon (Include, on the Message and Insert tabs): the named
//! signatures, the one in the message marked; one picked takes its place, or goes in at the
//! cursor when there's none; none; and the signatures to edit.

use quatrelle_engine::{NamedSignature, mime::QuoteWords};

use super::*;

/// How wide the menu gets: a long name is cut, its whole shown on hover with its words.
const MENU_W: f32 = 320.0;

/// What was found when the menu opened: the pass it was last drawn in, the message as it was then
/// (its signature, how long its text), and the signature that stands in it.
#[derive(Clone)]
struct Found {
    pass: u64,
    of: (String, usize),
    there: Option<String>,
}

/// The id of the signature that stands in `c`, looked for once, as the menu opens: the text is
/// compared with the signature line by line, too long to do again at every frame.
fn there(ui: &Ui, c: &Compose, words: &QuoteWords) -> Option<String> {
    let ctx = ui.ctx();
    let (id, pass) = (egui::Id::unique(("signature-there", c.id)), ctx.cumulative_pass_nr());
    let of = (c.signature_id.clone(), c.body.len());
    let kept = ctx.data(|d| d.get_temp::<Found>(id)).filter(|f| f.of == of && f.pass.saturating_add(1) >= pass);
    let there = kept.map_or_else(|| c.signature_there(words).map(str::to_string), |f| f.there);
    ctx.data_mut(|d| d.insert_temp(id, Found { pass, of, there: there.clone() }));
    there
}

pub(in crate::rich_edit) fn menu(ui: &mut Ui, c: &Compose, signatures: &[NamedSignature], words: &QuoteWords, acts: &mut Vec<Action>) {
    ui.set_max_width(MENU_W);
    let there = there(ui, c, words);
    let mut line = |ui: &mut Ui, on: bool, name: &str, about: Option<&NamedSignature>, pick: Option<&str>| {
        let mut r = ui.add(egui::Button::selectable(on, name).wrap_mode(egui::TextWrapMode::Truncate));
        if let Some(s) = about {
            // Its words are read from its code: only once they're to be shown.
            r = r.on_hover_ui(|ui| {
                let first: String = s.words().chars().take(200).collect();
                ui.label(format!("{}\n{first}", s.name));
            });
        }
        if r.clicked() {
            acts.push(Action::ChooseSignature(pick.map(str::to_string)));
            ui.close();
        }
    };
    egui::ScrollArea::vertical().id_salt("signatures").max_height(360.0).show(ui, |ui| {
        for s in signatures {
            line(ui, there.as_deref() == Some(s.id.as_str()), &s.name, Some(s), Some(&s.name));
        }
    });
    line(ui, there.is_none(), crate::i18n::tc("signature", "None"), None, None);
    ui.separator();
    if ui.button(tl!("Signatures…")).clicked() {
        acts.push(Action::EditSignature { account: c.account.clone(), insert: true });
        ui.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Looked for as the menu opens, not at every frame it's open; again once it opens again, or
    /// once another signature is put in.
    #[test]
    fn the_signature_there_is_looked_for_once() {
        let ctx = egui::Context::default();
        let words = QuoteWords::default();
        let with =
            Compose { id: 1, body: "Hi\n\nRiley\nStudio".into(), signature: "Riley\nStudio".into(), signature_id: "s1".into(), ..Default::default() };
        // As long, without it: what's found says whether the text was looked at again.
        let without = Compose { body: "Hi\n\nabcde\nfghijk".into(), ..with.clone() };
        assert_eq!(with.body.len(), without.body.len());
        let frame = |c: Option<&Compose>| {
            let mut found = None;
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| found = c.and_then(|c| there(ui, c, &words)));
            out.textures_delta.clear();
            found
        };
        assert_eq!(frame(Some(&with)).as_deref(), Some("s1"));
        for _ in 0..5 {
            assert_eq!(frame(Some(&without)).as_deref(), Some("s1"), "open: not looked for again");
        }
        frame(None);
        frame(None);
        assert_eq!(frame(Some(&without)), None, "opened again");
        let other = Compose { signature_id: "s2".into(), ..with.clone() };
        assert_eq!(frame(Some(&other)).as_deref(), Some("s2"), "another put in");
    }
}
