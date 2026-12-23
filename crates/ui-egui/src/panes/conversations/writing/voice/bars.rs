// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The user's recordings as they are drawn: in the box's place, the one under way (a red mark, how
//! long it is, how loud, or that only silence comes, Discard and Stop) or the one to be listened to
//! (its controls, Discard and Send); over the box, those being sent and those that weren't; and the
//! question before one of more than [`ASKED_PAST`] milliseconds is let go. Esc is Discard while one
//! is in the box's place.

use egui::{Align, Key, Layout, Modifiers, RichText, Sense, Ui, vec2};

use super::deck::{self, Deck, GAP, ROW};
use super::*;
use crate::conversations::{ChatView, ConversationsUi};
use crate::icons::{self, Icon};
use crate::theme::{self, Tokens};
use crate::{Action, widgets};

/// A bar of the loudness, and the gap after it.
const LEVEL_W: f32 = 3.0;
const LEVEL_GAP: f32 = 2.0;
/// The tallest and the shortest of them.
const LEVEL_H: f32 = 22.0;
const LEVEL_LOW: f32 = 3.0;
/// From this long on, in milliseconds, the recording says when it stops by itself.
const SOON: u64 = LONGEST - 60_000;

/// The microphone's button, beside the paperclip: what it records is for `chat`, or for its `thread`.
pub(in super::super) fn button(ui: &mut Ui, t: &Tokens, chat: &str, thread: Option<&str>, acts: &mut Vec<Action>) {
    if widgets::bar_icon_button(ui, Icon::Mic, "Record a voice message", t).clicked() {
        acts.push(Action::Sound(SoundAct::Record { chat: chat.to_string(), thread: thread.map(str::to_string) }));
    }
}

/// The frame of the box, its border in the accent when it holds the keyboard.
fn boxed(t: &Tokens, line: egui::Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(if t.dark { t.surface } else { egui::Color32::WHITE })
        .stroke(egui::Stroke::new(1.0, line))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(10, 6))
}

/// The recording of `chat`, or of the thread `view` shows of it, in the box's place, when there is
/// one: whether it was drawn. The quote of a message answered stays over it, and goes with it.
pub(in super::super) fn in_place(view: &ChatView, c: &mut ConversationsUi, ui: &mut Ui, t: &Tokens, chat: &str, acts: &mut Vec<Action>) -> bool {
    let thread = view.thread.as_ref().map(|t| t.root.as_str());
    let Some(what) = c.sound.in_place(chat, thread) else { return false };
    let mut reply = super::super::reply::take(c, chat, false);
    let to_bar = c.sound.at.as_deref() == thread && std::mem::take(&mut c.sound.to_bar);
    let foot = super::super::at_foot(&c.reading.place, t).show(ui, |ui| {
        super::super::reply::banner(ui, t, view, &mut reply);
        // Each recording's controls are its own: the keyboard on Stop isn't on Send once the
        // recording has stopped by itself.
        let id = match what {
            Voice::Now => 0,
            Voice::Kept(n) => n,
        };
        let shown = boxed(t, t.border).show(ui, |ui| {
            ui.push_id(("voice", id), |ui| match what {
                Voice::Now => {
                    let Some(take) = &c.sound.taking else { return };
                    recording(ui, t, take, to_bar, acts);
                }
                Voice::Kept(n) => {
                    let Some(k) = c.sound.kept.iter().find(|k| k.n == n) else { return };
                    review(ui, t, &c.sound, k, to_bar, acts);
                }
            })
        });
        if !ui.is_rect_visible(shown.response.rect) {
            return;
        }
        // Seen: the microphone may stay open.
        if let Some(take) = c.sound.taking.as_mut().filter(|_| what == Voice::Now) {
            take.unseen = 0;
        }
        if c.sound.escaped == Some(what) && escape(ui, &c.sound) {
            acts.push(Action::Sound(SoundAct::Discard { what, sure: false }));
        }
    });
    let held = ui.memory(|m| m.focused()).and_then(|id| ui.ctx().read_response(id));
    c.sound.keyboard_at(thread, held.is_some_and(|r| foot.response.rect.contains(r.rect.center())));
    c.reading.replying = reply;
    true
}

/// Esc pressed for the recording: not while the question is asked (its own no), nor for a menu
/// open or a window over the conversation.
fn escape(ui: &mut Ui, now: &SoundUi) -> bool {
    let free = now.asking.is_none() && !egui::Popup::is_any_open(ui.ctx()) && ui.memory(|m| m.allows_interaction(ui.layer_id()));
    free && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
}

/// A button of a bar: its words, or its icon alone when they don't fit.
fn action(ui: &mut Ui, t: &Tokens, icon: Icon, label: &'static str, main: bool, icons_only: bool) -> egui::Response {
    let r = match (main, icons_only) {
        (true, false) => widgets::accent_button(ui, icon, label, t, true),
        (false, false) => ui.button(tl!(label)),
        (_, true) => widgets::bar_icon_button(ui, icon, label, t),
    };
    if main || icons_only {
        deck::around(ui, t, &r, 6.0);
    }
    r
}

/// A click of its own, and not the second of a double click: the first one put the button there,
/// under the pointer (Stop where the microphone's was, Send where Stop was).
fn pressed(r: &egui::Response) -> bool {
    r.clicked() && !r.double_clicked() && !r.triple_clicked()
}

/// A bar's two buttons and what is on their left, given its width: `least` is the room it needs
/// for the buttons to keep their words. True for each when clicked: the main one, then Discard.
fn row(ui: &mut Ui, t: &Tokens, main: (Icon, &'static str), least: f32, focus: bool, left: impl FnOnce(&mut Ui)) -> (bool, bool) {
    let words = widgets::primary_button_w(ui, main.1) + 12.0 + widgets::plain_button_w(ui, "Discard") + 2.0 * GAP;
    let icons_only = ui.available_width() - words < least;
    ui.horizontal(|ui| {
        ui.set_min_height(ROW);
        ui.spacing_mut().item_spacing.x = GAP;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let go = action(ui, t, main.0, main.1, true, icons_only);
            if focus {
                go.request_focus();
            }
            let drop = action(ui, t, Icon::Delete, "Discard", false, icons_only);
            ui.with_layout(Layout::left_to_right(Align::Center), left);
            (pressed(&go), pressed(&drop))
        })
        .inner
    })
    .inner
}

/// The recording under way. That only silence comes from the microphone is said in the place of how
/// loud it is, so that nothing moves under the pointer, or under the bar when it takes more than
/// two lines there.
fn recording(ui: &mut Ui, t: &Tokens, take: &Taking, focus: bool, acts: &mut Vec<Action>) {
    let quiet = take.quiet.map(|why| RichText::new(why.said()).size(12.5).color(t.warn));
    let mut said = None;
    let (stop, drop) = row(ui, t, (Icon::RecordStop, "Stop"), 110.0, focus, |ui| {
        mark(ui, t, take);
        if take.heard {
            let room = ui.available_width();
            let g = quiet.clone().map(|q| egui::WidgetText::from(q).into_galley(ui, Some(egui::TextWrapMode::Wrap), room, egui::TextStyle::Body));
            match g.filter(|g| g.rows.len() <= 2) {
                Some(g) => said = Some(ui.label(g)),
                None => levels(ui, t, take),
            }
        } else {
            let g = widgets::one_line(ui, tl!("Opening the microphone…"), theme::regular(13.0), t.dim, ui.available_width());
            ui.label(g);
        }
    });
    if let Some(r) = said.or_else(|| quiet.map(|q| ui.label(q))) {
        // Read out as it comes: whoever doesn't see it has begun to speak.
        ui.ctx().accesskit_node_builder(r.id, |node| node.set_live(egui::accesskit::Live::Polite));
    }
    if stop {
        acts.push(Action::Sound(SoundAct::Stop));
    }
    if drop {
        acts.push(Action::Sound(SoundAct::Discard { what: Voice::Now, sure: false }));
    }
    if take.ms >= SOON {
        ui.label(RichText::new(tl!("Recordings stop after 10 minutes")).size(12.5).color(t.warn));
    }
}

/// What says the microphone is open: a red disc, a ring until it is, and how long it has been.
fn mark(ui: &mut Ui, t: &Tokens, take: &Taking) {
    let time = deck::clock(take.ms);
    let g = ui.painter().layout_no_wrap(time.clone(), theme::regular(14.0), t.text);
    let wide = ui.painter().layout_no_wrap("00:00".into(), theme::regular(14.0), t.text).size().x;
    let (rect, resp) = ui.allocate_exact_size(vec2(18.0 + if take.heard { wide } else { 0.0 }, ROW), Sense::hover());
    let at = egui::pos2(rect.left() + 7.0, rect.center().y);
    if take.heard {
        ui.painter().circle_filled(at, 6.0, t.danger);
        ui.painter().galley(egui::pos2(rect.left() + 20.0, rect.center().y - g.size().y / 2.0), g, t.text);
    } else {
        ui.painter().circle_stroke(at, 5.0, egui::Stroke::new(2.0, t.danger));
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{} {time}", tl!("Recording…"))));
    resp.on_hover_text(tl!("Recordings stop after 10 minutes"));
}

/// How loud it was, the last tenth of a second at the right.
fn levels(ui: &mut Ui, t: &Tokens, take: &Taking) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width().max(0.0), ROW), Sense::hover());
    let step = LEVEL_W + LEVEL_GAP;
    let mut x = rect.right() - LEVEL_W;
    let mut heard = take.levels.iter().rev();
    while x >= rect.left() {
        let level = heard.next();
        // A quiet room is near nothing, a voice in the middle: the bars go over what is between.
        let h = level.map_or(LEVEL_LOW, |l| LEVEL_LOW + ((l - 0.15) / 0.7).clamp(0.0, 1.0) * (LEVEL_H - LEVEL_LOW));
        let bar = egui::Rect::from_center_size(egui::pos2(x + LEVEL_W / 2.0, rect.center().y), vec2(LEVEL_W, h));
        ui.painter().rect_filled(bar, LEVEL_W / 2.0, if level.is_some() { t.accent } else { t.faint.gamma_multiply(0.55) });
        x -= step;
    }
}

/// The recording to be listened to before it goes.
fn review(ui: &mut Ui, t: &Tokens, now: &SoundUi, k: &Kept, focus: bool, acts: &mut Vec<Action>) {
    let send = if k.stage == Stage::Ready { (Icon::Send, "Send") } else { (Icon::Send, "Send again") };
    let id = kept_id(k.n);
    let deck = Deck::new(now, &id, tl!("Voice message"), k.ms, SoundAct::Review(k.n));
    let least = deck.least(ui, None);
    let mut asked = Vec::new();
    let (go, drop) = row(ui, t, send, least, false, |ui| {
        let play = deck.draw(ui, t, ui.available_width(), None, &mut asked);
        if focus {
            play.request_focus();
        }
    });
    acts.append(&mut asked);
    if go {
        acts.push(Action::Sound(SoundAct::Send(k.n)));
    }
    if drop {
        acts.push(Action::Sound(SoundAct::Discard { what: Voice::Kept(k.n), sure: false }));
    }
    for (why, color) in [(k.why.as_ref(), t.dim), (now.failed.get(&id), t.danger)] {
        if let Some(why) = why {
            ui.label(RichText::new(why).size(12.5).color(color));
        }
    }
}

/// Over the box, the recordings of `chat`, or of its `thread`, on their way, and those that weren't
/// sent: each with its controls, why, Discard and Send again.
pub(in super::super) fn waiting(ui: &mut Ui, t: &Tokens, now: &SoundUi, chat: &str, thread: Option<&str>, acts: &mut Vec<Action>) {
    for k in now.kept.iter().filter(|k| k.is_of(chat, thread) && k.stage != Stage::Ready) {
        ui.push_id(("voice", k.n), |ui| {
            boxed(t, t.border).show(ui, |ui| match &k.stage {
                Stage::Failed(why) => {
                    review(ui, t, now, k, false, acts);
                    ui.label(RichText::new(tl!(quatrelle_engine::model::pim::talk::VOICE_KEPT)).size(12.5).color(t.danger));
                    if let Some(why) = why {
                        ui.label(RichText::new(why).size(12.5).color(t.dim));
                    }
                }
                _ => sending(ui, t, k),
            });
        });
        ui.add_space(4.0);
    }
}

/// A recording on its way.
fn sending(ui: &mut Ui, t: &Tokens, k: &Kept) {
    ui.horizontal(|ui| {
        ui.set_width(ui.available_width());
        let (r, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
        icons::paint(ui.painter(), icons::centered(r, 16.0), Icon::Mic, t.dim);
        ui.label(RichText::new(format!("{} · {}", tl!("Voice message"), deck::clock(k.ms))).size(13.0).color(t.text));
        ui.add(egui::Spinner::new().size(12.0).color(t.dim));
        ui.label(RichText::new(tl!("Sending…")).size(13.0).color(t.dim));
    });
}

/// The question before a recording is let go: Discard lets it go; Cancel, Esc or a click outside
/// keep it. The microphone, open still, says so here too. The window's, not a box's.
pub(crate) fn question(now: &SoundUi, ctx: &egui::Context, t: &Tokens, acts: &mut Vec<Action>) {
    let Some(what) = now.asking else { return };
    let mut answer = None;
    let modal = egui::Modal::new(egui::Id::unique("talk-voice-question")).frame(crate::dialogs::dialog_frame(t)).show(ctx, |ui| {
        ui.set_width(340.0_f32.min(ctx.content_rect().width() - 60.0));
        ui.label(RichText::new(tl!("Discard this recording?")).font(theme::bold(18.0)).color(t.text));
        ui.add_space(4.0);
        ui.horizontal(|ui| match (&now.taking, what) {
            (Some(take), Voice::Now) => mark(ui, t, take),
            _ => {
                let long = now.length(what).unwrap_or_default();
                ui.label(RichText::new(format!("{} · {}", tl!("Voice message"), deck::clock(long))).color(t.dim));
            }
        });
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui.button(tl!("Discard")).clicked() {
                answer = Some(SoundAct::Discard { what, sure: true });
            }
            if ui.button(tl!("Cancel")).clicked() {
                answer = Some(SoundAct::Keep);
            }
        });
    });
    if answer.is_none() && modal.should_close() {
        answer = Some(SoundAct::Keep);
    }
    acts.extend(answer.map(Action::Sound));
}
