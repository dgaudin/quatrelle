// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The open room's bar: its name with its marks (a call going on, public, from another server),
//! and on the right what was shared there, the notifications' bell, Copy the link and Join the call
//! (the call opens on the server's own page, in the browser: `talk.joinCall`). Under it, a line when
//! the room can't be written in (read-only) or is in a waiting room (only moderators can write until
//! the meeting starts), and one when messages wait there to be sent later. Where the name would be
//! cut short, the buttons keep their icon alone.

use egui::{Align, Layout, RichText, Ui};
use quatrelle_engine::model::pim::talk::TalkRoom;
use quatrelle_engine::model::pim::teams::{ChatKind, ChatRow, one_line};
use quatrelle_engine::{ChatService, Session};
use serde_json::json;

use crate::icons::Icon;
use crate::panes::conversations::{Pane, bell, chat_tag as tag};
use crate::theme;
use crate::{Action, widgets};

/// What the buttons on the right and the marks take beside the name, with their words and without.
const WORDS: f32 = 696.0;
const ICONS: f32 = 380.0;
/// The name's width under which the buttons lose their words: it comes before them.
const NAME: f32 = 200.0;

/// The bar: `row` is the open room, `room` what the server says of it (none while it's unknown).
pub(super) fn bar(s: &Session, p: &Pane, ui: &mut Ui, row: &ChatRow, room: Option<&TalkRoom>, acts: &mut Vec<Action>) {
    let t = &p.t;
    ui.horizontal(|ui| {
        // Room for the buttons on the right, and the marks after the name.
        let words = ui.available_width() - WORDS >= NAME;
        let room_for = ui.available_width() - if words { WORDS } else { ICONS };
        let g = widgets::one_line(ui, &one_line(&row.name), theme::bold(17.0), t.text, room_for.max(60.0));
        ui.label(g);
        if row.call {
            tag(ui, t, tl!("Call in progress"));
        }
        if row.kind == ChatKind::Public {
            tag(ui, t, tl!("Public")).on_hover_text(tl!("Anyone with the link can join, with no account"));
        }
        if row.federated {
            tag(ui, t, tl!("From another server")).on_hover_text(tl!("This conversation is on another Nextcloud server"));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let button = |ui: &mut Ui, icon: Icon, said: &'static str| {
                if words {
                    ui.add(egui::Button::new((widgets::menu_icon(Some(icon)), tl!(said))))
                } else {
                    widgets::bar_icon_button(ui, icon, said, t)
                }
            };
            if button(ui, Icon::Phone, "Join the call").clicked() {
                acts.push(Action::Run("talk.joinCall", json!({})));
            }
            let mail = button(ui, Icon::NewMail, "Send the link by mail");
            if mail.on_hover_text(tl!("Opens a new message with the link; nothing is sent")).clicked() {
                acts.push(Action::Run("talk.mailLink", json!({"intro": super::link_intro()})));
            }
            let link = s.talk_link();
            if ui.add_enabled_ui(link.is_some(), |ui| button(ui, Icon::Link, "Copy the link")).inner.clicked()
                && let Some(link) = link
            {
                ui.ctx().copy_text(link);
            }
            bell(ui, s, t, ChatService::Talk, row, acts);
            super::shared::button(s, p, ui, &row.id, acts);
            super::threads::button(s, p, ui, &row.id, acts);
            let (people, count) = (s.talk_chats.people_of_open(), s.talk_chats.people_count);
            let listed = matches!(row.kind, ChatKind::Group | ChatKind::Public | ChatKind::OneOnOne) && count > 0;
            if listed {
                let foot = super::members::foot(s, row);
                if let Some(foot) = super::presence::participants(ui, t, people, count, s.clock.now, foot) {
                    acts.extend(super::members::picked(s, row, foot));
                }
            }
        });
    });
    if let Some(status) = s.talk_chats.status_of(&row.id) {
        super::presence::status_line(ui, t, status, s.clock.now);
    }
    let said = |ui: &mut Ui, text: &str| {
        ui.label(RichText::new(text).size(12.5).color(t.dim));
    };
    if p.view.read_only || room.is_some_and(|r| r.read_only) {
        said(ui, tl!("This conversation is read-only"));
    }
    // What the room says of a quote it couldn't go to, in the interface's words.
    if let Some(note) = &s.talk_chats.note {
        said(ui, &super::why_text(note));
    }
    if room.is_some_and(|r| r.lobby) {
        said(ui, tl!("This conversation is in a waiting room: only moderators can write until the meeting starts"));
    }
    super::later::line(s, ui, t, &row.id, acts);
}
