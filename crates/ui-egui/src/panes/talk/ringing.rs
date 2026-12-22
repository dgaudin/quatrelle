// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A Talk call that rings: the bar over whatever module is shown (who calls, where, Join and
//! Ignore), the desktop notification that rings with it (through [`Services::ring`]), and what the
//! notifications' buttons and clicks do. Whatever the engine says of the rings
//! (`Session::take_talk_ring_changes`) is taken every wake, the window shown or not.
//!
//! What is hostile here: the caller's name and the room's came from a Nextcloud server or a
//! stranger who calls a public room: shortened, drawn on one line, a guest always marked. Join
//! never opens an address that came with the notification: the command builds it from the room's
//! token and the account's own server. A button pressed for a ring that is over does nothing.

use egui::{Align, Layout, Margin, Painter, Ui, vec2};
use quatrelle_engine::model::pim::teams::one_line;
use quatrelle_engine::{RingChange, TalkRing};
use serde_json::json;

use crate::icons::{self, Icon};
use crate::theme::Tokens;
use crate::{Action, MailApp, RingAction, widgets};

/// "Name is calling you": the guest's name marked as one.
pub(crate) fn headline(ring: &TalkRing) -> String {
    let name = widgets::shorten(&one_line(&ring.caller), 60);
    if ring.guest { tf!("{name} (guest) is calling you", name = name) } else { tf!("{name} is calling you", name = name) }
}

/// The conversation, when it has a name of its own (none for a one-to-one conversation).
fn place(ring: &TalkRing) -> String {
    ring.chat_name.as_deref().map(|c| widgets::shorten(&one_line(c), 60)).unwrap_or_default()
}

/// The bar's frame: as the other bars of the window, in the app colour.
pub(crate) fn frame(t: &Tokens) -> egui::Frame {
    egui::Frame::new().fill(t.accent_soft).inner_margin(Margin::symmetric(12, 6)).stroke(egui::Stroke::new(1.0, t.border))
}

/// The bar's content: the phone, the headline, the conversation, and Join and Ignore on the right.
pub(crate) fn bar(ui: &mut Ui, t: &Tokens, ring: &TalkRing, acts: &mut Vec<Action>) {
    let chat = ring.chat.clone();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::hover());
        icons::paint(ui.painter(), r, Icon::Phone, t.accent);
        // Room for the two buttons on the right; the words are cut to what is left.
        let room = (ui.available_width() - 230.0).max(80.0);
        let g = widgets::one_line(ui, &headline(ring), crate::theme::bold(14.0), t.text, room);
        let used = g.size().x;
        ui.label(g);
        let place = place(ring);
        if !place.is_empty() {
            let g = widgets::one_line(ui, &place, crate::theme::regular(13.0), t.dim, (room - used - 10.0).max(0.0));
            ui.label(g);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button(tl!("Ignore")).clicked() {
                acts.push(Action::Run("talk.ignoreRinging", json!({"chat": chat})));
            }
            if widgets::accent_button(ui, Icon::Phone, "Join", t, true).clicked() {
                acts.push(Action::Run("talk.joinRinging", json!({"chat": chat})));
            }
        });
    });
}

/// The dot on a conversation's row in Talk's list while its call rings: on the corner of the
/// picture centred at `pic`, ringed in the row's colour so it reads over any picture.
pub(crate) fn dot(p: &Painter, t: &Tokens, pic: egui::Pos2) {
    let c = pic + vec2(13.0, -13.0);
    p.circle_filled(c, 6.0, t.surface);
    p.circle_filled(c, 4.5, t.danger);
}

impl MailApp {
    /// Every wake, the window shown or not: the rings the engine says begin or end go to the
    /// desktop; what was pressed on a call notification, or a Talk notification clicked, is
    /// done. Before the announcements are taken (a missed call comes with the end of a ring).
    pub(crate) fn talk_rings(&mut self, ctx: &egui::Context) {
        for change in self.session.take_talk_ring_changes() {
            match change {
                // Under "do not disturb" (or with notifications off) only the bar shows.
                RingChange::Start(r) if r.desktop => {
                    let (join, ignore) = (tl!("Join").to_string(), tl!("Ignore").to_string());
                    self.services.ring(&r.chat, &headline(&r), &place(&r), &join, &ignore, r.sound);
                }
                // A second call: told on the desktop without the sound, its bar waits.
                RingChange::Waiting(r) if r.desktop => self.services.notify_chat(&headline(&r), &place(&r), &r.chat, false),
                RingChange::Start(_) | RingChange::Waiting(_) => {}
                RingChange::Stop { chat } => self.services.stop_ring(&chat),
            }
        }
        if let Some(at) = self.session.talk_next_ring_check() {
            ctx.request_repaint_after(crate::conversations::repaint_in(at, self.session.clock.now));
        }
        let answers = self.services.take_ring_actions();
        let clicked = self.services.take_chat_clicked();
        // What a button ran (the address to open, the ring to stop) goes out in the next frame.
        if !answers.is_empty() || clicked.is_some() {
            ctx.request_repaint();
        }
        for (chat, what) in answers {
            // The ring is over already (answered here, or its time ran out): nothing to do.
            let rings = self.session.talk_ringing().is_some_and(|r| r.chat == chat);
            match what {
                RingAction::Join if rings => self.run("talk.joinRinging", json!({"chat": chat})),
                RingAction::Ignore if rings => self.run("talk.ignoreRinging", json!({"chat": chat})),
                RingAction::Open => self.show_talk_chat(ctx, &chat),
                _ => log::info!("call notification: answered after the call stopped ringing"),
            }
        }
        if let Some(chat) = clicked {
            self.show_talk_chat(ctx, &chat);
        }
    }

    /// The window forward, at this Talk conversation (when it is listed still).
    fn show_talk_chat(&mut self, ctx: &egui::Context, chat: &str) {
        self.bring_forward(ctx);
        if self.session.talk_chats.row(chat).is_some() {
            self.act(crate::Action::Run("talk.open", json!({"chat": chat})));
        }
    }
}
