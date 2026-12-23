// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The threads of the open Talk conversation in a column at the right of its messages: one open, or
//! their list (`conversations/threads.rs` draws them). In a pane too narrow for both, the column takes
//! the messages' place, but not while a voice message is recorded there, and the engine is told: the
//! conversation isn't seen then, or, while the microphone has the place, the thread. It is as wide as
//! the user made it, where the messages keep room to be read. It is closed by its cross, by its arrow
//! when it is alone, by Esc, and with the conversation it is for; and by what was shared, opened after
//! it (`one_beside` in `talk.rs`: one column at a time).
//!
//! The keyboard goes to the box of a thread the user opens, wherever it was clicked, and back to the
//! conversation's when the thread is closed ([`ran`]); never for a command that isn't theirs (an
//! agent's), since what they are typing for everyone would go in the thread. Esc in the thread's box
//! while it holds something leaves the box; the next closes the column.
//!
//! What was being written in the box of a thread that is no longer there goes in its conversation's, which
//! says so, as soon as that one is empty ([`each_wake`]): no other box would show it.
//!
//! Those the user follows are at the head of the list of conversations (`threads/followed.rs`), and
//! one is renamed in a window (`threads/renaming.rs`); the bell of one and its menu are in
//! `conversations/menus/thread.rs`.

use egui::{Align, Layout, Ui};
use quatrelle_engine::model::pim::teams::{ChatRow, short_line};
use quatrelle_engine::{ChatActionId, Module, Session};
use serde_json::{Value, json};

use super::Beside;
use crate::icons::Icon;
use crate::panes::conversations::{self, ChatView, ConversationsUi, Pane, Reader, Reading, keyboard_to, thread_draft};
use crate::{Action, UiState, i18n, theme, widgets};

pub(crate) mod followed;
pub(crate) mod renaming;

/// How wide the column is at first and may be, and the narrowest pane that has room for it beside the
/// messages (what it leaves them is `conversations::thread_widths`').
const WIDTH: f32 = 380.0;
const WIDTHS: std::ops::RangeInclusive<f32> = 320.0..=640.0;
const BOTH: f32 = 760.0;
/// The most characters of a conversation's name and of a thread's title in a notice.
const NAMED: usize = 60;
/// The column's name among the panes whose width is kept.
const PANE: &str = "talk-threads";

/// What the window keeps of the column, and of the list of those followed.
#[derive(Clone, Debug, Default)]
pub(crate) struct ColumnUi {
    /// The pane has no room for both, as it was last drawn: the column has the messages' place.
    pub(crate) alone: bool,
    /// It has no room for both, and a voice message is recorded in the conversation: no thread is drawn.
    hidden: bool,
    /// The box of the open thread had the keyboard as it was last drawn, and held something.
    writing: bool,
    /// What was just opened from the keyboard takes it at its first control ([`first`]).
    pub(crate) to_first: bool,
}

/// `r`, the first control of what was just opened, takes the keyboard when it was opened from it: the
/// button pressed is gone, or behind.
fn first(ui: &Ui, c: &mut ColumnUi, r: &egui::Response) {
    let by_keys = ui.memory(|m| m.focused().is_some()) && !ui.ctx().text_edit_focused();
    if std::mem::take(&mut c.to_first) && by_keys {
        r.request_focus();
    }
}

/// Whether the column is to be shown beside the open conversation: a thread is open, or their list is.
pub(super) fn shown(s: &Session, c: &ConversationsUi) -> bool {
    let Some(open) = s.talk_chats.open.as_deref().filter(|o| s.talk_can_threads(o)) else { return false };
    s.talk_chats.thread.is_some() || c.threads.listed.as_deref() == Some(open)
}

/// "Threads" picked for conversation `chat`: their list shown beside it, in the place of one open, or
/// put away when it is what is seen.
pub(crate) fn toggle(s: &Session, c: &mut ConversationsUi, chat: &str) -> Option<Action> {
    let here = s.talk_chats.open.as_deref() == Some(chat);
    let one = here && s.talk_chats.thread.is_some();
    let shown = here && !one && c.threads.listed.as_deref() == Some(chat);
    c.threads.listed = (!shown && s.talk_can_threads(chat)).then(|| chat.to_string());
    c.column.to_first = c.threads.listed.is_some();
    // From the menu of another row: that conversation first. Its threads are read again as it opens.
    let id = match (here, one) {
        (false, _) => "talk.open",
        (true, true) => "talk.closeThread",
        (true, false) => "talk.threads",
    };
    c.threads.listed.is_some().then(|| Action::Run(id, json!({"chat": chat})))
}

/// The column put away: the list, and the open thread closed.
pub(super) fn close(s: &Session, c: &mut ConversationsUi, acts: &mut Vec<Action>) {
    c.threads.listed = None;
    if let Some(chat) = s.talk_chats.open.as_deref().filter(|_| s.talk_chats.thread.is_some()) {
        acts.push(Action::Run("talk.closeThread", json!({"chat": chat})));
    }
}

/// What follows the command `id` the user asked for, given `params`: the keyboard in the box of the
/// thread it opened (not at a message of it, which is read), or back in the conversation's once it is
/// closed, unless what was shared takes its place, or their list, which it was opened from.
pub(crate) fn ran(s: &Session, c: &mut ConversationsUi, id: &str, params: &Value) {
    let of = |k: &str| params.get(k).and_then(Value::as_str);
    let Some(chat) = of("chat").filter(|chat| s.talk_chats.open.as_deref() == Some(*chat)) else { return };
    let open = s.talk_chats.thread.as_ref().map(|t| t.root.to_string());
    match (id, open) {
        ("talk.openThread", Some(root)) if of("thread") == Some(root.as_str()) && of("message").is_none() => {
            keyboard_to(c, &thread_draft(chat, &root));
        }
        ("talk.closeThread", None) if c.threads.listed.is_some() => c.column.to_first = true,
        ("talk.closeThread", None) if c.beside != Beside::Shared => keyboard_to(c, chat),
        _ => {}
    }
}

/// The engine told, at every wake, whether the open thread hides its conversation, or isn't drawn; and
/// what was written for a thread that is no longer there put where it can be read.
pub(crate) fn each_wake(s: &mut Session, c: &mut ConversationsUi) {
    if let Some(t) = s.talk_chats.thread.as_mut() {
        (t.alone, t.hidden) = (c.column.alone, c.column.hidden);
    }
    if let Some(chat) = s.talk_chats.open.as_deref() {
        conversations::from_threads_left(s, c, chat);
    }
}

/// Esc in Talk: the column put away, when it is shown and nothing over it, nor a box, has it first; from
/// the box of a thread that holds something, only that box is left. What is then to be done, if anything
/// more is; none when Esc isn't the column's (`app/keys.rs`).
pub(crate) fn escape(ctx: &egui::Context, s: &Session, c: &mut ConversationsUi) -> Option<Vec<Action>> {
    let mine = shown(s, c) && !egui::Popup::is_any_open(ctx) && !conversations::takes_escape(ctx, c, s.talk_chats.open.as_deref());
    mine.then(|| {
        let mut acts = Vec::new();
        if std::mem::take(&mut c.column.writing) && s.talk_chats.thread.is_some() {
            return acts;
        }
        if let Some(chat) = s.talk_chats.open.as_deref().filter(|_| s.talk_chats.thread.is_none()) {
            keyboard_to(c, chat);
        }
        close(s, c, &mut acts);
        acts
    })
}

/// Whether the box of conversation `chat`, or that of its `thread`, is out of sight: what comes back in
/// it is said elsewhere too, by the name of the place ([`place_name`]).
pub(crate) fn away(s: &Session, chat: &str, thread: Option<&str>) -> bool {
    let t = &s.talk_chats;
    let there = match (thread, t.thread.as_ref()) {
        (Some(root), open) => open.is_some_and(|o| o.root.to_string() == root && !o.hidden),
        // The conversation's own, unless a thread has its place.
        (None, open) => open.is_none_or(|o| !o.alone),
    };
    s.module != Module::Talk || t.open.as_deref() != Some(chat) || !there
}

/// What conversation `chat` is called in a notice, with its `thread` after it, by its title; none for one
/// that isn't listed.
pub(crate) fn place_name(s: &Session, chat: &str, thread: Option<&str>) -> Option<String> {
    let room = Some(short_line(&s.talk_chats.row(chat)?.name, NAMED)).filter(|n| !n.is_empty()).unwrap_or_else(|| tl!("Talk").to_string());
    let known = thread.and_then(|t| t.parse().ok()).and_then(|root| s.talk_chats.thread_known(chat, root));
    let title = known.and_then(|t| t.title.as_deref()).map(|t| short_line(t, NAMED)).filter(|t| !t.is_empty());
    Some(match title {
        Some(title) => tf!("{conversation} › {thread}", conversation = room, thread = title),
        None => room,
    })
}

/// Where something of conversation `chat` is when that is its thread `root`: by its title, when it is
/// known here.
pub(crate) fn within(s: &Session, chat: &str, root: i64) -> String {
    let title = s.talk_chats.thread_known(chat, root).and_then(|t| t.title.as_deref()).map(|t| short_line(t, NAMED));
    match title.filter(|t| !t.is_empty()) {
        Some(title) => tf!("In the thread “{title}”", title = title),
        None => tl!("In a thread").to_string(),
    }
}

/// Whether one of the threads of `chat` has replies the user hasn't seen.
pub(super) fn fresh(s: &Session, chat: &str) -> bool {
    s.talk_chats.threads_of(chat).iter().any(|t| t.fresh.any())
}

/// The button of the bar of the open conversation, where threads can be shown, with a dot when one has
/// something new.
pub(super) fn button(s: &Session, p: &Pane, ui: &mut Ui, chat: &str, acts: &mut Vec<Action>) {
    if !s.talk_can_threads(chat) {
        return;
    }
    let mut r = widgets::bar_icon_button(ui, Icon::Threads, "Threads", &p.t);
    if fresh(s, chat) {
        conversations::thread_dot(ui.painter(), &p.t, r.rect.right() - 10.0, r.rect.top() + 6.0);
        widgets::named(ui, &r, &format!("{}, {}", tl!("Threads"), tl!("New replies")), true, None);
        r = r.on_hover_text(tl!("New replies"));
    }
    if r.clicked() {
        acts.push(super::pick(chat, ChatActionId::Threads));
    }
}

/// The column of the open conversation `row`, when it is shown; whether it took the messages' place.
pub(super) fn column(s: &Session, st: &mut UiState, ui: &mut Ui, row: &ChatRow, reader: &Reader, acts: &mut Vec<Action>) -> bool {
    let room = ui.available_width();
    // A microphone open says so in the box's place: that is never hidden.
    let heard = st.conversations.sound.taking.as_ref().is_some_and(|t| t.thread.is_none());
    let alone = room < BOTH;
    (st.conversations.column.alone, st.conversations.column.hidden) = (alone && !heard, alone && heard);
    st.conversations.column.writing = false;
    // One closed, whichever way, leaves nothing asked of its messages (a question holds Esc).
    if s.talk_chats.thread.is_none() && !st.conversations.threads.reading.place.is_empty() {
        st.conversations.threads.reading = Reading::default();
    }
    if !shown(s, &st.conversations) {
        st.conversations.threads.listed = None;
        return false;
    }
    if alone && heard {
        return false;
    }
    let given = (!alone).then(|| {
        let range = conversations::thread_widths(WIDTHS, room);
        (st.pane_sizes.give(ui, PANE, 0, WIDTH, range.clone()), range)
    });
    let mut inside = |ui: &mut Ui| match ChatView::of_thread(s) {
        Some(view) => {
            let key = view.thread.as_ref().map(|t| thread_draft(&row.id, &t.root)).unwrap_or_default();
            conversations::thread_pane(s, st, ui, view, row, reader, alone, acts);
            let c = &mut st.conversations;
            c.column.writing = conversations::writing::written_in(ui.ctx(), c, &key);
        }
        None => listed(s, st, ui, &row.id, alone, acts),
    };
    match given {
        None => inside(ui),
        Some((given, range)) => {
            let end = if i18n::current().rtl() { egui::Panel::left(PANE) } else { egui::Panel::right(PANE) };
            end.resizable(true).default_size(WIDTH).size_range(range).frame(egui::Frame::new()).show(ui, inside);
            st.pane_sizes.drawn(ui, given);
        }
    }
    alone
}

/// The threads of the open conversation, listed; `alone`: in its messages' place.
fn listed(s: &Session, st: &mut UiState, ui: &mut Ui, chat: &str, alone: bool, acts: &mut Vec<Action>) {
    let t = st.tokens;
    egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.horizontal(|ui| {
            let mut out = None;
            if alone {
                let back = if i18n::current().rtl() { Icon::ChevronRight } else { Icon::ChevronLeft };
                out = Some(widgets::tiny_icon_button(ui, back, "Back", &t));
            }
            ui.label(widgets::one_line(ui, tl!("Threads"), theme::bold(15.0), t.text, (ui.available_width() - 40.0).max(60.0)));
            if !alone {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| out = Some(widgets::tiny_icon_button(ui, Icon::Close, "Close", &t)));
            }
            if let Some(out) = out {
                first(ui, &mut st.conversations.column, &out);
                if out.clicked() {
                    close(s, &mut st.conversations, acts);
                }
            }
        });
        let threads = s.talk_chats.threads_of(chat);
        let write = !s.talk_chats.read_only;
        if conversations::thread_list(ui, &t, &s.clock, conversations::Service::Talk, chat, threads, write, acts) {
            conversations::begin_thread(&mut st.conversations, chat);
        }
    });
}
