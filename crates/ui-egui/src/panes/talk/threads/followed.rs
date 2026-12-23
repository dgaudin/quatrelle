// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! "Followed threads", at the head of Talk's list: there while a server gives some, with a dot when one
//! has something new; clicked, they take the conversations' place, each with its conversation, and with
//! its account when there are several, until the arrow or Esc brings the conversations back. A click
//! on one opens its conversation and the thread (`talk.openThread`).
//!
//! What is hostile here: the titles and the conversations' names are strangers': on one line, cut to the
//! pane, the title always after the threads' icon. One whose conversation isn't listed can't be opened:
//! it isn't shown.

use egui::{Rect, RichText, Sense, Ui, pos2, vec2};
use quatrelle_engine::Session;
use quatrelle_engine::model::pim::teams::{ChatRow, ThreadSummary, one_line};
use serde_json::json;

use crate::icons::{self, Icon};
use crate::panes::conversations::{Service, THREAD_ROW, thread_dot, thread_row};
use crate::theme;
use crate::{Action, UiState, i18n, widgets};

/// The line that leads to them.
const ENTRY_H: f32 = 32.0;

/// The threads followed whose conversation is listed, as they were last said: the conversation's own
/// word of one comes sooner than the list of those followed.
fn shown(s: &Session) -> impl Iterator<Item = (&ChatRow, &ThreadSummary)> {
    let chats = &s.talk_chats;
    chats.followed.list.iter().filter_map(|(row, t)| {
        let known = chats.threads_of(row).iter().find(|x| x.root == t.root).unwrap_or(t);
        Some((chats.row(row)?, known))
    })
}

/// Whether they have the conversations' place.
pub(crate) fn on(s: &Session) -> bool {
    s.talk_chats.followed.shown && s.talk_has_threads()
}

fn show(on: bool) -> Action {
    Action::Run("talk.followedThreads", json!({"show": on}))
}

/// Esc in Talk, when nothing else takes it: the conversations back.
pub(crate) fn escape(s: &Session) -> Option<Action> {
    on(s).then(|| show(false))
}

/// The line that leads to them, above the conversations: nothing without any.
pub(in super::super) fn entry(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    if !s.talk_has_threads() || shown(s).next().is_none() {
        return;
    }
    let t = st.tokens;
    let fresh = shown(s).any(|(_, x)| x.fresh.any());
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ENTRY_H), Sense::click());
    let said = tl!("Followed threads");
    widgets::named(ui, &resp, &if fresh { format!("{said}, {}", tl!("New replies")) } else { said.to_string() }, true, None);
    let p = ui.painter_at(rect);
    if resp.hovered() || resp.has_focus() {
        p.rect_filled(rect.shrink2(vec2(2.0, 1.0)), 6.0, t.hover_row);
    }
    // From the left whatever the language, as the conversations' rows under it.
    let middle = rect.center().y;
    icons::paint(&p, Rect::from_center_size(pos2(rect.left() + 16.0, middle), vec2(16.0, 16.0)), Icon::Threads, t.dim);
    let g = widgets::one_line(ui, said, if fresh { theme::bold(13.5) } else { theme::regular(13.5) }, t.text, rect.width() - 68.0);
    p.galley(pos2(rect.left() + 32.0, middle - g.size().y / 2.0), g, t.text);
    if fresh {
        thread_dot(&p, &t, rect.right() - 34.0, middle);
    }
    let toward = if i18n::current().rtl() { Icon::ChevronLeft } else { Icon::ChevronRight };
    icons::paint(&p, Rect::from_center_size(pos2(rect.right() - 14.0, middle), vec2(12.0, 12.0)), toward, t.dim);
    if resp.clicked() {
        st.conversations.column.to_first = true;
        acts.push(show(true));
    }
}

/// Them, in the conversations' place; `several`: each says its account.
pub(in super::super) fn list(s: &Session, st: &mut UiState, ui: &mut Ui, several: bool, acts: &mut Vec<Action>) {
    let t = st.tokens;
    ui.horizontal(|ui| {
        let back = if i18n::current().rtl() { Icon::ChevronRight } else { Icon::ChevronLeft };
        let r = widgets::tiny_icon_button(ui, back, "Back", &t);
        super::first(ui, &mut st.conversations.column, &r);
        if r.clicked() {
            acts.push(show(false));
        }
        ui.label(widgets::one_line(ui, tl!("Followed threads"), theme::bold(14.0), t.text, ui.available_width()));
    });
    ui.add_space(4.0);
    let followed = &s.talk_chats.followed;
    let rows: Vec<(&ChatRow, &ThreadSummary)> = shown(s).collect();
    let said = match &followed.error {
        Some(why) => Some((super::super::why_text(why), t.danger)),
        None if !rows.is_empty() => None,
        None if !followed.waiting.is_empty() => Some((tl!("Loading…").to_string(), t.dim)),
        None => Some((tl!("You don't follow any thread").to_string(), t.dim)),
    };
    if let Some((said, color)) = said {
        ui.add(egui::Label::new(RichText::new(said).size(12.5).color(color)).wrap());
        ui.add_space(4.0);
    }
    widgets::solid_scroll_bars(ui);
    ui.spacing_mut().item_spacing.y = 0.0;
    let chats = &s.talk_chats;
    let here = chats.open.as_deref().zip(chats.thread.as_ref().map(|x| x.root.to_string()));
    egui::ScrollArea::vertical().id_salt("talk-followed").auto_shrink([false, false]).show_rows(ui, THREAD_ROW, rows.len(), |ui, range| {
        for (chat, thread) in rows.get(range).unwrap_or_default() {
            let account = chats.account_of(&chat.id).filter(|_| several).and_then(|a| s.account(a));
            let of = match account.map(|a| widgets::shorten(&one_line(&a.config.email), 40)) {
                Some(account) => format!("{} · {account}", one_line(&chat.name)),
                None => one_line(&chat.name),
            };
            let open = here.as_ref().is_some_and(|(row, root)| *row == chat.id && *root == thread.root);
            if thread_row(ui, &t, &s.clock, Service::Talk, thread, Some(&of), open).clicked() {
                acts.push(Action::Run("talk.openThread", json!({"chat": chat.id, "thread": thread.root})));
            }
        }
    });
}
