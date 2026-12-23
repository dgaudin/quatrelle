// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The window of a conversation's settings, for who moderates it (`talk.configure`): what the
//! conversation has and lets be changed (`Session::talk_rules`), each on a line of its own
//! (`rules/fields.rs`), changed at a click and shown changed once the server agrees; why one wasn't
//! is said on its line ([`super::rule_text`]). How long messages last comes first: it is what is
//! looked for here, and it is in sight whatever the window's height.
//!
//! Letting guests in is asked first, with the password they will need, and that question takes the
//! lines' place; a click that lands on its yes as it appears (the second of a double one on the
//! switch) does nothing. The name and the description are changed as they always were
//! (`talk.rename`, `talk.describe`).
//!
//! What is hostile here: the name is the conversation's, on one line and cut; the server's words
//! about a password are the only ones drawn, cleaned by the model and between quotes. A password is
//! typed in a box that keeps no copy, goes with its command alone, whose params are wiped once read,
//! and leaves the window as it goes.

use egui::{Color32, Key, Modifiers, RichText, Ui};
use quatrelle_engine::Session;
use quatrelle_engine::model::job::Secret;
use quatrelle_engine::model::pim::talk::{RuleKey, Rules};
use quatrelle_engine::model::pim::teams::one_line;
use serde_json::{Value, json};

use crate::dialogs::{button_row, buttons, title};
use crate::theme::Tokens;
use crate::{Action, Dialog, widgets};

mod fields;

pub(crate) use fields::lasting;

/// How wide the window is, inside: as wide as a dialog gets by itself, its buttons under its lines'
/// controls.
const WIDTH: f32 = 556.0;
/// The most characters of the name in the title.
const SAID: usize = 60;
/// How long after the question about guests appeared its yes isn't taken, in seconds.
const TOO_SOON: f64 = 0.4;

/// What the window holds.
#[derive(Clone, Debug, Default)]
pub struct RulesForm {
    /// The conversation (a row id), and its name.
    pub(crate) chat: String,
    pub(crate) name: String,
    /// Why what was asked wasn't taken before it went to the server.
    pub(crate) error: Option<String>,
    /// The setting asked for last: its line says that error.
    asked: Option<RuleKey>,
    /// The name and the description being written, each with what it was.
    title: Written,
    about: Written,
    /// The question about guests is shown, since when (the window's clock, in seconds).
    pub(crate) opening: bool,
    opening_since: Option<f64>,
    /// The password being typed, on its line or in the question.
    pub(crate) password: Option<Secret>,
    /// When the waiting room ends, being typed: a day and a time.
    pub(crate) until: Option<(String, String)>,
}

/// A text being changed: as it is written, and as the conversation has it.
#[derive(Clone, Debug, Default)]
struct Written {
    text: String,
    was: Option<String>,
}

impl Written {
    /// What the conversation has now takes the place of a text that wasn't touched.
    fn follow(&mut self, now: &str) {
        if self.was.as_deref() == Some(now) {
            return;
        }
        if self.was.as_ref().is_none_or(|was| *was == self.text) {
            self.text = now.to_string();
        }
        self.was = Some(now.to_string());
    }

    fn changed(&self) -> bool {
        self.was.as_ref().is_some_and(|was| was.trim() != self.text.trim())
    }
}

impl RulesForm {
    /// Setting `key` asked for, by `params` (the conversation is added).
    fn ask(&mut self, key: RuleKey, mut params: Value, acts: &mut Vec<Action>) {
        params["chat"] = json!(self.chat);
        (self.error, self.asked) = (None, Some(key));
        acts.push(Action::Run("talk.configure", params));
    }
}

/// The engine told whose settings the window shows, at every wake: closed, or not on the screen
/// (minimized, no frame is drawn), a refusal is said by a notification.
pub(crate) fn each_wake(s: &mut Session, ui: &crate::UiState, ctx: &egui::Context) {
    let seen = ctx.input(|i| i.viewport().visible() != Some(false));
    let shown = match &ui.dialog {
        Some(Dialog::TalkRules(f)) if seen => Some(f.chat.as_str()),
        _ => None,
    };
    s.talk_rules_window(shown);
}

/// What opens the window for conversation `chat`; nothing where there is nothing to change.
pub(crate) fn open(s: &Session, chat: &str) -> Option<Action> {
    let name = one_line(&s.talk_chats.row(chat)?.name);
    let any = s.talk_rules(chat).any();
    any.then(|| Action::Dialog(Dialog::TalkRules(Box::new(RulesForm { chat: chat.to_string(), name, ..RulesForm::default() }))))
}

/// The window; whether it stays open.
pub(crate) fn draw(ui: &mut Ui, f: &mut RulesForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    let wide = WIDTH.min(ui.ctx().content_rect().width() - 60.0).max(280.0);
    ui.set_width(wide);
    escape(ui, f);
    let rules = s.talk_rules(&f.chat);
    let Some(room) = s.talk_chats.room(&f.chat) else {
        // Gone, or its account stopped: nothing typed is kept.
        (f.opening, f.password, f.until) = (false, None, None);
        title(ui, t, &tf!("Settings of “{name}”", name = widgets::shorten(&f.name, SAID)));
        if let Some(why) = &f.error {
            note(ui, why, t.danger);
        }
        note(ui, tl!("This conversation is no longer there"), t.danger);
        return button_row(ui, |ui| !ui.button(tl!("Close")).clicked());
    };
    f.name = one_line(&room.name);
    if f.opening && fields::can(&rules, RuleKey::Guests) && s.talk_rule_going(&f.chat).is_none() {
        question(ui, f, &rules, t, acts);
        return true;
    }
    if std::mem::take(&mut f.opening) {
        f.password = None;
    }
    f.opening_since = None;
    title(ui, t, &tf!("Settings of “{name}”", name = widgets::shorten(&f.name, SAID)));
    fields::lines(ui, f, s, room, &rules, t, acts);
    button_row(ui, |ui| !ui.button(tl!("Close")).clicked())
}

/// Esc, before the dialog has it: a menu open closes by itself, the question is a no, what is being
/// typed on a line is let go of; else the window closes.
fn escape(ui: &Ui, f: &mut RulesForm) {
    let pressed = ui.input(|i| i.key_pressed(Key::Escape)) && !egui::Popup::is_any_open(ui.ctx());
    if pressed && (f.opening || f.password.is_some() || f.until.is_some()) {
        (f.opening, f.password, f.until) = (false, None, None);
        ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    }
}

/// The question about letting guests in: what it does, and the password they will need, which the
/// server may want.
fn question(ui: &mut Ui, f: &mut RulesForm, rules: &Rules, t: &Tokens, acts: &mut Vec<Action>) {
    let now = ui.input(|i| i.time);
    let first = f.opening_since.is_none();
    let since = *f.opening_since.get_or_insert(now);
    title(ui, t, &tf!("Settings of “{name}”", name = widgets::shorten(&f.name, SAID)));
    note(ui, tl!("Anyone with the link will be able to join, with no account."), t.text);
    ui.add_space(6.0);
    let label = ui.label(tl!("Password")).id;
    let typed = f.password.get_or_insert_with(super::room_password);
    let r = fields::password_box(ui, typed, f32::INFINITY).labelled_by(label);
    if first {
        r.request_focus();
    }
    let missing = rules.password_needed && typed.0.is_empty();
    if rules.password_needed {
        note(ui, tl!("This server wants a password here"), if missing { t.warn } else { t.dim });
    }
    let (yes, no) = buttons(ui, t, "Open to guests", !missing);
    if yes && now - since >= TOO_SOON {
        let mut params = json!({"guests": true});
        if let Some(p) = f.password.take().filter(|p| !p.0.is_empty()) {
            params["password"] = json!(p.0.as_str());
        }
        f.opening = false;
        f.ask(RuleKey::Guests, params, acts);
    } else if no {
        (f.opening, f.password) = (false, None);
    }
}

/// A line of the window, as long as it needs.
fn note(ui: &mut Ui, text: &str, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text).size(12.5).color(color)).wrap());
}
