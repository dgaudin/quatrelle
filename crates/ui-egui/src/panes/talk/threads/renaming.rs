// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The window "Rename the thread" (`talk.renameThread`): its title, checked as the engine does before
//! it can be asked, then waited for. Refused, it says why and keeps what was typed; it closes once the
//! thread has its new title, or when it is no longer known.
//!
//! What is hostile here: the title it begins with is a stranger's, already on one line and cut; why the
//! server refused is one of Quatrelle's own sentences ([`why_text`](super::super::why_text)).

use egui::{RichText, Ui, vec2};
use quatrelle_engine::Session;
use quatrelle_engine::model::pim::talk::{THREAD_TITLE, thread_title};
use quatrelle_engine::model::pim::teams::ThreadSummary;
use serde_json::json;

use crate::dialogs::{buttons, title};
use crate::theme::Tokens;
use crate::{Action, Dialog};

/// The widest it is laid out: a dialog's own width, so its field ends where its buttons do.
const WIDEST: f32 = 560.0;

/// What the window holds.
#[derive(Clone, Debug, Default)]
pub struct ThreadTitle {
    /// The conversation (a row id) and the thread, by its first message's id.
    pub(crate) chat: String,
    pub(crate) thread: String,
    /// The title as it was, and as it is typed.
    was: String,
    pub(crate) title: String,
    pub(crate) error: Option<String>,
    /// "Rename" was clicked, and how it went isn't known.
    pub(crate) asked: bool,
}

/// What opens the window for `thread` of conversation `chat`.
pub(crate) fn open(chat: &str, thread: &ThreadSummary) -> Action {
    let was = thread.title.clone().unwrap_or_default();
    let form = ThreadTitle { chat: chat.to_string(), thread: thread.root.clone(), title: was.clone(), was, ..ThreadTitle::default() };
    Action::Dialog(Dialog::TalkThread(Box::new(form)))
}

/// How the last one asked goes: whether the window is done with.
fn renamed(f: &mut ThreadTitle, s: &Session) -> bool {
    if !f.asked {
        return false;
    }
    let here = |row: &str, root: i64| row == f.chat && root.to_string() == f.thread;
    let t = &s.talk_chats.threads;
    // Refused before it went: said by the window's `set_error`.
    if f.error.is_some() {
        f.asked = false;
        return false;
    }
    if t.going.as_ref().is_some_and(|(_, row, root)| here(row, *root)) {
        return false;
    }
    if let Some((.., why)) = t.refused.as_ref().filter(|(row, root, _)| here(row, *root)) {
        f.error = Some(super::super::why_text(why));
        f.asked = false;
        return false;
    }
    true
}

/// The window; whether it stays open.
pub(crate) fn draw(ui: &mut Ui, f: &mut ThreadTitle, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    // Its title, once it is said again, takes the place of the one typed.
    if renamed(f, s) {
        return false;
    }
    ui.set_width(ui.available_width().min(WIDEST));
    title(ui, t, "Rename the thread");
    let label = tl!("Thread title");
    let field = egui::TextEdit::singleline(&mut f.title)
        .char_limit(THREAD_TITLE)
        .desired_width(f32::INFINITY)
        .min_size(vec2(0.0, 28.0))
        .margin(egui::Margin::symmetric(8, 5))
        .hint_text(label);
    let r = ui.add_enabled(!f.asked, field);
    r.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::TextInput, !f.asked, label);
        info.current_text_value = Some(f.title.clone());
        info
    });
    if ui.memory(|m| m.focused().is_none()) {
        r.request_focus();
    }
    if r.changed() {
        f.error = None;
    }
    let typed = thread_title(&f.title);
    let (said, color) = match (&f.error, &typed) {
        (Some(why), _) => (why.clone(), t.danger),
        _ if f.asked => (tl!("Sending…").to_string(), t.dim),
        (None, Err(why)) => (tl!(*why).to_string(), t.dim),
        (None, Ok(_)) => (tl!("The thread is renamed for everyone in this conversation").to_string(), t.dim),
    };
    ui.add(egui::Label::new(RichText::new(said).color(color).small()).wrap());
    let new = typed.ok().filter(|new| *new != f.was && !f.asked);
    let (ok, cancel) = buttons(ui, t, "Rename", new.is_some());
    if let (true, Some(new)) = (ok, new) {
        (f.error, f.asked) = (None, true);
        acts.push(Action::Run("talk.renameThread", json!({"chat": f.chat, "thread": f.thread, "title": new})));
    }
    !cancel
}
