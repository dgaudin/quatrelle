// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! One's own presence in Talk: the button at the top of the list (a dot, the word of one's status
//! and its message), its menu (Available, Away, Do not disturb, Invisible, a message, taking the
//! message away, and with several accounts which one, or all of them), the window that sets a
//! message (the server's ready-made ones, or a text with an icon, and when it clears itself), and
//! the quiet window told to the engine so the server hears "away" after five minutes with no key
//! or movement.
//!
//! The button is not drawn without a server that has the user status app. The screen only asks:
//! `talk.setStatus`, `talk.setStatusMessage`, `talk.clearStatusMessage` and `talk.predefinedStatuses`
//! do it, and a refusal comes back as a notice.
//!
//! What is hostile here: the status and the ready-made messages came from the server (the engine
//! bounded them; they are put on one line again and cut to the room there is). What the user types
//! is held to the server's limits as it's typed.

use egui::{Event, PopupCloseBehavior, RichText, Sense, Stroke, Ui, vec2};
use quatrelle_engine::Session;
use quatrelle_engine::model::pim::talk::{ClearAfter, MAX_PREDEFINED, SET_TEXT, STATUS_ICON, StatusKind};
use quatrelle_engine::model::pim::teams::one_line;
use serde_json::{Value, json};

use super::presence::{dot, message_of, word};
use crate::dialogs::{buttons, title};
use crate::theme::{self, Tokens};
use crate::{Action, Dialog, UiState, widgets};

/// How often a quiet window is looked at again while an account's presence is kept, in seconds.
const LOOK_EVERY: u64 = 30;
/// The height of the button, and of a ready-made message's row.
const BUTTON_H: f32 = 30.0;

/// The kinds the menu offers, in order.
const KINDS: [(StatusKind, &str); 4] =
    [(StatusKind::Online, "online"), (StatusKind::Away, "away"), (StatusKind::Dnd, "dnd"), (StatusKind::Invisible, "invisible")];

/// What a kind is called to oneself: "Invisible" is what the user chose (others see "Offline").
pub(crate) fn own_word(kind: StatusKind) -> &'static str {
    match kind {
        StatusKind::Invisible => tl!("Invisible"),
        k => word(k),
    }
}

/// The account a status is set for: the one picked in the menu, else the open conversation's, else
/// the first with the app.
fn target(s: &Session, ui_state: &UiState) -> Option<String> {
    let usable = s.talk_chats.status_accounts();
    ui_state.talk_status_account.clone().filter(|a| usable.contains(a)).or_else(|| s.talk_chats.status_account())
}

/// What the user's account is called in the menu.
fn name_of(s: &Session, account: &str) -> String {
    s.account(account).map(|a| widgets::shorten(&one_line(&a.config.email), 40)).unwrap_or_default()
}

/// The params every status command takes to name its accounts.
fn whose(account: &str, all: bool) -> Value {
    json!({"account": account, "all": all})
}

/// The button at the top of the list, and its menu. Nothing without a server that has the user
/// status app.
pub(super) fn button(s: &Session, ui_state: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let usable = s.talk_chats.status_accounts();
    let Some(account) = target(s, ui_state) else {
        ui_state.talk_status_all = false;
        ui_state.talk_status_account = None;
        return;
    };
    let t = ui_state.tokens;
    let own = s.talk_chats.own(&account);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), BUTTON_H), Sense::click());
    let fill = if resp.hovered() { t.hover } else { t.surface };
    ui.painter().rect(rect, 6.0, fill, Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
    let mut said = Vec::new();
    let mut x = rect.left() + 12.0;
    match own {
        Some(own) => {
            dot(ui.painter(), &t, egui::pos2(x + 2.0, rect.center().y), own.status.kind);
            x += 16.0;
            let w = own_word(own.status.kind);
            let g = widgets::one_line(ui, w, theme::regular(13.0), t.text, (rect.right() - x - 24.0).max(20.0));
            let width = g.size().x;
            ui.painter().galley(egui::pos2(x, rect.center().y - g.size().y / 2.0), g, t.text);
            said.push(w.to_string());
            x += width + 8.0;
            if let Some(line) = message_of(&own.status, s.clock.now) {
                let g = widgets::one_line(ui, &line, theme::regular(12.5), t.dim, (rect.right() - x - 24.0).max(20.0));
                ui.painter().galley(egui::pos2(x, rect.center().y - g.size().y / 2.0), g, t.dim);
                said.push(line);
            }
        }
        None => {
            let w = tl!("Set your status");
            let g = widgets::one_line(ui, w, theme::regular(13.0), t.dim, (rect.right() - x - 24.0).max(20.0));
            ui.painter().galley(egui::pos2(x, rect.center().y - g.size().y / 2.0), g, t.dim);
            said.push(w.to_string());
        }
    }
    let arrow = egui::Rect::from_center_size(egui::pos2(rect.right() - 12.0, rect.center().y), vec2(10.0, 10.0));
    ui.painter().text(arrow.center(), egui::Align2::CENTER_CENTER, "▾", theme::regular(11.0), t.dim);
    widgets::named(ui, &resp, &said.join(", "), true, None);
    let resp = resp.on_hover_text(tl!("Set your status"));
    let menu_id = resp.id.with("menu");
    egui::Popup::menu(&resp).id(menu_id).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_min_width(220.0);
        menu(s, ui_state, ui, &t, &account, &usable, acts);
    });
    // The picks of the menu hold only while it is open.
    if !egui::Popup::is_id_open(ui.ctx(), menu_id) {
        ui_state.talk_status_all = false;
        ui_state.talk_status_account = None;
    }
    ui.add_space(6.0);
}

/// The menu: the kinds, the message, and whose status it is.
fn menu(s: &Session, ui_state: &mut UiState, ui: &mut Ui, t: &Tokens, account: &str, usable: &[String], acts: &mut Vec<Action>) {
    let own = s.talk_chats.own(account);
    let current = own.map(|o| o.status.kind);
    let several = usable.len() > 1;
    if several {
        ui.label(RichText::new(tf!("For {account}", account = name_of(s, account))).color(t.dim).size(12.0));
        for other in usable {
            if other != account && ui.selectable_label(false, name_of(s, other)).clicked() {
                ui_state.talk_status_account = Some(other.clone());
            }
        }
        ui.checkbox(&mut ui_state.talk_status_all, tl!("For all my accounts"));
        ui.separator();
    }
    let all = several && ui_state.talk_status_all;
    for (kind, id) in KINDS {
        let clicked = ui
            .horizontal(|ui| {
                let (at, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                dot(ui.painter(), t, at.center(), kind);
                ui.selectable_label(current == Some(kind), own_word(kind)).clicked()
            })
            .inner;
        if clicked {
            let mut p = whose(account, all);
            p["status"] = json!(id);
            acts.push(Action::Run("talk.setStatus", p));
            ui.close();
        }
    }
    ui.separator();
    if ui.button(tl!("Set a message…")).clicked() {
        acts.extend(open(s, account, all));
        ui.close();
    }
    let has_message = own.and_then(|o| message_of(&o.status, s.clock.now)).is_some();
    if ui.add_enabled(has_message, egui::Button::new(tl!("Clear the message"))).clicked() {
        acts.push(Action::Run("talk.clearStatusMessage", whose(account, all)));
        ui.close();
    }
}

/// What a click on "Set a message…" does: the ready-made messages are asked for, and the window
/// opens with the message there is.
fn open(s: &Session, account: &str, all: bool) -> Vec<Action> {
    let mut b = StatusBox::new(account, all);
    if let Some((icon, text)) = s.talk_chats.own(account).and_then(|o| o.status.shown_message(s.clock.now)) {
        // What was set elsewhere may be longer than what can be set here: cut to it, without the
        // "…" of a message that was cut for showing.
        b.icon = icon.to_string();
        b.message =
            if text.chars().count() > SET_TEXT { text.chars().take(SET_TEXT).collect::<String>().trim_end().to_string() } else { text.to_string() };
    }
    vec![Action::Run("talk.predefinedStatuses", json!({"account": account})), Action::Dialog(Dialog::TalkStatus(b))]
}

/// The window that sets a message: what is typed, the ready-made one picked, when it clears.
#[derive(Clone, Debug)]
pub struct StatusBox {
    pub icon: String,
    pub message: String,
    /// When it clears: `never`, `today`, `week`, or minutes (`30m`).
    pub clear: String,
    /// The minutes of a ready-made message's own time when none of the fixed ones is it.
    pub extra: Option<u32>,
    /// The ready-made message picked (its id), until the text is changed by hand.
    pub picked: Option<String>,
    pub account: String,
    pub all: bool,
    pub error: Option<String>,
}

impl StatusBox {
    pub(crate) fn new(account: &str, all: bool) -> StatusBox {
        StatusBox {
            icon: String::new(),
            message: String::new(),
            clear: "never".into(),
            extra: None,
            picked: None,
            account: account.to_string(),
            all,
            error: None,
        }
    }
}

/// The times a message clears at that are always offered, as the command says them.
const CLEARS: [&str; 6] = ["never", "30m", "60m", "240m", "today", "week"];

/// What a time is called, in the interface's language; none for minutes that aren't a fixed one.
fn clear_label(word: &str) -> Option<&'static str> {
    Some(match word {
        "never" => tl!("Don't clear"),
        "30m" => tl!("30 minutes"),
        "60m" => tl!("1 hour"),
        "240m" => tl!("4 hours"),
        "today" => tl!("Today"),
        "week" => tl!("This week"),
        _ => return None,
    })
}

/// The word the command takes for a ready-made message's own time, and the minutes to offer when
/// it is none of the fixed ones.
fn clear_word(c: ClearAfter) -> (String, Option<u32>) {
    match c {
        ClearAfter::Never | ClearAfter::Minutes(0) => ("never".into(), None),
        ClearAfter::Today => ("today".into(), None),
        ClearAfter::Week => ("week".into(), None),
        ClearAfter::Minutes(n) => (format!("{n}m"), (![30, 60, 240].contains(&n)).then_some(n)),
    }
}

/// The window: whether it stays open.
pub(crate) fn draw_box(ui: &mut Ui, b: &mut StatusBox, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(420.0);
    title(ui, t, "Status message");
    ui.horizontal(|ui| {
        let icon = egui::TextEdit::singleline(&mut b.icon).hint_text(tl!("Message icon")).char_limit(STATUS_ICON).desired_width(52.0);
        if ui.add(icon).changed() {
            b.picked = None;
        }
        let text = egui::TextEdit::singleline(&mut b.message).hint_text(tl!("Status message")).char_limit(SET_TEXT).desired_width(f32::INFINITY);
        let r = ui.add(text);
        if r.changed() {
            b.picked = None;
        }
        if ui.memory(|m| m.focused().is_none()) {
            r.request_focus();
        }
    });
    ui.add_space(4.0);
    ready_made(ui, b, s, t);
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(tl!("Clear after")).color(t.dim));
        let mut options: Vec<(String, String)> = CLEARS.iter().map(|w| (w.to_string(), clear_label(w).unwrap_or_default().to_string())).collect();
        if let Some(n) = b.extra {
            options.push((format!("{n}m"), tf!("{n} minutes", n = n)));
        }
        let shown = options.iter().find(|(w, _)| *w == b.clear).map(|(_, l)| l.clone()).unwrap_or_default();
        egui::ComboBox::from_id_salt("talk-status-clear").selected_text(shown).show_ui(ui, |ui| {
            for (word, label) in options {
                ui.selectable_value(&mut b.clear, word, label);
            }
        });
    });
    if let Some(e) = &b.error {
        ui.label(RichText::new(e.as_str()).color(t.danger).small());
    }
    let ready = b.picked.is_some() || !b.message.trim().is_empty();
    let (ok, cancel) = buttons(ui, t, "Save", ready);
    if ok {
        b.error = None;
        let mut p = whose(&b.account, b.all);
        p["clear"] = json!(b.clear);
        match &b.picked {
            Some(id) => p["predefined"] = json!(id),
            None => {
                p["message"] = json!(b.message.trim());
                p["icon"] = json!(b.icon.trim());
            }
        }
        acts.push(Action::Submit("talk.setStatusMessage", p));
    }
    !cancel
}

/// The server's ready-made messages, one row each (at most [`MAX_PREDEFINED`]): a click fills the
/// icon, the text and the time from it.
fn ready_made(ui: &mut Ui, b: &mut StatusBox, s: &Session, t: &Tokens) {
    // A ready-made message is one server's: it isn't offered for "all my accounts" over several.
    if b.all && s.talk_chats.status_accounts().len() > 1 {
        return;
    }
    let Some((_, _, list)) = s.talk_chats.predefined.as_ref().filter(|(_, a, _)| *a == b.account) else { return };
    if list.is_empty() {
        return;
    }
    let shown = list.get(..MAX_PREDEFINED.min(list.len())).unwrap_or_default();
    egui::ScrollArea::vertical().id_salt("talk-status-ready").max_height(150.0).show(ui, |ui| {
        for p in shown {
            let line = match one_line(&p.icon).as_str() {
                "" => one_line(&p.message),
                icon => format!("{icon} {}", one_line(&p.message)),
            };
            let on = b.picked.as_deref() == Some(p.id.as_str());
            let r = ui.selectable_label(on, RichText::new(widgets::shorten(&line, 70)).color(t.text));
            if r.clicked() {
                b.icon = p.icon.chars().take(STATUS_ICON).collect();
                b.message = p.message.chars().take(SET_TEXT).collect();
                (b.clear, b.extra) = clear_word(p.clear);
                b.picked = Some(p.id.clone());
            }
        }
    });
}

/// Called every wake: the engine told how long the window has been quiet (no key, no movement, no
/// click, no focus), and woken now and then to see the five minutes pass.
pub(crate) fn idle(s: &mut Session, ui_state: &mut UiState, ctx: &egui::Context) {
    let (now, active) = ctx.input(|i| (i.time, i.events.iter().any(is_activity)));
    if active || ui_state.talk_active_at <= 0.0 || ui_state.talk_active_at > now {
        ui_state.talk_active_at = now;
    }
    let quiet = (now - ui_state.talk_active_at).max(0.0);
    ui_state.quiet = if quiet.is_finite() { quiet as u64 } else { 0 };
    s.talk_idle(ui_state.quiet);
    if !s.talk_chats.status_accounts().is_empty() {
        ctx.request_repaint_after(std::time::Duration::from_secs(LOOK_EVERY));
    }
}

/// Whether an event of the window is the user at it.
fn is_activity(e: &Event) -> bool {
    matches!(
        e,
        Event::Key { pressed: true, .. }
            | Event::Text(_)
            | Event::PointerMoved(_)
            | Event::PointerButton { .. }
            | Event::MouseWheel { .. }
            | Event::Touch { .. }
            | Event::WindowFocused(true)
    )
}
