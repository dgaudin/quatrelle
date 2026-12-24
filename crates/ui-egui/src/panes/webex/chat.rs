// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The open space (the module's right pane): its head, its messages and the box to write in, drawn by the
//! screen the other conversations use; a new conversation in its place while one is written
//! (`conversations/new_chat/webex.rs`); asking to choose one when none is open.
//!
//! Its head: "External" first and whole when someone in it is of another organisation ("Not checked" while
//! that isn't known of the other person of two), its name, how many are in it and who, the bell of its
//! notifications, and ⋯, which has the space's own menu: for a conversation of two, opening it or calling
//! them in the Webex application. Where there are more members than Quatrelle reads and none of those it
//! read is from outside, the list of them says that the others weren't checked.
//!
//! What is hostile here: the space's title and its members' names are other people's: each on one line,
//! cut to the room there is, after "External" for whoever isn't proven of the organisation.

use egui::{Align, Layout, RichText, Ui};
use quatrelle_engine::model::pim::teams::{ChatKind, ChatRow, one_line};
use quatrelle_engine::model::pim::webex::is_internal;
use quatrelle_engine::{ChatService, Session};

use crate::panes::conversations::{self, ChatView, Pane, Reader, bell, chat_menu, chat_tag as tag, more_button};
use crate::{Action, UiState, theme, widgets};

/// The room kept beside the name for the members' button, the bell and ⋯.
const BUTTONS: f32 = 200.0;
/// The members' list: its width, a line's height, and the tallest it is.
const MEMBERS_W: f32 = 240.0;
const MEMBER_H: f32 = 24.0;
const MEMBERS_H: f32 = 320.0;

/// The open space.
pub(crate) fn chat(s: &Session, ui_state: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    conversations::draw_asks(ui, &mut ui_state.conversations, s, &ui_state.tokens, acts);
    // A new conversation is written in the open one's place.
    if ui_state.conversations.new_webex.is_some() {
        conversations::new_chat::webex_pane(s, &mut ui_state.conversations, ui, &ui_state.tokens, acts);
        return;
    }
    let view = ChatView::of_webex(s);
    let open = view.open.and_then(|open| s.webex_chats.row(open));
    let Some(row) = open else {
        nothing_open(s, ui_state, ui);
        return;
    };
    let me = &s.prefs.webex_chat.me;
    let reader = Reader { me: &me.id, tenant: &me.org, members: &s.webex_chats.members, teams_link: None };
    conversations::show_chat(s, ui_state, ui, view, row, &reader, |pane, ui, acts| head(s, pane, ui, row, acts), acts);
}

/// No space is open: one is to be chosen, or begun.
fn nothing_open(s: &Session, ui_state: &mut UiState, ui: &mut Ui) {
    ui.add_space(48.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(tl!("Choose a conversation")).color(ui_state.tokens.dim));
        ui.add_space(8.0);
        if ui.button(tl!("New conversation")).clicked() {
            conversations::open_new_webex(s, &mut ui_state.conversations);
        }
    });
}

/// The space's head, over its messages.
fn head(s: &Session, p: &Pane, ui: &mut Ui, row: &ChatRow, acts: &mut Vec<Action>) {
    let t = &p.t;
    ui.horizontal(|ui| {
        if row.external {
            tag(ui, t, tl!("External")).on_hover_text(tl!("Someone in this conversation is outside your organisation"));
        } else if row.unchecked && row.kind == ChatKind::OneOnOne {
            tag(ui, t, tl!("Not checked")).on_hover_text(tl!("This person may be outside your organisation: that isn't checked yet"));
        }
        let room = (ui.available_width() - BUTTONS).max(60.0);
        let name = widgets::one_line(ui, &conversations::name_of_row(p.view.service, row), theme::bold(17.0), t.text, room);
        ui.label(name);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let more = more_button(ui, t);
            egui::Popup::menu(&more).show(|ui| chat_menu(ui, s, ChatService::Webex, &row.id, acts));
            bell(ui, s, t, ChatService::Webex, row, acts);
            members(s, p, ui, row);
        });
    });
    if row.left {
        ui.label(RichText::new(tl!("You're no longer in this conversation")).size(12.5).color(t.dim));
    }
}

/// How many are in a group, and on a click who, those of another organisation marked "External". Nothing
/// while that isn't known, nor for a conversation of two.
fn members(s: &Session, p: &Pane, ui: &mut Ui, row: &ChatRow) {
    let list = s.webex_chats.members.as_slice();
    let n = if list.is_empty() { usize::try_from(row.members).unwrap_or(usize::MAX) } else { list.len() };
    if n == 0 || row.kind == ChatKind::OneOnOne {
        return;
    }
    let (t, org) = (&p.t, s.prefs.webex_chat.me.org.as_str());
    // More than are read: how many isn't known.
    let more = row.unchecked && !list.is_empty();
    let said = if more { format!("{n}+") } else { n.to_string() };
    ui.menu_button(tf!("Members: {n}", n = said), |ui| {
        ui.set_min_width(MEMBERS_W);
        if more {
            let text = tf!("Only {n} members are known: others may be outside your organisation", n = n);
            ui.add(egui::Label::new(RichText::new(text).size(12.5).color(t.dim)).wrap());
            ui.add_space(4.0);
        }
        egui::ScrollArea::vertical().max_height(MEMBERS_H).show_rows(ui, MEMBER_H, list.len(), |ui, range| {
            for m in list.get(range).unwrap_or_default() {
                ui.horizontal(|ui| {
                    ui.set_height(MEMBER_H - 2.0);
                    if !is_internal(m, org) {
                        tag(ui, t, tl!("External"));
                    }
                    ui.label(widgets::one_line(ui, &one_line(&m.name), theme::regular(13.0), t.text, ui.available_width()));
                });
            }
        });
    });
}
