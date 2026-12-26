// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The rules' part of what the window does: the question a rules command asks before mail leaves
//! by itself (`dialogs/organize/rule_ask.rs`), and the notifications rules show.

use super::*;
use crate::dialogs::RuleAsk;

impl MailApp {
    /// Opens the question rules command `id`, run with `params`, answered with, when it asks one;
    /// whether it did. A rule's form it was asked from comes back on a no.
    pub(crate) fn ask_about_rules(&mut self, id: &str, params: &Value, answer: &Value) -> bool {
        let Some(mut ask) = RuleAsk::from_answer(id, params, answer) else { return false };
        ask.back = self.ui.dialog.take_if(|d| matches!(d, Dialog::EditRule(_))).map(Box::new);
        self.dialog_over_its_list(Dialog::RuleAsk(Box::new(ask)));
        true
    }

    /// The question answered with a yes: done, or asked again when it would now do more.
    pub(super) fn agree_rules(&mut self, ask: RuleAsk) {
        let then = ask.then_run();
        match ask.agreed(&mut self.session) {
            Ok(Some(again)) => self.dialog_over_its_list(Dialog::RuleAsk(Box::new(again))),
            Ok(None) => {
                if let Some(run) = then {
                    self.run("rules.run", run);
                }
            }
            Err(e) => self.refused(&e),
        }
    }

    /// The notifications rules asked for. The system keeps those it shows: an account kept online
    /// only names neither sender nor subject there, nor does anyone who turned the text off.
    pub(super) fn announce_rules(&mut self) {
        for a in self.session.take_rule_alerts() {
            let private = self.session.account(&a.message.account).is_some_and(|x| x.config.keeps_online());
            let (title, body) = if private {
                (tl!("New message").to_string(), tl!("Open Quatrelle to read it.").to_string())
            } else if self.session.prefs.notifying.mail_text {
                let subject = if a.subject.is_empty() { tl!("(no subject)") } else { a.subject.as_str() };
                (a.text, tf!("{who}: {text}", who = a.from, text = subject))
            } else {
                (a.text, a.from)
            };
            let buttons = if private { Vec::new() } else { self.note_buttons(&a.message) };
            self.services.notify_mail(&MailNote {
                title: new_mail::said(&title),
                body: new_mail::said(&body),
                opens: Some(a.message),
                buttons,
                discreet: !self.session.prefs.notifying.mail_text,
                sound: self.session.prefs.notify_sound,
            });
        }
    }
}
