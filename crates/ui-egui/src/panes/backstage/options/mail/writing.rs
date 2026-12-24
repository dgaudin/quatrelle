// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! File › Options › Mail: how messages are written unless said otherwise: the typeface, the size
//! and the colour of new messages, and of replies and forwards when they have their own
//! (`options.writingLook`); and what becomes of the original in a reply and in a forward
//! (`options.original`).

use quatrelle_engine::mime::rich::{DEFAULT_SIZE, SIZES};
use quatrelle_engine::{Original, WritingLook};

use super::*;
use crate::rich_edit::{COLORS, FMT_H, FONTS, color_button};

/// The rows of the look of what's written.
pub(super) fn look(ui: &mut Ui, s: &Session, t: &Tokens, acts: &mut Vec<Action>) {
    let label = tl!("Font for new messages");
    let about = tl!("What you type is written in it. Your signature and quoted messages keep their own look.");
    look_row(ui, t, label, Some(about), &s.prefs.writing_look(false), "new", acts);
    let label = tl!("Write replies and forwards in the same font");
    let same = s.prefs.defaults.reply.is_none();
    setting_row(ui, t, false, name(t, label), None, |ui| {
        let mut on = same;
        if widgets::switch(ui, t, &mut on, label).changed() {
            acts.push(Action::Run("options.writingLook", json!({"for": "reply", "same": on})));
        }
    });
    if !same {
        look_row(ui, t, tl!("Font for replies and forwards"), None, &s.prefs.writing_look(true), "reply", acts);
    }
}

/// One look: its typeface, its size and its colour.
fn look_row(ui: &mut Ui, t: &Tokens, label: &str, about: Option<&str>, now: &WritingLook, which: &'static str, acts: &mut Vec<Action>) {
    setting_row(ui, t, false, name(t, label), about.map(|a| note(t, a)), |ui| {
        ui.horizontal(|ui| {
            // In reading order, whichever end the row's controls are laid out from.
            let from_the_end = ui.layout().prefer_right_to_left() != crate::i18n::current().rtl();
            for part in if from_the_end { [2, 1, 0] } else { [0, 1, 2] } {
                let set = match part {
                    0 => font_box(ui, label, now, which),
                    1 => size_box(ui, label, now, which),
                    _ => color_button(ui, t, FMT_H, "A", now.color, &COLORS, "Automatic", "Font color")
                        .map(|c| ("color", c.map_or(json!(null), |c| json!(format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]))))),
                };
                if let Some((what, to)) = set {
                    acts.push(Action::Run("options.writingLook", json!({"for": which, what: to})));
                }
            }
        });
    });
}

type Set = Option<(&'static str, serde_json::Value)>;

fn font_box(ui: &mut Ui, label: &str, now: &WritingLook, which: &str) -> Set {
    let shown = now.font.as_deref().unwrap_or(FONTS[0]);
    let mut set = None;
    egui::ComboBox::from_id_salt(("writing-font", which))
        .width(130.0)
        .selected_text(shown)
        .show_ui(ui, |ui| {
            // One the settings have that isn't offered is in the list too.
            for f in now.font.as_deref().filter(|f| !FONTS.contains(f)).into_iter().chain(FONTS) {
                if ui.selectable_label(shown == f, f).clicked() && shown != f {
                    set = Some(("font", if f == FONTS[0] { json!(null) } else { json!(f) }));
                }
            }
        })
        .response
        .accessible_name(format!("{label}: {}", tl!("Font")));
    set
}

fn size_box(ui: &mut Ui, label: &str, now: &WritingLook, which: &str) -> Set {
    let shown = now.size.unwrap_or(DEFAULT_SIZE);
    let mut set = None;
    egui::ComboBox::from_id_salt(("writing-size", which))
        .width(56.0)
        .selected_text(shown.to_string())
        .show_ui(ui, |ui| {
            for z in SIZES {
                if ui.selectable_label(shown == z, z.to_string()).clicked() && shown != z {
                    set = Some(("size", json!(z)));
                }
            }
        })
        .response
        .accessible_name(format!("{label}: {}", tl!("Font size")));
    set
}

/// The signs offered before each line of an original in plain text.
const SIGNS: [&str; 4] = [">", ">>", "»", "|"];

/// The rows of what becomes of the original.
pub(super) fn original(ui: &mut Ui, s: &Session, t: &Tokens, acts: &mut Vec<Action>) {
    let d = &s.prefs.defaults;
    let (reply, forward) = (d.reply_original, d.forward_original);
    let about = tl!("A line goes down its side in a formatted message, a sign before each line in plain text.");
    let marked = [reply, forward].contains(&Original::Prefix);
    choice(ui, t, tl!("The original message in a reply"), "reply", &Original::ALL, reply, (reply == Original::Prefix).then_some(about), acts);
    let label = tl!("The original message in a forward");
    choice(ui, t, label, "forward", &Original::FORWARDED, forward, (forward == Original::Prefix).then_some(about), acts);
    if marked {
        let label = tl!("Sign before each line in plain text");
        setting_row(ui, t, false, name(t, label), None, |ui| {
            egui::ComboBox::from_id_salt("quote-sign")
                .width(60.0)
                .selected_text(d.sign())
                .show_ui(ui, |ui| {
                    for sign in Some(d.sign()).filter(|x| !SIGNS.contains(x)).into_iter().chain(SIGNS) {
                        if ui.selectable_label(sign == d.sign(), sign).clicked() && sign != d.sign() {
                            acts.push(Action::Run("options.original", json!({"sign": sign})));
                        }
                    }
                })
                .response
                .accessible_name(label);
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn choice(
    ui: &mut Ui,
    t: &Tokens,
    label: &str,
    which: &'static str,
    offered: &[Original],
    now: Original,
    about: Option<&str>,
    acts: &mut Vec<Action>,
) {
    setting_row(ui, t, false, name(t, label), about.map(|a| note(t, a)), |ui| {
        egui::ComboBox::from_id_salt(("original-in", which))
            .width(260.0)
            .selected_text(original_label(now))
            .show_ui(ui, |ui| {
                for o in offered {
                    if ui.selectable_label(*o == now, original_label(*o)).clicked() && *o != now {
                        acts.push(Action::Run("options.original", json!({which: o.code()})));
                    }
                }
            })
            .response
            // The setting's name is beside it in the row, which doesn't hand it on.
            .accessible_name(label);
    });
}

fn original_label(o: Original) -> &'static str {
    match o {
        Original::Include => tl!("Below what you write"),
        Original::Indent => tl!("Below, further in"),
        Original::Prefix => tl!("Below, marked down its side"),
        Original::Attach => tl!("Attached"),
        Original::Leave => tl!("Left out"),
    }
}
