// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A thread being begun ([`begin`]): its title typed over the box ([`field`]), then what the box holds
//! goes with it ([`way`]), and comes back with it when it is refused ([`put_back`]). Neither in a thread
//! nor in an answer: of a title and a quote, the one asked for last stays.
//!
//! The title has the keyboard first; Enter gives it to the box, whose Enter sends; Esc, or the cross,
//! lets the thread go and keeps the message. What can't begin one says why under the box and stays in
//! it: a title missing or too long (never cut unsaid), a time chosen (it is begun now), a file with
//! words or with others (each would begin a thread of its own).

use egui::{Align, Key, Layout, Modifiers, RichText, Sense, Ui, vec2};
use quatrelle_engine::model::pim::talk::{THREAD_LONG_TITLE, thread_title};
use serde_json::{Map, Value, json};

use super::super::ConversationsUi;
use super::super::writing::{ChatDraft, draft};
use crate::icons::{self, Icon};
use crate::theme::Tokens;
use crate::{i18n, widgets};

/// "Start a thread…" in conversation `chat`: its box asks for a title, with the keyboard; the list of
/// threads, which may have the messages' place, is put away.
pub(crate) fn begin(c: &mut ConversationsUi, chat: &str) {
    c.threads.listed = None;
    ask(draft(c, chat));
}

/// The box of `d` asks for the title of a thread, with the keyboard.
pub(in super::super) fn ask(d: &mut ChatDraft) {
    d.title.get_or_insert_default();
    d.titling = false;
}

/// The field's id, by its draft's key.
fn title_id(key: &str) -> egui::Id {
    egui::Id::unique(("thread-title", key))
}

/// Whether the title over the box of key `key` has the keyboard: Esc is its own then.
pub(in super::super) fn has_keyboard(ctx: &egui::Context, key: &str) -> bool {
    ctx.memory(|m| m.has_focus(title_id(key)))
}

/// Why `title` can't be one, in the interface's words.
fn why_not(title: &str) -> Option<&'static str> {
    match thread_title(title) {
        Ok(_) => None,
        Err(THREAD_LONG_TITLE) => Some(tl!("A thread title is at most 200 characters")),
        Err(_) => Some(tl!("Give the thread a title")),
    }
}

/// The field of the title over the box of `d` (of key `key`), while a thread is being begun; `d.title`
/// is `None` again once it is dropped. `reply`: the message answered.
pub(in super::super) fn field(ui: &mut Ui, t: &Tokens, d: &mut ChatDraft, key: &str, reply: &mut Option<(String, String)>) {
    let Some(mut title) = d.title.take() else {
        d.titling = false;
        return;
    };
    if reply.is_some() && d.titling {
        return;
    }
    *reply = None;
    let id = title_id(key);
    let mut dropped = has_keyboard(ui.ctx(), key) && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    let (toward, away) = (Layout::left_to_right(Align::Center), Layout::right_to_left(Align::Center));
    let (toward, away) = if i18n::current().rtl() { (away, toward) } else { (toward, away) };
    let size = vec2(ui.available_width(), 28.0);
    let typed = ui.allocate_ui_with_layout(size, toward, |ui| {
        let (r, _) = ui.allocate_exact_size(vec2(16.0, 28.0), Sense::hover());
        icons::paint(ui.painter(), icons::centered(r, 16.0), Icon::Threads, t.accent);
        ui.with_layout(away, |ui| {
            dropped |= widgets::bar_icon_button(ui, Icon::Close, "Cancel", t).clicked();
            let hint = tl!("Thread title");
            let r = ui.add(egui::TextEdit::singleline(&mut title).id(id).hint_text(hint).desired_width(ui.available_width()));
            r.widget_info(|| {
                let mut info = egui::WidgetInfo::text_edit(true, "", &title, hint);
                info.label = Some(hint.to_string());
                info
            });
            r
        })
        .inner
    });
    let typed = typed.inner;
    if typed.changed() {
        d.unsay();
    }
    // Too long is said as it is typed; missing, only once it is to be sent.
    if let Some(why) = why_not(&title).filter(|_| !title.trim().is_empty()) {
        ui.label(RichText::new(why).size(12.5).color(t.danger));
    }
    ui.add_space(4.0);
    if dropped {
        d.titling = false;
        d.unsay();
        d.focus_box();
        ui.ctx().request_repaint();
        return;
    }
    if typed.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
        d.focus_box();
        ui.ctx().request_repaint();
    } else if !d.titling {
        typed.request_focus();
        ui.ctx().request_repaint();
    }
    // Esc is told to the field, which lets the thread go: egui would only take the keyboard away.
    if typed.has_focus() {
        let filter = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: true, ..Default::default() };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
    }
    d.titling = true;
    d.title = Some(title);
}

/// What `params`, a message's (`text`, `mentions`; the files are `d.parts`), are asked with to begin the
/// thread called `d.title`, and the verb that asks it: `startThread`, or `attach` for one file alone.
/// None, and why said under the box, when it can't go so. Called only with a title. `quiet`: it is to
/// notify no one, which only a file can.
pub(in super::super) fn way(d: &mut ChatDraft, mut params: Map<String, Value>, quiet: bool) -> Option<(&'static str, Map<String, Value>)> {
    let typed = d.title.clone().unwrap_or_default();
    let Ok(title) = thread_title(&typed) else {
        // The keyboard goes back to it.
        d.titling = false;
        d.refuse(why_not(&typed).unwrap_or_default());
        return None;
    };
    if d.go.is_some() {
        d.refuse(tl!("A thread can't be started later"));
        return None;
    }
    let verb = match (d.parts.as_slice(), d.text.trim().is_empty()) {
        ([], _) if quiet => {
            d.refuse(tl!("A thread can't be started without notifying anyone"));
            return None;
        }
        ([], _) => "startThread",
        ([file], true) => {
            params.clear();
            params.insert("path".into(), json!(file.path.to_string_lossy()));
            "attach"
        }
        _ => {
            d.refuse(tl!("A thread starts with a message, or with one file alone"));
            return None;
        }
    };
    params.insert("title".into(), json!(title));
    Some((verb, params))
}

/// The title of what was refused, back over the box unless another is being typed.
pub(in super::super) fn put_back(d: &mut ChatDraft, params: &Value) {
    let title = params.get("title").and_then(Value::as_str).map(str::to_string);
    if d.title.is_none() && title.is_some() {
        // The box keeps the keyboard: why is said under it.
        d.titling = true;
        d.title = title;
    }
}
