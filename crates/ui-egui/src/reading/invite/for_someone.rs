// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The card of a meeting's message received for someone else, whose delegate the user is: for
//! whom, with their whole address, before anything; how the meeting is in their calendar, and what
//! it overlaps there; and the answers, given in their name. Nothing of the user's own calendar is
//! said, and where it can't be answered from here, it says why.

use quatrelle_engine::model::job::{Principal, TheirMeeting};
use quatrelle_engine::{ForSomeone, Invite, Received};

use super::*;

/// The name of someone, cut when it's very long, never without their address, never cut.
pub(crate) fn whole_name(who: &Principal) -> String {
    if who.name.is_empty() || who.name.eq_ignore_ascii_case(&who.address) {
        who.address.clone()
    } else {
        format!("{} <{}>", widgets::shorten(&who.name, 80), who.address)
    }
}

/// The part of the card under the meeting's title and time, for a message that isn't surely the
/// user's own; whether the user's own card follows.
pub(super) fn whose_card(ui: &mut Ui, inv: &Invite, key: &MessageKey, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    let say = |ui: &mut Ui, text: String| {
        ui.add(egui::Label::new(RichText::new(text).color(t.text)).wrap());
    };
    match &inv.received {
        Received::Own => return true,
        // The user's own calendar has it: answered there, and said to be theirs.
        Received::Unknown { why, own: true } => {
            let error = crate::i18n::error(why);
            say(ui, tf!("The server couldn't be asked whom this was received for ({error}). An answer given here is your own.", error = error));
            ui.add_space(4.0);
            return true;
        }
        Received::Unknown { why, .. } if why.is_empty() => {
            say(ui, tl!("Quatrelle hasn't asked the server yet whom this was received for.").to_string());
            look_again(ui, t, acts);
        }
        Received::Unknown { why, own: false } => {
            say(ui, tf!("The server couldn't be asked whom this was received for: {error}", error = crate::i18n::error(why)));
            look_again(ui, t, acts);
        }
        Received::Asking => {
            ui.label(RichText::new(tl!("Asking the server whom this was received for…")).color(t.dim));
        }
        Received::NotHere { graph } => {
            let text = if *graph {
                tl!(
                    "Received for someone else, whose delegate you are. Microsoft 365 doesn't tell Quatrelle for whom, nor let it answer in their name: answer it in Outlook."
                )
            } else {
                tl!("Received for someone else, whom the server doesn't name: answer it in Outlook.")
            };
            say(ui, text.to_string());
        }
        Received::For(f) => {
            received_for(ui, &f.who, t);
            // Not from the organizer: said before anything can be answered.
            sent_by(ui, inv, t);
            match inv.method.as_str() {
                "REQUEST" => request(ui, inv, f, key, t, acts),
                method => {
                    if method == "CANCEL" {
                        ui.label(RichText::new(tl!("This event was cancelled.")).color(t.danger));
                    } else if let Some(who) = &inv.replier {
                        say(ui, guests_answer(who));
                    }
                    let line = tl!("Their calendar is changed by their server, or by them: Quatrelle does nothing to it from here.");
                    ui.add(egui::Label::new(RichText::new(line).color(t.dim)).wrap());
                }
            }
        }
    }
    false
}

fn received_for(ui: &mut Ui, who: &Principal, t: &Tokens) {
    let line = tf!("Received for {who}", who = whole_name(who));
    ui.add(egui::Label::new(RichText::new(line).font(theme::bold(13.0)).color(t.text)).wrap());
    ui.add_space(2.0);
}

/// Ask the server again: how the meeting is there now.
fn look_again(ui: &mut Ui, t: &Tokens, acts: &mut Vec<Action>) {
    ui.add_space(4.0);
    if widgets::pill_button(ui, Icon::Sync, "Look again", t).clicked() {
        acts.push(Action::Run("invite.lookAgain", json!({})));
    }
}

/// A request received for someone else: how it is in their calendar, and the answers in their name.
fn request(ui: &mut Ui, inv: &Invite, f: &ForSomeone, key: &MessageKey, t: &Tokens, acts: &mut Vec<Action>) {
    let line = |ui: &mut Ui, text: String, color: egui::Color32| {
        ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
    };
    if f.answering {
        return line(ui, tl!("Answering in their name…").to_string(), t.dim);
    }
    let why = match &f.meeting {
        None => return line(ui, tl!("Looking at their calendar…").to_string(), t.dim),
        Some(TheirMeeting::There { answer, overlaps }) => {
            let said = match answer.as_str() {
                "ACCEPTED" => Some(tl!("Accepted in their calendar.")),
                "TENTATIVE" => Some(tl!("Tentatively accepted in their calendar.")),
                "DECLINED" => Some(tl!("Declined in their calendar.")),
                _ => None,
            };
            if let Some(said) = said {
                line(ui, said.to_string(), t.text);
            }
            match overlaps {
                None => {}
                Some(0) => line(ui, tl!("It overlaps nothing in their calendar.").to_string(), t.dim),
                Some(1) => line(ui, tl!("It overlaps another meeting in their calendar.").to_string(), t.text),
                Some(n) => line(ui, tf!("It overlaps other meetings in their calendar: {n}", n = n), t.text),
            }
            let how = tl!("You answer in their name, and the organizer may see that you did. The meeting is in their calendar, not in yours.");
            line(ui, how.to_string(), t.dim);
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for (label, code, icon) in crate::pim_dialogs::ANSWERS {
                    let r = widgets::pill_button(ui, icon, label, t);
                    egui::Popup::menu(&r).show(|ui| {
                        let form = crate::pim_dialogs::AnswerForm::for_someone(key, &inv.event.summary, code, &f.who);
                        crate::pim_dialogs::answer_choices(ui, &form, false, acts);
                    });
                }
            });
            return;
        }
        Some(TheirMeeting::Cancelled) => tl!("The meeting was called off by its organizer.").to_string(),
        Some(TheirMeeting::NotThere) => tl!(
            "The meeting isn't in their calendar: it was declined or deleted there, or their server didn't put it there. It can't be answered from here."
        )
        .to_string(),
        Some(TheirMeeting::Another) => {
            tl!("The meeting in their calendar isn't the one this message shows: its time, its organizer or its version is another. It can't be answered from here.").to_string()
        }
        Some(TheirMeeting::NoAccess) => tl!("Their calendar doesn't open for you: they give that right, by making you an editor of it.").to_string(),
        Some(TheirMeeting::ReadOnly) => tl!("You may only read their calendar: to answer in it, they make you an editor of it.").to_string(),
        Some(TheirMeeting::Unread(why)) => tf!("Their calendar couldn't be looked at: {error}", error = crate::i18n::error(why)),
    };
    line(ui, why, t.danger);
    look_again(ui, t, acts);
}
