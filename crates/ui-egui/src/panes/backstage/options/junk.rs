// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The File page: Options › Junk Email: the level of protection, the blocked and safe senders, the
//! safe recipients.

use quatrelle_engine::JunkLevel;

use super::*;

/// The levels, what each is called and what it does, said before it's chosen.
const LEVELS: [(JunkLevel, &str, &str); 4] = [
    (JunkLevel::None, "No filtering by Quatrelle", "Only mail from blocked senders goes to Junk Email."),
    (JunkLevel::Low, "Low", "Also the most obvious junk: mail your server marked as junk, and senders whose address imitates one you know."),
    (
        JunkLevel::High,
        "High",
        "Also mail from people you don't know that was sent in bulk or isn't addressed to you, and doubtful senders. Look in Junk Email from time to time: newsletters go there too.",
    ),
    (
        JunkLevel::Lists,
        "Safe lists only",
        "This files a lot of mail: everything goes to Junk Email except from people you know, safe senders and safe recipients. A first message from anyone new goes there.",
    ),
];

pub(super) fn junk(s: &Session, st: &UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let o = Rows(&t);
    o.group(
        ui,
        tl!("Junk Email protection"),
        Some(tl!("What Quatrelle sends to Junk Email by itself as mail arrives in the Inbox. Your mail server's own filter is not changed.")),
        &mut |ui| {
            for (level, title, about) in LEVELS {
                let on = s.prefs.junk_level == level;
                // The sentence is part of the choice: read out with it, and a click on it chooses.
                let mut job = egui::text::LayoutJob::default();
                job.append(
                    crate::i18n::tc("Junk level", title),
                    0.0,
                    egui::TextFormat { color: t.text, font_id: egui::TextStyle::Body.resolve(ui.style()), ..Default::default() },
                );
                job.append(
                    &format!("\n{}", tl!(about)),
                    0.0,
                    egui::TextFormat { color: t.faint, font_id: egui::TextStyle::Small.resolve(ui.style()), ..Default::default() },
                );
                if ui.add(egui::RadioButton::new(on, job)).clicked() && !on {
                    acts.push(Action::Run("junk.level", json!({"level": level.code()})));
                }
                ui.add_space(6.0);
            }
        },
    );
    // Junk Email: the blocked and safe senders, the safe recipients, each list with a box to add to it.
    for (list, title, about) in [
        ("blocked", "Blocked senders", "Mail from these addresses and domains goes to Junk Email as it arrives."),
        ("safe", "Safe senders", "Mail from these addresses and domains is never treated as junk, and its pictures load."),
        (
            "recipients",
            "Safe recipients",
            "Mail sent to these addresses is never treated as junk: the mailing lists you write to or are subscribed to.",
        ),
    ] {
        let entries = match list {
            "blocked" => &s.prefs.blocked_senders,
            "safe" => &s.prefs.safe_senders,
            _ => &s.prefs.safe_recipients,
        };
        o.group(ui, tl!(title), Some(tl!(about)), &mut |ui| {
            let id = egui::Id::unique(("junk-add", list));
            let mut text: String = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_default();
            let mut add = false;
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut text).hint_text(tl!("name@example.com or @example.com")).desired_width(320.0));
                add |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                add |= ui.add_enabled(!text.trim().is_empty(), egui::Button::new(tl!("Add"))).clicked();
            });
            if add && !text.trim().is_empty() {
                acts.push(Action::Run("junk.edit", json!({"list": list, "entry": text.trim()})));
                // One that can't be added stays to be corrected (the reason shows as a notice).
                if quatrelle_engine::junk_entry(&text).is_some() {
                    text.clear();
                }
            }
            ui.data_mut(|d| d.insert_temp(id, text));
            if entries.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new(if list == "recipients" { tl!("No recipients yet.") } else { tl!("No senders yet.") }).color(t.faint).small());
                ui.add_space(8.0);
            }
            // A long list is shown in part: the first ones, and how many more.
            for (i, who) in entries.iter().take(200).enumerate() {
                o.setting(ui, i == 0, who, None, &mut |ui| {
                    if ui.button(tl!("Remove")).clicked() {
                        acts.push(Action::Run("junk.edit", json!({"list": list, "entry": who, "on": false})));
                    }
                });
            }
            if entries.len() > 200 {
                ui.label(RichText::new(tf!("And {n} more", n = entries.len() - 200)).color(t.faint).small());
            }
        });
    }
}
