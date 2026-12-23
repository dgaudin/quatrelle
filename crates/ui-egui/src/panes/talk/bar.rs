// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The open room's bar: its name with its marks (a call going on, public, from another server),
//! and on the right what was shared there, the notifications' bell, Copy the link and Join the call
//! (the call opens on the server's own page, in the browser: `talk.joinCall`). Under it, a line when
//! the room can't be written in (read-only) or is in a waiting room (only moderators can write until
//! the meeting starts), and one when messages wait there to be sent later. Where the name would be
//! cut short, the buttons keep their icon alone; beside a thread, where even that leaves it no room,
//! the call, the threads and ⋯ stay, which has the others and all of the conversation's menu.

use egui::{Align, Layout, RichText, Ui};
use quatrelle_engine::model::pim::talk::TalkRoom;
use quatrelle_engine::model::pim::teams::{ChatKind, ChatRow, one_line};
use quatrelle_engine::{ChatService, Session};
use serde_json::json;

use crate::icons::Icon;
use crate::panes::conversations::{Pane, bell, chat_menu, chat_tag as tag, more_button};
use crate::theme;
use crate::{Action, widgets};

/// What the buttons on the right and the marks take beside the name, with their words and without.
const WORDS: f32 = 696.0;
const ICONS: f32 = 380.0;
/// The name's width under which the buttons lose their words: it comes before them.
const NAME: f32 = 200.0;
/// What an icon's button takes, its gap included; and, where there are threads, the name's width under
/// which the call's, theirs and ⋯ are left alone.
const BUTTON: f32 = 36.0;
const SHORT: f32 = 120.0;

fn mail_link(acts: &mut Vec<Action>) {
    acts.push(Action::Run("talk.mailLink", json!({"intro": super::link_intro()})));
}

/// The participants and their menu, once the server has said how many they are.
fn people(s: &Session, p: &Pane, ui: &mut Ui, row: &ChatRow, acts: &mut Vec<Action>) {
    let (people, count) = (s.talk_chats.people_of_open(), s.talk_chats.people_count);
    if !matches!(row.kind, ChatKind::Group | ChatKind::Public | ChatKind::OneOnOne) || count == 0 {
        return;
    }
    let foot = super::members::foot(s, row);
    if let Some(foot) = super::presence::participants(ui, &p.t, people, count, s.clock.now, foot) {
        acts.extend(super::members::picked(s, row, foot));
    }
}

/// What the bar has no room for: its participants, the link by mail, then the conversation's own menu,
/// which has the rest.
fn others(s: &Session, p: &Pane, ui: &mut Ui, row: &ChatRow, acts: &mut Vec<Action>) {
    people(s, p, ui, row, acts);
    // The menu has it for a public one; without a link (the sample's), there is nothing to send.
    if row.kind != ChatKind::Public
        && s.talk_link().is_some()
        && ui.button((widgets::menu_icon(Some(Icon::NewMail)), tl!("Send the link by mail"))).clicked()
    {
        mail_link(acts);
        ui.close();
    }
    ui.separator();
    chat_menu(ui, s, ChatService::Talk, &row.id, acts);
}

/// How wide the participants' button is, its gap included.
fn people_w(s: &Session, ui: &Ui) -> f32 {
    let text = egui::WidgetText::from(tf!("Participants: {n}", n = s.talk_chats.people_count));
    let g = text.into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Button);
    g.size().x + 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x
}

/// How wide the marks after the name are.
fn marks_w(ui: &Ui, row: &ChatRow) -> f32 {
    let marks = [(row.call, tl!("Call in progress")), (row.kind == ChatKind::Public, tl!("Public")), (row.federated, tl!("From another server"))];
    let wide = |text: &str| ui.painter().layout_no_wrap(text.to_string(), theme::regular(11.0), egui::Color32::BLACK).size().x;
    marks.iter().filter(|(on, _)| *on).map(|(_, text)| wide(text) + 12.0 + ui.spacing().item_spacing.x).sum()
}

/// The bar: `row` is the open room, `room` what the server says of it (none while it's unknown).
pub(super) fn bar(s: &Session, p: &Pane, ui: &mut Ui, row: &ChatRow, room: Option<&TalkRoom>, acts: &mut Vec<Action>) {
    let t = &p.t;
    ui.horizontal(|ui| {
        // Room for the buttons on the right, and the marks after the name.
        let room_all = ui.available_width();
        let threads = s.talk_can_threads(&row.id);
        // With threads, one button more, beside a conversation their column narrows: counted as they are.
        let (with_words, icons, least) = if threads {
            let marks = marks_w(ui, row);
            (WORDS + BUTTON + marks, 6.0 * BUTTON + people_w(s, ui) + marks, 3.0 * BUTTON + marks)
        } else {
            (WORDS, ICONS, ICONS)
        };
        let words = room_all - with_words >= NAME;
        let few = threads && !words && room_all - icons < SHORT;
        let taken = match (words, few) {
            (true, _) => with_words,
            (false, false) => icons,
            (false, true) => least,
        };
        let g = widgets::one_line(ui, &one_line(&row.name), theme::bold(17.0), t.text, (room_all - taken).max(60.0));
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
            // The sample's conversations have no address: no call, nothing to send or to copy.
            let link = s.talk_link();
            if link.is_some() && button(ui, Icon::Phone, "Join the call").clicked() {
                acts.push(Action::Run("talk.joinCall", json!({})));
            }
            if few {
                let more = more_button(ui, t);
                egui::Popup::menu(&more).show(|ui| others(s, p, ui, row, acts));
                super::threads::button(s, p, ui, &row.id, acts);
                return;
            }
            if let Some(link) = link {
                let mail = button(ui, Icon::NewMail, "Send the link by mail");
                if mail.on_hover_text(tl!("Opens a new message with the link; nothing is sent")).clicked() {
                    mail_link(acts);
                }
                if button(ui, Icon::Link, "Copy the link").clicked() {
                    ui.ctx().copy_text(link);
                }
            }
            bell(ui, s, t, ChatService::Talk, row, acts);
            super::shared::button(s, p, ui, &row.id, acts);
            super::threads::button(s, p, ui, &row.id, acts);
            people(s, p, ui, row, acts);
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
