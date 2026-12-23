// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The Reminders window: calendar reminders that have come due (Outlook's own window lists them
//! the same way), each to dismiss, snooze or open; and a desktop notification when one comes.
//! A conversation's message reminder (Talk's or Teams') says whose message it is and where, a
//! guest marked as one; Open Item goes to the message in its service's module, its conversation
//! opened if it wasn't, by that service's own commands.
//! A window of its own, over every other, when the option says so (the main window minimized
//! or behind others, it still shows); inside the main window otherwise (and in the browser).

use egui::{Margin, RichText, Ui, vec2};
use quatrelle_engine::model::dates;
use quatrelle_engine::{ChatService, DueReminder, Session};
use serde_json::json;

use crate::app::{Caught, guarded_window};
use crate::theme::Tokens;
use crate::{Action, Dialog, widgets};

/// How often the due list is worked out again.
const EVERY_SECS: i64 = 15;
/// The snoozes offered, in minutes (Outlook's list); negative: minutes before the start.
const SNOOZES: [i64; 10] = [5, 10, 15, 30, 60, 120, 240, 480, 1440, 0];
/// "Before start" choices go in as this minus the minutes (so 0 before start is `BEFORE`).
const BEFORE: i64 = -1;

/// What the window keeps between frames.
#[derive(Clone, Debug, Default)]
pub struct State {
    /// The reminders due, as last worked out, and when.
    pub due: Vec<DueReminder>,
    pub checked: i64,
    /// The one picked in the list.
    pub selected: Option<String>,
    /// The snooze picked (minutes; [`BEFORE`] for "0 minutes before start").
    pub snooze: i64,
    /// Closed with these due: shown again only when another comes.
    pub closed: std::collections::BTreeSet<String>,
    /// Told on the desktop already.
    pub notified: std::collections::BTreeSet<String>,
    /// Told on the desktop, and no longer due: their notifications to take back.
    pub gone: Vec<String>,
    /// What the list was worked out from ([`signature`]): when it changes (a reminder answered,
    /// an event changed), it's worked out again at once.
    pub signature: u64,
    /// In tests, the window's drawing panics.
    #[cfg(test)]
    pub(crate) test_panic: bool,
}

/// A digest of what decides the due list: the answers given and the events, by the calendar's
/// revision (each change to it counts one) rather than by the events themselves: worked out on
/// every frame, a pass through 25,000 appointments took 3 % of the window's time (27/10).
fn signature(s: &Session) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |v: u64| h = (h ^ v).wrapping_mul(0x0100_0000_01b3);
    mix(s.prefs.reminders.len() as u64);
    for (k, v) in &s.prefs.reminders {
        mix(k.len() as u64);
        mix(*v as u64);
    }
    mix(s.pim_revision);
    for p in s.pim.values() {
        mix(p.events.len() as u64);
    }
    // A flagged message's reminder comes from the mail, not the calendar.
    mix(s.todo_stamp());
    // A conversation's message's, from what its server said (Talk) or kept here (Teams).
    mix(s.talk_chats.reminders_due.len() as u64);
    for r in &s.talk_chats.reminders_due {
        mix(r.at as u64);
        mix((r.room.len() + r.message.len()) as u64);
    }
    for r in s.teams.local.values().flat_map(|c| &c.reminders) {
        mix(r.at as u64);
        mix((r.room.len() + r.message.len()) as u64);
    }
    h
}

/// What a reminder is called, in the window and on the desktop: its event's, task's or message's
/// subject; for a conversation's message, whose it is and in which conversation.
pub(crate) fn headline(r: &DueReminder) -> String {
    let Some(c) = &r.chat else { return r.summary.clone() };
    let service = match c.service {
        ChatService::Talk => tl!("Talk"),
        ChatService::Teams => tl!("Teams"),
    };
    let conversation = if c.conversation.is_empty() { service.to_string() } else { c.conversation.clone() };
    match c.sender.as_str() {
        "" => tf!("Reminder: message in {conversation}", conversation = conversation),
        name => {
            let sender = if c.guest { tf!("{name} (guest)", name = name) } else { name.to_string() };
            tf!("Reminder: message from {sender} — {conversation}", sender = sender, conversation = conversation)
        }
    }
}

/// Whether the Reminders window is one of its own, over every other: when the option says so,
/// and Do not disturb doesn't keep the reminders quiet too (then it waits in the main window).
pub(crate) fn on_top(s: &Session) -> bool {
    s.prefs.reminders_on_top && !s.reminders_silenced()
}

/// The desktop's notification of a reminder: its headline, and when and where; only that there is
/// one, and when, when the notifications aren't to say what is in them.
pub(crate) fn told(r: &DueReminder, s: &Session) -> (String, String) {
    let start = dates::civil(r.start, &s.clock);
    let when = if r.all_day { String::new() } else { format!("{:02}:{:02}", start.hour, start.minute) };
    if !s.prefs.notifying.reminders_text {
        return (tl!("Reminder").to_string(), when);
    }
    let body = if r.location.is_empty() { when } else { format!("{when} · {}", r.location) };
    (headline(r), body)
}

/// Work out what's due when it's time; the reminders newly come, to tell on the desktop.
pub fn refresh(st: &mut State, s: &Session, force: bool) -> Vec<DueReminder> {
    let now = s.clock.now;
    let sig = signature(s);
    if !force && sig == st.signature && now - st.checked < EVERY_SECS && now >= st.checked {
        return Vec::new();
    }
    st.checked = now;
    st.signature = sig;
    st.due = s.due_reminders(now);
    let keys: std::collections::BTreeSet<String> = st.due.iter().map(|r| r.key.clone()).collect();
    st.closed.retain(|k| keys.contains(k));
    let gone: Vec<String> = st.notified.iter().filter(|k| !keys.contains(*k)).cloned().collect();
    st.notified.retain(|k| keys.contains(k));
    st.gone.extend(gone);
    if st.selected.as_ref().is_none_or(|k| !keys.contains(k)) {
        st.selected = st.due.first().map(|r| r.key.clone());
    }
    let fresh: Vec<DueReminder> = st.due.iter().filter(|r| !st.notified.contains(&r.key)).cloned().collect();
    st.notified.extend(fresh.iter().map(|r| r.key.clone()));
    fresh
}

/// Whether the window is up: something due that wasn't closed away.
pub fn showing(st: &State) -> bool {
    st.due.iter().any(|r| !st.closed.contains(&r.key))
}

/// When an occurrence is, for the list: `Today 09:00`, `Tomorrow`, `Mon 2026-10-26 14:00`.
fn when(r: &DueReminder, s: &Session) -> String {
    let day = s.clock.local(r.start).div_euclid(86_400);
    let today = dates::today(&s.clock);
    let date = match day - today {
        0 => tl!("Today").to_string(),
        1 => tl!("Tomorrow").to_string(),
        -1 => tl!("Yesterday").to_string(),
        _ => crate::i18n::date(&dates::day_label(day)),
    };
    let c = dates::civil(r.start, &s.clock);
    if r.all_day { date } else { format!("{date} {:02}:{:02}", c.hour, c.minute) }
}

/// How far off it is: `Now`, `In 15 minutes`, `In 1 minute`, `Overdue`. One of each has words
/// of its own (upstream issue #239: German said "In 1 Minuten").
pub(crate) fn due_in(r: &DueReminder, now: i64) -> String {
    let minutes = (r.start - now).div_euclid(60);
    if r.start <= now {
        if r.end.max(r.start) < now { tl!("Overdue").to_string() } else { tl!("Now").to_string() }
    } else if minutes < 60 {
        if minutes <= 1 { tl!("In 1 minute").to_string() } else { tf!("In {n} minutes", n = minutes) }
    } else if minutes < 1440 {
        if minutes / 60 == 1 { tl!("In 1 hour").to_string() } else { tf!("In {n} hours", n = minutes / 60) }
    } else if minutes / 1440 == 1 {
        tl!("In 1 day").to_string()
    } else {
        tf!("In {n} days", n = minutes / 1440)
    }
}

fn snooze_label(m: i64) -> String {
    if m == BEFORE { tl!("0 minutes before start").to_string() } else { crate::pim_dialogs::reminder_label(Some(m)) }
}

/// The window, when something is due.
pub(crate) fn show(ctx: &egui::Context, st: &mut State, s: &Session, t: &Tokens, caught: &mut Option<Caught>, acts: &mut Vec<Action>) {
    if !showing(st) {
        return;
    }
    if st.snooze == 0 {
        st.snooze = 5;
    }
    let title = if st.due.len() == 1 { tl!("1 Reminder").to_string() } else { tf!("{n} Reminders", n = st.due.len()) };
    let mut open = true;
    // A window of its own, on top (not in the browser, where windows are drawn inside the page).
    if on_top(s) && !ctx.embed_viewports() {
        let id = egui::ViewportId::from_hash_of("reminders-window");
        let builder = crate::os_window()
            .with_title(crate::window_title(&title))
            .with_inner_size([480.0, 330.0])
            .with_min_inner_size([360.0, 240.0])
            .with_always_on_top()
            .with_minimize_button(false)
            .with_maximize_button(false);
        // Panicked: it stays open (closing it would count every reminder in it as answered).
        open = ctx
            .show_viewport_immediate(id, builder, |ui, _| {
                guarded_window(caught, &ui.ctx().clone(), || {
                    #[cfg(test)]
                    assert!(!st.test_panic, "a panic the guard's tests asked for");
                    let open = !ui.input(|i| i.viewport().close_requested());
                    egui::CentralPanel::default().frame(egui::Frame::new().fill(t.surface).inner_margin(Margin::same(12))).show(ui, |ui| {
                        body(ui, st, s, t, acts);
                    });
                    open
                })
            })
            .unwrap_or(true);
    } else {
        egui::Window::new(title)
            .id(egui::Id::unique("reminders-window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .anchor(egui::Align2::RIGHT_BOTTOM, vec2(-24.0, -48.0))
            .show(ctx, |ui: &mut Ui| body(ui, st, s, t, acts));
    }
    if !open {
        st.closed.extend(st.due.iter().map(|r| r.key.clone()));
    }
}

/// What the window holds: the list, Dismiss and Open, Snooze with its delay.
fn body(ui: &mut Ui, st: &mut State, s: &Session, t: &Tokens, acts: &mut Vec<Action>) {
    let now = s.clock.now;
    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
        for r in &st.due {
            let picked = st.selected.as_deref() == Some(r.key.as_str());
            let text = format!("{}  ·  {}  ·  {}", headline(r), when(r, s), due_in(r, now));
            let label = RichText::new(text).color(if r.start <= now { t.danger } else { t.text });
            if ui.selectable_label(picked, label).on_hover_text(&r.location).clicked() {
                st.selected = Some(r.key.clone());
            }
        }
    });
    ui.add_space(6.0);
    let picked = st.selected.clone().and_then(|k| st.due.iter().find(|r| r.key == k).cloned());
    // An online meeting (Teams, Zoom, Webex…): joined from here, as from its form, on a line of
    // its own above the other buttons (upstream issue #239: beside them, one was drawn over
    // another in German).
    let join = picked
        .as_ref()
        .filter(|r| !r.task && r.message.is_none() && r.chat.is_none())
        .and_then(|r| s.find_event(&r.uid))
        .and_then(|(_, e)| e.event.join_link());
    if let Some(url) = join
        && widgets::accent_button(ui, crate::icons::Icon::Video, "Join meeting", t, true).on_hover_text(&url).clicked()
    {
        acts.push(Action::OpenMeeting(url));
    }
    // Wrapped: a language with longer words takes a second line rather than one button drawn
    // over another.
    ui.horizontal_wrapped(|ui| {
        if ui.button(tl!("Dismiss All")).clicked() {
            acts.push(Action::Run("reminders.dismiss", json!({})));
        }
        if let Some(r) = &picked {
            if let Some(c) = &r.chat {
                // At its message, in its service's module, by that service's own command (a
                // search's hit opens the same way); not when the conversation is no longer listed.
                let (listed, module, open) = match c.service {
                    ChatService::Talk => (s.talk_chats.row(&c.chat).is_some(), "talk", "talk.openHit"),
                    ChatService::Teams => (s.teams.has_chat(&c.chat), "conversations", "teams.open"),
                };
                if ui.add_enabled(listed, egui::Button::new(tl!("Open Item"))).clicked() {
                    acts.push(Action::Run("view.module", json!({"name": module})));
                    acts.push(Action::Run(open, json!({"chat": c.chat, "message": c.message})));
                    acts.push(Action::FocusMain);
                }
            } else if r.message.is_some() {
                if ui.button(tl!("Open Item")).clicked() {
                    if let Some(k) = &r.message {
                        acts.push(Action::OpenAlone(k.clone()));
                    }
                    acts.push(Action::FocusMain);
                }
            } else if r.task {
                if ui.button(tl!("Open Item")).clicked() {
                    acts.push(Action::OpenTask(r.uid.clone()));
                    acts.push(Action::FocusMain);
                }
            } else if ui.button(tl!("Open Item")).clicked()
                && let Some(d) = Dialog::open_event(s, &r.uid, r.occurrence)
            {
                acts.push(Action::Dialog(d));
                // The event opens in the main window: brought forward for it.
                acts.push(Action::FocusMain);
            }
            if widgets::accent_button(ui, crate::icons::Icon::Close, "Dismiss", t, true).clicked() {
                acts.push(Action::Run("reminders.dismiss", json!({ "key": r.key })));
            }
        }
    });
    ui.add_space(4.0);
    ui.label(RichText::new(tl!("Click Snooze to be reminded again in:")).color(t.dim).small());
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("reminder-snooze").width(200.0).selected_text(snooze_label(st.snooze)).show_ui(ui, |ui| {
            for m in SNOOZES {
                let m = if m == 0 { BEFORE } else { m };
                ui.selectable_value(&mut st.snooze, m, snooze_label(m));
            }
        });
        if let Some(r) = &picked
            && ui.button(tl!("Snooze")).clicked()
        {
            let p = if st.snooze == BEFORE { json!({ "key": r.key, "beforeStart": 0 }) } else { json!({ "key": r.key, "minutes": st.snooze }) };
            acts.push(Action::Run("reminders.snooze", p));
        }
    });
}
