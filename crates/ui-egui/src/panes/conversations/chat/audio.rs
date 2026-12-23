// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The player of a sound shared in a Talk conversation, a voice message or any other, in place of
//! the file's card: play or pause, a line to go to another place on, the time, the speed, and ⋯
//! with what the card has (Open, Save as…, Open in browser). A voice message is the player alone;
//! another sound has its name and size over it.
//!
//! What is hostile here: the sender says that a file is a sound, its name and its size. Nothing is
//! fetched before the user's click (`talk.listen`), so how long it is isn't known until then: its
//! size is shown instead. The name is drawn as a card's is. One that can't be had or isn't a sound
//! Quatrelle plays says so, with the card's ways to open it elsewhere.

use egui::{Align, Layout, RichText, Sense, Ui, vec2};
use quatrelle_engine::model::pim::teams::{Attachment, ChatMessage};
use serde_json::json;

use super::parts::{openable, shown};
use super::{ConversationsUi, Pane, shared};
use crate::conversations::TeamsAct;
use crate::conversations::writing::voice::deck::{self, Deck, GAP, ROW, SPEED_W};
use crate::conversations::writing::voice::{SoundAct, SoundUi, engine, sound_id};
use crate::icons::{self, Icon};
use crate::{Action, theme, widgets};

/// The widest a player gets, and the narrowest that holds on one row.
const WIDEST: f32 = 340.0;
/// How wide the ⋯ button is.
const MORE_W: f32 = 26.0;

/// The player of `a`, a file of `m`, when it is a sound that can be listened to here; false (and
/// nothing drawn) when it isn't: its card is.
pub(super) fn player(p: &Pane, c: &ConversationsUi, ui: &mut Ui, m: &ChatMessage, a: &Attachment, width: f32, acts: &mut Vec<Action>) -> bool {
    let Attachment::Shared { id, name, size, audio, voice, .. } = a else { return false };
    let now = &c.sound;
    if !(*audio || *voice) || !now.here || !engine::can_listen(p.s, &m.id, id) {
        return false;
    }
    let t = &p.t;
    let chat = p.chat_of(m);
    let key = sound_id(chat, &m.id, id);
    let line = shared::plain_name(name);
    let said = if *voice { tl!("Voice message") } else { line.as_str() };
    let play = SoundAct::Listen { chat: chat.to_string(), message: m.id.clone(), attachment: id.clone() };
    let mut sound = Deck::new(now, &key, said, 0, play);
    sound.busy = engine::fetching(p.s, &m.id, id);
    // Until it is there, its size where its time will be (over the player for a file with a name).
    let there = now.fetched.iter().any(|f| f.id == key);
    let weight = size.filter(|_| *voice && !there).map(widgets::size_text);
    if ui.min_size().y > 0.0 {
        ui.add_space(4.0);
    }
    egui::Frame::new().stroke(egui::Stroke::new(1.0, t.border)).corner_radius(6).inner_margin(8).show(ui, |ui| {
        let width = (width.min(WIDEST) - 18.0).max(120.0);
        ui.set_width(width);
        ui.vertical(|ui| {
            if !*voice {
                title(ui, p, &line, *size);
            }
            controls(p, ui, now, &sound, weight.as_deref(), width, (m, a), acts);
            if !*voice {
                shared::opening_note(ui, t, name);
            }
            if p.s.talk_downloading(&m.id, id) {
                ui.label(RichText::new(tl!("Downloading…")).size(11.5).color(t.dim));
            }
            if let Some(why) = now.failed.get(&key) {
                ui.label(RichText::new(why).size(12.0).color(t.danger));
                ui.horizontal_wrapped(|ui| {
                    elsewhere(p, ui, (m, a), acts);
                });
            }
        });
    });
    true
}

/// A sound's name and size, over its player.
fn title(ui: &mut Ui, p: &Pane, line: &str, size: Option<u64>) {
    let t = &p.t;
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
        icons::paint(ui.painter(), icons::centered(r, 16.0), Icon::File, t.accent);
        let size = size.map(|s| ui.painter().layout_no_wrap(widgets::size_text(s), theme::regular(11.5), t.dim));
        let room = ui.available_width() - size.as_ref().map_or(0.0, |g| g.size().x + GAP);
        let g = widgets::one_line(ui, line, theme::bold(13.0), t.text, room);
        ui.label(g);
        if let Some(g) = size {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(g));
        }
    });
}

/// The controls, the speed and ⋯: on one row, or on two when that is too narrow for the line.
#[allow(clippy::too_many_arguments)]
fn controls(
    p: &Pane,
    ui: &mut Ui,
    now: &SoundUi,
    sound: &Deck,
    instead: Option<&str>,
    width: f32,
    file: (&ChatMessage, &Attachment),
    acts: &mut Vec<Action>,
) {
    let t = &p.t;
    let rest = SPEED_W + MORE_W + 2.0 * GAP;
    let one_row = width - rest >= sound.least(ui, instead);
    ui.horizontal(|ui| {
        ui.set_min_height(ROW);
        sound.draw(ui, t, if one_row { width - rest } else { width }, instead, acts);
        if one_row {
            deck::speed_button(ui, t, now, acts);
            more(p, ui, file, acts);
        }
    });
    if !one_row {
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                more(p, ui, file, acts);
                deck::speed_button(ui, t, now, acts);
            });
        });
    }
}

/// ⋯: what the file's card has.
fn more(p: &Pane, ui: &mut Ui, file: (&ChatMessage, &Attachment), acts: &mut Vec<Action>) {
    let t = &p.t;
    let (rect, resp) = ui.allocate_exact_size(vec2(MORE_W, 24.0), Sense::click());
    widgets::named(ui, &resp, tl!("More actions"), true, None);
    deck::around(ui, t, &resp, 4.0);
    if resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, t.hover);
    }
    for dx in [-5.0, 0.0, 5.0] {
        ui.painter().circle_filled(rect.center() + vec2(dx, 0.0), 1.6, if resp.hovered() { t.text } else { t.dim });
    }
    egui::Popup::menu(&resp).show(|ui| {
        if elsewhere(p, ui, file, acts) {
            ui.close();
        }
    });
    resp.on_hover_text(tl!("More actions"));
}

/// The buttons that take the file elsewhere: Open, Save as… (unless its share asks that it not be
/// saved), Open in browser; whether one was clicked.
pub(crate) fn elsewhere(p: &Pane, ui: &mut Ui, (m, a): (&ChatMessage, &Attachment), acts: &mut Vec<Action>) -> bool {
    let Attachment::Shared { id, name, path, link, no_save, .. } = a else { return false };
    let before = acts.len();
    if path.as_deref().is_some_and(|p| !p.is_empty()) {
        ui.add_enabled_ui(!p.s.talk_downloading(&m.id, id), |ui| {
            if ui.button(tl!("Open")).clicked() {
                acts.extend(p.view.service.act("download", json!({"message": m.id, "attachment": id})));
            }
            if !no_save && ui.button(tl!("Save as…")).clicked() {
                acts.push(Action::Teams(TeamsAct::SaveShared { message: m.id.clone(), attachment: id.clone(), name: name.clone() }));
            }
        });
    }
    if let Some(link) = link.as_deref().filter(|l| openable(l, false))
        && ui.button(tl!("Open in browser")).on_hover_text(shown(link)).clicked()
    {
        acts.push(Action::OpenUrl(link.to_string()));
    }
    acts.len() > before
}
