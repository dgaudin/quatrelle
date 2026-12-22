// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The controls of a sound, the same for the user's recording and for a message's: play or pause,
//! where it is (a line to click or drag on), the time. With the keyboard on one of them, Space
//! plays or pauses, ← and → go back and forth by [`STEP`] milliseconds.

use egui::{Key, Modifiers, Response, Sense, Ui, vec2};

use super::{SoundAct, SoundUi};
use crate::icons::{self, Icon};
use crate::theme::{self, Tokens};
use crate::{Action, i18n, widgets};

/// How far an arrow key goes, in milliseconds.
const STEP: u64 = 5_000;
/// The round button's side.
pub(crate) const BUTTON: f32 = 28.0;
/// How tall a row of controls is.
pub(crate) const ROW: f32 = 30.0;
/// The gap between two controls.
pub(crate) const GAP: f32 = 8.0;
/// The size of the times.
const TIME: f32 = 12.5;
/// Half the line's knob.
const KNOB: f32 = 6.0;

/// `ms` as a clock says it: `0:07`, `12:30`, `1:02:03`.
pub(crate) fn clock(ms: u64) -> String {
    let s = ms / 1_000;
    let (h, m, s) = (s / 3_600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// A speed as its button says it, in the interface's way with decimals: `1×`, `1.5×`.
pub(crate) fn speed_text(percent: u16) -> String {
    let (whole, tenths) = (percent / 100, percent % 100 / 10);
    let point = if i18n::current().decimal_comma() { ',' } else { '.' };
    if tenths == 0 { format!("{whole}×") } else { format!("{whole}{point}{tenths}×") }
}

/// A line around the control that has the keyboard.
pub(crate) fn around(ui: &Ui, t: &Tokens, r: &Response, radius: f32) {
    if r.has_focus() {
        ui.painter().rect_stroke(r.rect.expand(1.5), radius + 1.5, egui::Stroke::new(1.5, t.accent), egui::StrokeKind::Outside);
    }
}

/// How wide a time as long as `total` is.
fn time_w(ui: &Ui, text: &str) -> f32 {
    // Every digit takes the widest one's room: the time doesn't move the rest as it runs.
    let wide: String = text.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
    ui.painter().layout_no_wrap(wide, theme::regular(TIME), egui::Color32::PLACEHOLDER).size().x.ceil() + 2.0
}

/// A sound's controls.
pub(crate) struct Deck<'a> {
    pub(crate) id: &'a str,
    /// What a screen reader calls it.
    pub(crate) name: &'a str,
    /// What plays it.
    pub(crate) play: SoundAct,
    /// It is being fetched.
    pub(crate) busy: bool,
    /// Where it is and how long it is, in milliseconds (0: not known).
    at: u64,
    total: u64,
    /// It is heard now.
    going: bool,
}

impl<'a> Deck<'a> {
    /// The controls of the sound `id`, `length` milliseconds long as far as is known.
    pub(crate) fn new(now: &SoundUi, id: &'a str, name: &'a str, length: u64, play: SoundAct) -> Deck<'a> {
        let kept = now.fetched.iter().find(|f| f.id == id);
        let going = now.playing.as_ref().is_some_and(|p| p.id == id && !p.paused && !p.ended);
        let (at, total) = kept.map_or((0, 0), |f| (f.ms, f.total));
        Deck { id, name, play, busy: false, at, total: if total > 0 { total } else { length }, going }
    }

    /// `0:04 / 0:12`, or how long it is alone before it is played; nothing while neither is known.
    fn time(&self) -> String {
        match (self.at, self.total) {
            (0, 0) => String::new(),
            (at, 0) => clock(at),
            (at, total) => format!("{} / {}", clock(at.min(total)), clock(total)),
        }
    }

    /// The widest its time gets.
    fn widest(&self) -> String {
        if self.total == 0 { self.time() } else { format!("{0} / {0}", clock(self.total)) }
    }

    /// Room the button and the time take, and the line's at its shortest.
    pub(crate) fn least(&self, ui: &Ui, instead: Option<&str>) -> f32 {
        BUTTON + GAP + 48.0 + GAP + time_w(ui, instead.unwrap_or(&self.widest()))
    }

    /// The button, the line and the time (or `instead` of it), over `width`; the button's response.
    pub(crate) fn draw(&self, ui: &mut Ui, t: &Tokens, width: f32, instead: Option<&str>, acts: &mut Vec<Action>) -> Response {
        let act = |a: SoundAct| Action::Sound(a);
        ui.spacing_mut().item_spacing.x = GAP;
        let toggle = if self.going { SoundAct::Pause } else { self.play.clone() };
        let play = self.button(ui, t);
        let time = instead.map_or_else(|| self.time(), str::to_string);
        let time_room = if time.is_empty() { 0.0 } else { time_w(ui, instead.unwrap_or(&self.widest())) + GAP };
        let (track, sought) = self.track(ui, t, (width - BUTTON - GAP - time_room).max(20.0));
        if !time.is_empty() {
            let (r, _) = ui.allocate_exact_size(vec2(time_room - GAP, BUTTON), Sense::hover());
            let g = ui.painter().layout_no_wrap(time, theme::regular(TIME), t.dim);
            ui.painter().galley(egui::pos2(r.left(), r.center().y - g.size().y / 2.0), g, t.dim);
        }
        if play.clicked() && !self.busy {
            acts.push(act(toggle.clone()));
        }
        if let Some(ms) = sought {
            acts.push(act(SoundAct::Seek { id: self.id.to_string(), ms }));
        }
        if play.has_focus() || track.has_focus() {
            // ← and → are the sound's, not egui's way to the next control.
            let filter = egui::EventFilter { horizontal_arrows: true, ..Default::default() };
            for id in [play.id, track.id] {
                ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
            }
            let (back, on) = ui
                .input_mut(|i| (i.count_and_consume_key(Modifiers::NONE, Key::ArrowLeft), i.count_and_consume_key(Modifiers::NONE, Key::ArrowRight)));
            let by = |n: usize| STEP.saturating_mul(u64::try_from(n).unwrap_or(u64::MAX));
            let to = self.at.saturating_add(by(on)).saturating_sub(by(back)).min(self.total);
            if (back > 0 || on > 0) && self.total > 0 && to != self.at {
                acts.push(act(SoundAct::Seek { id: self.id.to_string(), ms: to }));
            }
        }
        // Space on the line, a click without the pointer: as on the button.
        if track.clicked() && !track.clicked_by(egui::PointerButton::Primary) && !self.busy {
            acts.push(act(toggle));
        }
        play
    }

    /// The round button: play, pause, or a wheel while the sound is fetched.
    fn button(&self, ui: &mut Ui, t: &Tokens) -> Response {
        let (rect, resp) = ui.allocate_exact_size(vec2(BUTTON, BUTTON), Sense::click());
        let (icon, label) = if self.going { (Icon::Pause, tl!("Pause")) } else { (Icon::Play, tl!("Play")) };
        widgets::named(ui, &resp, &format!("{label}: {}", self.name), !self.busy, None);
        around(ui, t, &resp, BUTTON / 2.0);
        if self.busy {
            egui::Spinner::new().color(t.accent).paint_at(ui, rect.shrink(5.0));
            return resp.on_hover_text(tl!("Downloading…"));
        }
        ui.painter().circle_filled(rect.center(), BUTTON / 2.0, if resp.hovered() { t.accent.gamma_multiply(0.88) } else { t.accent });
        icons::paint(ui.painter(), icons::centered(rect, 14.0), icon, t.on_accent);
        resp.on_hover_text(label)
    }

    /// The line, `width` long, its knob where the sound is; the place clicked, or let go of.
    fn track(&self, ui: &mut Ui, t: &Tokens, width: f32) -> (Response, Option<u64>) {
        let known = self.total > 0;
        let (rect, resp) = ui.allocate_exact_size(vec2(width, BUTTON), if known { Sense::click_and_drag() } else { Sense::hover() });
        let line = egui::Rect::from_center_size(rect.center(), vec2((width - 2.0 * KNOB).max(1.0), 4.0));
        let place = |x: f32| (f64::from(((x - line.left()) / line.width()).clamp(0.0, 1.0)) * self.total as f64) as u64;
        let pointed = resp.interact_pointer_pos().map(|p| place(p.x));
        let held = pointed.filter(|_| resp.dragged() || resp.is_pointer_button_down_on());
        // Let go outside the window, the pointer has no place any more: the last one held.
        let last = resp.id.with("held");
        if let Some(ms) = held {
            ui.data_mut(|d| d.insert_temp(last, ms));
        }
        let let_go = resp.clicked_by(egui::PointerButton::Primary) || resp.drag_stopped();
        let sought = if let_go {
            let held = ui.data_mut(|d| d.remove_temp::<u64>(last));
            pointed.or(held)
        } else {
            None
        };
        let at = sought.or(held).unwrap_or(self.at).min(self.total);
        let part = if known { (at as f64 / self.total as f64) as f32 } else { 0.0 };
        let knob = egui::pos2(line.left() + part * line.width(), line.center().y);
        ui.painter().rect_filled(line, 2.0, t.faint.gamma_multiply(0.55));
        ui.painter().rect_filled(egui::Rect::from_min_max(line.min, egui::pos2(knob.x, line.bottom())), 2.0, t.accent);
        if known {
            ui.painter().circle_filled(knob, if resp.hovered() || held.is_some() { KNOB + 1.0 } else { KNOB }, t.accent);
        }
        let (secs, name) = (at as f64 / 1_000.0, self.name);
        resp.widget_info(|| egui::WidgetInfo::slider(known && ui.is_enabled(), secs, name));
        if known {
            around(ui, t, &resp, 4.0);
        }
        (resp, sought)
    }
}

/// The speed's button: the next of [`crate::SPEEDS`] on a click.
pub(crate) fn speed_button(ui: &mut Ui, t: &Tokens, now: &SoundUi, acts: &mut Vec<Action>) {
    let (rect, resp) = ui.allocate_exact_size(vec2(SPEED_W, 24.0), Sense::click());
    let text = speed_text(now.at_speed());
    let about = tl!("Playback speed: the voice gets higher with it");
    widgets::named(ui, &resp, &format!("{about}: {text}"), true, None);
    around(ui, t, &resp, 4.0);
    if resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, t.hover);
    }
    let color = if now.at_speed() == crate::SPEEDS[0] && !resp.hovered() { t.dim } else { t.text };
    let g = ui.painter().layout_no_wrap(text, theme::regular(TIME), color);
    ui.painter().galley(rect.center() - g.size() / 2.0, g, color);
    if resp.on_hover_text(about).clicked() {
        let at = crate::SPEEDS.iter().position(|s| *s == now.at_speed()).unwrap_or(0);
        let next = crate::SPEEDS.get(at + 1).copied().unwrap_or(crate::SPEEDS[0]);
        acts.push(Action::Sound(SoundAct::Speed(next)));
    }
}

/// How wide the speed's button is.
pub(crate) const SPEED_W: f32 = 36.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_and_a_speed_are_said_shortly() {
        assert_eq!([0, 7_999, 60_000, 750_000, 3_723_000].map(clock), ["0:00", "0:07", "1:00", "12:30", "1:02:03"]);
        assert_eq!(clock(u64::MAX).split(':').count(), 3);
        assert_eq!(crate::SPEEDS.map(speed_text), ["1×", "1.5×", "2×"]);
        i18n::set_current(i18n::Lang::from_code("fr").unwrap());
        assert_eq!(speed_text(150), "1,5×");
        i18n::set_current(i18n::Lang::EN);
    }
}
