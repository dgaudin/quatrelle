// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Enter in the box: what's written, with its files and pictures, as a message's params
//! ([`message`]), handed to the engine ([`send`]) or, in the new conversation's box, to its pane
//! ([`create`]). An edit goes in `editing.rs`, a private reply in `reply.rs`.

use std::collections::HashSet;

use egui::Ui;

use super::*;
use crate::reading::when_menu;

/// How what is written goes can be chosen in the box (the clock's menu, what it says over the text):
/// said once it is.
const WRITTEN: bool = false;

/// How what is written in each conversation goes, chosen once for it and kept until Quatrelle closes.
#[derive(Clone, Debug, Default)]
pub(crate) struct Sendings {
    /// The conversations (their ids) where what is sent notifies no one.
    pub(crate) silent: HashSet<String>,
}

impl Sendings {
    /// Whether what is sent to `chat` notifies no one: a text, files and voice messages alike.
    pub(crate) fn quiet(&self, chat: &str) -> bool {
        self.silent.contains(chat)
    }
}

/// Whether the clock's button is there: in a Talk conversation that takes messages sent later.
pub(super) fn has_clock(s: &Session, chat: &str) -> bool {
    WRITTEN && s.talk_can_schedule(chat)
}

/// The clock's button beside the emoji one: when what is written goes, chosen in the mail's own menu
/// ([`when_menu`]).
pub(super) fn clock(s: &Session, ui: &mut Ui, t: &Tokens, d: &mut ChatDraft, chat: &str) {
    let r = widgets::bar_icon_button(ui, Icon::DelayDelivery, "Send later", t);
    let menu = egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    menu.show(|ui| when_menu(ui, t, egui::Id::unique(("talk-send-later", chat)), &mut d.go, &s.clock));
}

/// What the engine or the server refused of what was written, back in the box with how it was to go:
/// the words and the files are back in it already (`params.rs`).
pub(super) fn put_back(_d: &mut ChatDraft, _params: &Value) {}

/// What's written as a message's params, when there's something to send (judged on what would be
/// sent: spaces, blank lines or control characters alone are nothing; files alone are a message),
/// it isn't too long and the outbox has room: the text, its bold and italic, and the people
/// @mentioned as `mentions`, the files as `files` and the pictures as `pictures` (their paths),
/// when there are.
pub(super) fn message(d: &ChatDraft, full: bool) -> Option<Map<String, Value>> {
    if d.too_long || full {
        return None;
    }
    let typed = d.typed();
    if teams_compose_typed(&typed).0.blocks.is_empty() && d.parts.is_empty() {
        return None;
    }
    let (files, pictures) = attach::paths(&d.parts);
    let mut params = Map::new();
    params.insert("text".into(), json!(typed.text));
    params.insert("bold".into(), pairs(&typed.bold));
    params.insert("italic".into(), pairs(&typed.italic));
    let lists = [("mentions", mention_pairs(&typed.mentions)), ("files", json!(files)), ("pictures", json!(pictures))];
    for (k, list) in lists.into_iter().filter(|(_, l)| l.as_array().is_some_and(|l| !l.is_empty())) {
        params.insert(k.into(), list);
    }
    Some(params)
}

/// Enter in the new conversation's box: with no one picked, the box says so; else what's written,
/// when it can go ([`message`]), asked for as the conversation's first message, and kept.
pub(super) fn create(d: &mut ChatDraft, who: Option<&mut Who>, full: bool, acts: &mut Vec<Action>) {
    let Some(n) = who else { return };
    if n.no_one() {
        d.said = Some(Refusal::NoOne);
    } else if let Some(message) = message(d, full) {
        d.said = None;
        n.send(message, acts);
    }
}

/// What's written sent with its files and pictures, when it can go ([`message`]), nobody notified when
/// `quiet`: the box emptied, the keyboard kept. Otherwise it stays.
pub(super) fn send(
    ui: &Ui,
    d: &mut ChatDraft,
    id: egui::Id,
    (service, chat, quiet): (Service, &str, bool),
    full: bool,
    reply: &mut Option<(String, String)>,
    acts: &mut Vec<Action>,
) {
    let Some(mut params) = message(d, full) else { return };
    params.insert("chat".into(), json!(chat));
    if quiet {
        params.insert("silent".into(), json!(true));
    }
    reply::attach(&mut params, reply);
    acts.extend(service.act("send", Value::Object(params)));
    d.text.clear();
    d.styles = Styles::default();
    d.mentions.clear();
    d.parts.clear();
    d.offer = None;
    d.sel = 0..0;
    d.changed();
    rich_edit::set_caret(ui.ctx(), id, 0, 0);
}
