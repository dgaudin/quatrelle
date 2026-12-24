// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message sent again, or made the start of a new one: how the menus name it, and what's said
//! before it opens (someone else wrote it, its encryption doesn't come with it), as the engine
//! found it ([`AgainAsk`]).

use quatrelle_engine::AgainAsk;
use quatrelle_engine::model::MessageKey;

use super::*;

/// What's asked before message `key` is taken up by `command`, which then runs `confirmed`.
#[derive(Clone, Debug, PartialEq)]
pub struct AgainForm {
    command: &'static str,
    key: String,
    asks: Vec<AgainAsk>,
}

impl AgainForm {
    /// The question in what `command` answered, when it asks one.
    pub(crate) fn from_answer(command: &str, answer: &serde_json::Value) -> Option<AgainForm> {
        let command = [RESEND, AS_NEW].into_iter().find(|c| *c == command)?;
        let asks: Vec<AgainAsk> = serde_json::from_value(answer.get("ask")?.clone()).ok()?;
        Some(AgainForm { command, key: answer.get("key")?.as_str()?.to_string(), asks })
    }

    /// The message it's about.
    pub(crate) fn message(&self) -> Option<MessageKey> {
        MessageKey::from_id(&self.key)
    }
}

const RESEND: &str = "mail.resend";
const AS_NEW: &str = "mail.editAsNew";

/// The menus' item for message `key`: sent again when the user wrote it, else the start of a new
/// one. Its icon, its label (to translate), and what it does.
pub(crate) fn menu_item(s: &Session, key: &MessageKey) -> (Icon, &'static str, Action) {
    let params = json!({"key": key.to_id()});
    if s.sent_by_me(key) {
        (Icon::Send, "Send again…", Action::Run(RESEND, params))
    } else {
        (Icon::Edit, "Edit as new message…", Action::Run(AS_NEW, params))
    }
}

/// A sender on one line, without what turns its letters around.
fn said(who: &str) -> String {
    crate::panes::conversations::shared_name(&who.chars().take(200).collect::<String>())
}

pub(super) fn draw(ui: &mut Ui, f: &AgainForm, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(440.0);
    let theirs = f.asks.iter().any(|a| matches!(a, AgainAsk::NotYours { .. }));
    let crowd = f.asks.iter().any(|a| matches!(a, AgainAsk::People { .. }));
    let in_clear = f.asks.contains(&AgainAsk::NotEncrypted);
    let unsigned = f.asks.contains(&AgainAsk::NotSigned);
    title(ui, t, if theirs { "Start a new message from this one?" } else { "Open this message to send it again?" });
    let line = |ui: &mut Ui, text: String| {
        ui.add(egui::Label::new(RichText::new(text).color(t.text)).wrap());
        ui.add_space(4.0);
    };
    let warning = |ui: &mut Ui, text: &str| {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
            crate::icons::paint(ui.painter(), r, Icon::Warning, t.warn);
            ui.add(egui::Label::new(RichText::new(text).color(t.text)).wrap());
        });
        ui.add_space(4.0);
    };
    for ask in &f.asks {
        match ask {
            AgainAsk::NotYours { author, from } => {
                line(ui, tf!("This message is from {author}, not from one of your addresses.", author = said(author)));
                line(ui, tf!("The new one goes from you: {from}.", from = said(from)));
                if !crowd {
                    line(ui, tl!("It opens with the same recipients: take out anyone who shouldn't get it.").to_string());
                }
            }
            AgainAsk::People { count } => {
                line(ui, tf!("This message went to {n} people: they aren't taken up. Add the ones you want.", n = count));
            }
            AgainAsk::NotEncrypted => {
                warning(ui, tl!("This message was encrypted. The new one won't be: this account has nothing to encrypt it with."));
            }
            AgainAsk::NotSigned => line(ui, tl!("The digital signature on it doesn't come with the new message.").to_string()),
        }
    }
    let mut small = Vec::new();
    if in_clear || unsigned {
        small.push(tl!(
            "With a certificate or an OpenPGP key for the account (File › Info › Security), a message is signed or encrypted from its Options tab."
        ));
    }
    small.push(tl!("Nothing is sent until you press Send."));
    for text in small {
        ui.add(egui::Label::new(RichText::new(text).color(t.dim).small()).wrap());
    }
    // Losing the encryption: the safe answer is the default one.
    let (ok, cancel) = if in_clear { danger_buttons(ui, t, "Open", true) } else { buttons(ui, t, "Open", true) };
    if ok {
        acts.push(Action::Run(f.command, json!({"key": f.key, "confirmed": true})));
        return false;
    }
    !cancel
}
