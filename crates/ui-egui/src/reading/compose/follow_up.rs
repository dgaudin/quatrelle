// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Follow up while writing (adapted from upstream d2f0df6, issue #297), as Outlook's Follow Up
//! in a message window flags a message for its sender: once it's sent, its copy in Sent Items is
//! flagged so (due on its day, reminding when asked), until a reply marks it complete.

use quatrelle_engine::model::organize::sent_follow_up::SentFollowUp;

use super::*;

/// What following up a message being written does.
pub(crate) fn follow_up_about() -> &'static str {
    tl!("Flag it in Sent Items to follow up: a reply to it marks it complete")
}

/// The button's label: Follow up, with the day it's due once one is chosen.
pub(crate) fn follow_up_label(c: &quatrelle_engine::Compose, clock: &dates::Clock) -> String {
    match c.follow_up.and_then(|f| f.due) {
        Some(d) if d == dates::today(clock) => tl!("Follow up · Due today").to_string(),
        Some(d) => tf!("Follow up · Due {date}", date = crate::i18n::date(&dates::day_label(d))),
        None => tl!("Follow up").to_string(),
    }
}

/// Follow up for the message being written, as the Follow Up menu flags a message: today,
/// tomorrow, this week, next week (each with its day) or no date, a day and reminder of its own
/// (Custom…, Add Reminder…), and Clear flag. The flag stays with its draft.
pub(crate) fn follow_up_menu(ui: &mut Ui, t: &Tokens, c: &mut quatrelle_engine::Compose, clock: &dates::Clock, acts: &mut Vec<Action>) {
    let reminder = c.follow_up.and_then(|f| f.reminder);
    let mut pick = |ui: &mut Ui, label: &str, due: Option<i64>| {
        let on = c.follow_up.is_some_and(|f| f.due == due);
        let clicked = ui
            .horizontal(|ui| {
                let r = ui.selectable_label(on, tl!(label));
                if let Some(d) = due {
                    ui.label(RichText::new(crate::i18n::date(&dates::day_label(d))).color(t.faint).small());
                }
                r.clicked()
            })
            .inner;
        if clicked {
            c.follow_up = Some(SentFollowUp { due, reminder });
            ui.close();
        }
    };
    for f in dates::FollowUp::ALL {
        pick(ui, f.label(), Some(f.due(clock)));
    }
    pick(ui, "No date", None);
    let custom = ui.button(tl!("Custom…")).clicked();
    let remind = ui.button(tl!("Add Reminder…")).clicked();
    if custom || remind {
        let form = crate::dialogs::FollowUpForm::for_compose(c, clock, custom);
        acts.push(Action::Dialog(crate::Dialog::FollowUp(Box::new(form))));
        ui.close();
    }
    if c.follow_up.is_some() {
        ui.separator();
        if ui.button(tl!("Clear flag")).clicked() {
            c.follow_up = None;
            ui.close();
        }
    }
}
