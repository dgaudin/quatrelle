// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Enter in the box: what's written, with its files and pictures, as a message's params
//! ([`message`]), handed to the engine ([`send`]) or, in the new conversation's box, to its pane
//! ([`create`]). An edit goes in `editing.rs`, a private reply in `reply.rs`.

use egui::Ui;

use super::*;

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

/// What's written sent with its files and pictures, when it can go ([`message`]): the box emptied,
/// the keyboard kept. Otherwise it stays.
pub(super) fn send(
    ui: &Ui,
    d: &mut ChatDraft,
    id: egui::Id,
    (service, chat): (Service, &str),
    full: bool,
    reply: &mut Option<(String, String)>,
    acts: &mut Vec<Action>,
) {
    let Some(mut params) = message(d, full) else { return };
    params.insert("chat".into(), json!(chat));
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
