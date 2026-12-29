// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Sending the message being written: its tall Send button, why it can't go from its account
//! (said over the form and when Send is pressed), and when it's held back to go (Delay
//! Delivery's menu).

use super::*;
use crate::pim_dialogs::pickers;

/// When to send a held-back message.
pub(crate) fn delay_menu(ui: &mut Ui, t: &Tokens, c: &mut quatrelle_engine::Compose, clock: &dates::Clock) {
    when_menu(ui, t, egui::Id::unique(("delay-custom", c.id)), &mut c.send_after, clock);
}

/// The day and the time being written in the menu, and what is open to pick one from.
#[derive(Clone)]
struct OwnTime {
    day: String,
    time: String,
    /// The pass they were last drawn in.
    last: u64,
    /// What is open under them, and since which pass.
    picking: Option<(Picking, u64)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Picking {
    Day,
    Time,
}

impl OwnTime {
    /// `what`'s button pressed: open, in place of the other's; pressed again, closed.
    fn pick(&mut self, what: Picking, pass: u64) {
        self.picking = self.picking.is_none_or(|(open, _)| open != what).then_some((what, pass));
    }
}

/// When something written is to go (`go`, in seconds since 1970; none: as it is sent): in an hour,
/// tomorrow or Monday morning, a time of one's own, or at once again. `id`: what is written, for the
/// time being typed to be kept while its menu is open.
pub(crate) fn when_menu(ui: &mut Ui, t: &Tokens, id: egui::Id, go: &mut Option<i64>, clock: &dates::Clock) {
    let today = dates::today(clock);
    let at = |day: i64, minutes: i64| clock.utc(day.saturating_mul(86_400).saturating_add(minutes * 60));
    let weekday = (today + 3).rem_euclid(7);
    let presets = [
        ("In 1 hour", (clock.now + 3600) / 60 * 60),
        ("Tomorrow morning", at(today + 1, 8 * 60)),
        ("Monday morning", at(today + 7 - weekday, 8 * 60)),
    ];
    for (label, when) in presets {
        let clicked = ui
            .horizontal(|ui| {
                let r = ui.selectable_label(*go == Some(when), tl!(label));
                ui.label(RichText::new(crate::i18n::date(&dates::full_time(when, clock))).color(t.faint).small());
                r.clicked()
            })
            .inner;
        if clicked {
            *go = Some(when);
            ui.close();
        }
    }
    ui.separator();
    // A day and time of one's own (local), kept while the menu is open; opened again, the time set.
    let pass = ui.ctx().cumulative_pass_nr();
    let kept = ui.data(|d| d.get_temp::<OwnTime>(id)).filter(|o| pass.saturating_sub(o.last) <= 1);
    let mut own = kept.unwrap_or_else(|| {
        let c0 = dates::civil(go.unwrap_or(clock.now + 3600), clock);
        OwnTime {
            day: format!("{:04}-{:02}-{:02}", c0.year, c0.month, c0.day),
            time: format!("{:02}:{:02}", c0.hour, c0.minute),
            last: pass,
            picking: None,
        }
    });
    own.last = pass;
    ui.label(RichText::new(tl!("Don't send before")).color(t.dim).small());
    let ahead = |own: &OwnTime| parse_local(&own.day, &own.time).map(|(d, m)| at(d, m)).filter(|w| *w > clock.now);
    let (mut done, mut changed) = (false, false);
    ui.horizontal(|ui| {
        let d = ui.add(egui::TextEdit::singleline(&mut own.day).desired_width(90.0).hint_text(tl!("YYYY-MM-DD")));
        if widgets::tiny_icon_button(ui, Icon::Calendar, "Pick a day", t).clicked() {
            own.pick(Picking::Day, pass);
        }
        let h = ui.add(egui::TextEdit::singleline(&mut own.time).desired_width(50.0).hint_text("HH:MM"));
        if widgets::tiny_icon_button(ui, Icon::ChevronDown, "Pick a time", t).clicked() {
            own.pick(Picking::Time, pass);
        }
        let ready = ahead(&own).is_some();
        done = ready && (d.lost_focus() || h.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter));
        done |= ui.add_enabled(ready, egui::Button::new(tl!("Set"))).clicked();
        changed = d.changed() || h.changed();
    });
    // Under them, the month or the hours asked for, until one is clicked.
    if let Some((what, since)) = own.picking {
        let picked = match what {
            Picking::Day => pickers::month_in_place(ui, t, id, &mut own.day, today, since == pass),
            // (Measured first, then drawn: a few frames to come to the hour written.)
            Picking::Time => pickers::hours(ui, &mut own.time, 150.0, pass.saturating_sub(since) < 3),
        };
        if picked {
            (own.picking, changed) = (None, true);
        }
    }
    // What's typed or picked counts at once: left to Set, a time typed and not set was left out
    // without a word, and the message went at another.
    if let Some(w) = ahead(&own).filter(|_| done || changed) {
        *go = Some(w);
    }
    if ahead(&own).is_none() && parse_local(&own.day, &own.time).is_some() {
        ui.label(RichText::new(tl!("Pick a time in the future.")).color(t.danger).small());
    }
    ui.data_mut(|d| d.insert_temp(id, own));
    if done {
        ui.close();
    }
    if go.is_some() {
        ui.separator();
        if ui.button(tl!("Send right away")).clicked() {
            *go = None;
            ui.close();
        }
    }
}

/// A local `YYYY-MM-DD` and `HH:MM` (or `HHhMM`, as French writes it) as (day, minutes into it).
pub(crate) fn parse_local(day: &str, time: &str) -> Option<(i64, i64)> {
    if !quatrelle_engine::model::job::is_day(day.trim()) {
        return None;
    }
    let d = day.trim();
    let num = |a: usize, z: usize| d.get(a..z).and_then(|x| x.parse::<u32>().ok());
    let days = dates::days_from_civil(i64::from(num(0, 4)?), num(5, 7)?, num(8, 10)?);
    let (h, m) = time.trim().split_once([':', 'h', 'H'])?;
    let (h, m) = (h.trim().parse::<i64>().ok()?, m.trim().parse::<i64>().ok()?);
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some((days, h * 60 + m))
}

/// Send's width: as its word needs in the language shown, at least 66 (upstream #376: in Russian
/// "Отправить" ran past its right edge, its icon stood out on the left).
fn send_w(ui: &Ui) -> f32 {
    let widest = [tl!("Send"), tl!("Sending…")]
        .into_iter()
        .map(|l| ui.painter().layout_no_wrap(l.to_string(), theme::regular(12.5), egui::Color32::PLACEHOLDER).size().x)
        .fold(0.0, f32::max);
    (widest.ceil() + 16.0).max(66.0)
}

/// Where the rows under Send start: past it and its gap.
pub(super) fn send_col(ui: &Ui) -> f32 {
    send_w(ui) + 10.0
}

/// Outlook's tall Send button beside the address rows. `blocked`: why the message can't go from
/// its account; it's drawn off, and a click says why.
pub(super) fn send_button(ui: &mut Ui, t: &Tokens, height: f32, sending: bool, blocked: Option<&str>) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(send_w(ui), height), if sending { Sense::hover() } else { Sense::click() });
    let on = !sending && blocked.is_none();
    crate::widgets::named(ui, &resp, if sending { tl!("Sending…") } else { tl!("Send") }, on, None);
    let fill = if resp.hovered() && on { t.hover } else { t.surface };
    ui.painter().rect(rect, 4.0, fill, egui::Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
    let icon = egui::Rect::from_center_size(rect.center() - vec2(0.0, 10.0), vec2(24.0, 24.0));
    icons::paint(ui.painter(), icon, Icon::Send, if on { t.accent } else { t.dim });
    let label = if sending { tl!("Sending…") } else { tl!("Send") };
    ui.painter().text(rect.center() + vec2(0.0, 16.0), egui::Align2::CENTER_CENTER, label, theme::regular(12.5), if on { t.text } else { t.dim });
    resp.on_hover_text(blocked.unwrap_or(tl!("Send (Ctrl+Enter)")))
}

/// Why a message can't be sent from its account, as the window says it: what's wrong, then
/// what to do about it (none when the first says it).
pub(crate) fn send_block_lines(b: SendBlock) -> (&'static str, Option<&'static str>) {
    let add = Some(tl!("Add an account to send mail."));
    match b {
        SendBlock::NoAccount => (tl!("Add an account to send mail."), None),
        SendBlock::DataFile => (tl!("Mail can't be sent from an Outlook data file."), add),
        SendBlock::NoServer => (tl!("Mail can't be sent from a mailbox kept only on this computer."), add),
        SendBlock::NoOutgoingServer => {
            (tl!("This account has no outgoing (SMTP) server."), Some(tl!("Add one in its account settings to send mail.")))
        }
    }
}

/// [`send_block_lines`] as one text (the alert Send brings up, Send's hover).
pub(crate) fn send_block_text(b: SendBlock) -> String {
    match send_block_lines(b) {
        (what, Some(todo)) => format!("{what}\n{todo}"),
        (what, None) => what.to_string(),
    }
}

/// Over the form, why the message can't be sent, as the reading pane's bars say what's wrong
/// with a message: a warning, what's wrong, what to do in small under it, and Add an account
/// when one would send it.
pub(super) fn send_block_bar(ui: &mut Ui, t: &Tokens, b: SendBlock, acts: &mut Vec<Action>) {
    let (what, todo) = send_block_lines(b);
    egui::Frame::new().fill(t.warn.gamma_multiply(0.12)).corner_radius(6).inner_margin(Margin::symmetric(10, 7)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            icons::paint(ui.painter(), r, Icon::Warning, t.warn);
            ui.vertical(|ui| {
                ui.add(egui::Label::new(RichText::new(what).color(t.text)).wrap());
                ui.horizontal_wrapped(|ui| {
                    if let Some(todo) = todo {
                        ui.label(RichText::new(todo).color(t.dim).small());
                    }
                    if b != SendBlock::NoOutgoingServer && ui.link(RichText::new(tl!("Add an account")).small()).clicked() {
                        acts.push(Action::Dialog(crate::Dialog::add_account()));
                    }
                });
            });
        });
    });
}
