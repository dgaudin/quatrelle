// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The user's messages the server sends later in a conversation: the line under its bar that says
//! how many ([`line`]), and the window that lists them ([`draw`]), each changed or deleted there
//! (`talk.reschedule`, `talk.unschedule`). The box schedules one (`writing/sending.rs`); one the
//! server didn't take goes back in it ([`each_wake`]). There is no "send now": the server has none,
//! and deleting one to send it again could send it twice.
//!
//! What is hostile here: the texts are the user's own as the server gives them, drawn as text and
//! cut; a mention stays written `@"id"`. One the server says it couldn't send may have gone: it is
//! said so. A change on its way keeps what was typed until the server has answered.

use egui::{Button, Color32, Id, Key, Modifiers, Rect, RichText, Sense, Ui, pos2, vec2};
use quatrelle_engine::model::dates;
use quatrelle_engine::model::pim::talk::{LATER_FAILED, LATER_MAYBE, LaterError, MAX_TEXT, TalkLater};
use quatrelle_engine::model::pim::teams::one_line;
use quatrelle_engine::{CmdError, Session};
use serde_json::json;

use crate::dialogs::{button_row, buttons, danger_buttons, lines, title};
use crate::icons::{self, Icon};
use crate::panes::conversations;
use crate::reading::parse_local;
use crate::theme::Tokens;
use crate::{Action, Dialog, UiState, widgets};

/// How wide the window is, inside.
const WIDTH: f32 = 556.0;
/// The tallest the list grows; past it, it scrolls.
const TALLEST: f32 = 420.0;
/// How much of a message is shown in the list, and of the one it answers, in characters.
const SHOWN: usize = 300;
const ANSWERED: usize = 80;
/// How soon after the question a yes isn't meant: the second click of a double one.
const TOO_SOON: f64 = 0.4;
/// The room kept for ⋯ at the end of a row.
const MORE_W: f32 = 30.0;

/// What the window holds.
#[derive(Clone, Debug, Default)]
pub struct LaterForm {
    /// The conversation (a row id), and its name.
    pub(crate) chat: String,
    pub(crate) name: String,
    /// Why what was asked wasn't taken before it went to the server.
    pub(crate) error: Option<String>,
    /// The list was asked for since the window opened.
    pub(crate) asked: bool,
    /// The message being changed, in the list's place.
    pub(crate) editing: Option<Editing>,
    /// The message whose deletion is asked about, and since when (the window's clock).
    pub(crate) deleting: Option<(String, Option<f64>)>,
    /// Why the server didn't change or delete a message: its number, and why.
    pub(crate) refused: Option<(String, LaterError)>,
}

/// A message being changed.
#[derive(Clone, Debug, Default)]
pub(crate) struct Editing {
    pub(crate) id: String,
    pub(crate) text: String,
    /// The day and the time as typed, the user's own.
    pub(crate) day: String,
    pub(crate) time: String,
    /// The frame Save was pressed in, until the server has answered.
    pub(crate) saving: Option<u64>,
}

impl Editing {
    fn of(l: &TalkLater, clock: &dates::Clock) -> Editing {
        let c = dates::civil(l.at, clock);
        Editing {
            id: l.id.clone(),
            text: l.text.clone(),
            day: format!("{:04}-{:02}-{:02}", c.year, c.month, c.day),
            time: format!("{:02}:{:02}", c.hour, c.minute),
            saving: None,
        }
    }

    /// When it is to go, in seconds since 1970; none for what isn't a day and a time.
    fn at(&self, clock: &dates::Clock) -> Option<i64> {
        parse_local(&self.day, &self.time).map(|(day, minutes)| clock.utc(day.saturating_mul(86_400).saturating_add(minutes * 60)))
    }
}

/// What was picked in a message's ⋯.
enum Did {
    Change(String),
    Delete(String),
}

/// What wasn't scheduled, changed or deleted, taken at every wake, the window shown or not: a new
/// message goes back in its conversation's box, or its thread's, with why, and a notice names that one
/// when it isn't on screen: its user takes it for scheduled. A change is said in the window it was
/// asked from, else as a notice.
pub(crate) fn each_wake(s: &mut Session, ui: &mut UiState) {
    while let Some(left) = s.take_talk_later_left() {
        let why = left.why.said();
        let Some(id) = left.id else {
            conversations::refused(&mut ui.conversations, None, "talk.schedule", &left.params, &CmdError::Failed(why.into()));
            let maybe = left.why == LaterError::MaybeMade;
            let thread = left.params.get("thread").and_then(|t| t.as_str());
            match super::threads::place_name(s, &left.chat, thread) {
                // Its box is out of reach: said all the same.
                None => s.notice(super::why_text(if maybe { LATER_MAYBE } else { "This conversation is no longer there" }), true),
                Some(place) if super::threads::away(s, &left.chat, thread) => {
                    let what = if maybe { super::why_text(LATER_MAYBE) } else { tl!("This message couldn't be scheduled").to_string() };
                    s.notice(format!("{place}: {what}"), true);
                }
                Some(_) => {}
            }
            continue;
        };
        match &mut ui.dialog {
            Some(Dialog::TalkLater(f)) if f.chat == left.chat => f.refused = Some((id, left.why)),
            _ => s.notice(super::why_text(why), true),
        }
    }
}

/// What opens the window for conversation `chat`; nothing where messages can't be sent later.
pub(crate) fn open(s: &Session, chat: &str) -> Option<Action> {
    let name = one_line(&s.talk_chats.row(chat)?.name);
    let can = s.talk_can_scheduled(chat);
    can.then(|| Action::Dialog(Dialog::TalkLater(Box::new(LaterForm { chat: chat.to_string(), name, ..LaterForm::default() }))))
}

/// Under the bar of the open conversation `chat`: how many messages wait there to be sent later, and
/// Show, which opens the window; nothing without any.
pub(super) fn line(s: &Session, ui: &mut Ui, t: &Tokens, chat: &str, acts: &mut Vec<Action>) {
    // How many is the list's to say: the room only says that there are some.
    if s.talk_wants_laters(chat) {
        acts.push(Action::Run("talk.scheduled", json!({"chat": chat})));
    }
    let count = s.talk_chats.laters(chat).and_then(|l| l.list.as_ref()).map_or(0, Vec::len);
    if count > 0 && s.talk_can_scheduled(chat) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(tf!("Scheduled messages: {n}", n = count)).size(12.5).color(t.dim));
            if ui.link(RichText::new(tl!("Show")).size(12.5)).clicked() {
                acts.extend(open(s, chat));
            }
        });
    }
}

/// The window; whether it stays open.
pub(crate) fn draw(ui: &mut Ui, f: &mut LaterForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    let away = s.talk_away(&f.chat);
    if !away && (!f.asked || s.talk_wants_laters(&f.chat)) {
        f.asked = true;
        acts.push(Action::Run("talk.scheduled", json!({"chat": f.chat})));
    }
    ui.set_width(WIDTH.min(ui.ctx().content_rect().width() - 60.0).max(280.0));
    if let Some(row) = s.talk_chats.row(&f.chat) {
        f.name = one_line(&row.name);
    }
    settle(ui, f, s);
    escape(ui, f);
    if let Some(e) = f.editing.take() {
        f.editing = change(ui, f, e, s, t, acts);
        return true;
    }
    if let Some((id, since)) = f.deleting.take()
        && let Some(l) = s.talk_chats.later(&f.chat, &id)
    {
        f.deleting = question(ui, f, l, since, s, t, acts);
        return true;
    }
    title(ui, t, "Scheduled messages");
    ui.label(RichText::new(widgets::shorten(&f.name, ANSWERED)).color(t.dim).small());
    notes(ui, f, s, t);
    let laters = s.talk_chats.laters(&f.chat);
    let failed = away || laters.is_some_and(|l| l.error.is_some());
    ui.add_space(4.0);
    match laters.and_then(|l| l.list.as_deref()) {
        Some([]) => note(ui, tl!("No message is scheduled here"), t.dim),
        Some(list) => {
            let area = egui::ScrollArea::vertical().id_salt("talk-laters").max_height(TALLEST).auto_shrink([false, true]);
            let did = area.show(ui, |ui| list.iter().filter_map(|l| row(ui, &f.chat, l, s, t)).last()).inner;
            match did {
                Some(Did::Change(id)) => f.editing = s.talk_chats.later(&f.chat, &id).map(|l| Editing::of(l, &s.clock)),
                Some(Did::Delete(id)) => f.deleting = Some((id, None)),
                None => {}
            }
            if f.editing.is_some() || f.deleting.is_some() {
                (f.error, f.refused) = (None, None);
                ui.ctx().request_repaint();
            }
        }
        None if failed => {}
        None => {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0));
                ui.label(RichText::new(tl!("Loading…")).size(12.5).color(t.dim));
            });
        }
    }
    button_row(ui, |ui| !ui.button(tl!("Close")).clicked())
}

/// What the server answered since the last frame: a change made closes its form, one refused keeps
/// what was typed.
fn settle(ui: &Ui, f: &mut LaterForm, s: &Session) {
    let Some(e) = f.editing.as_mut() else { return };
    let going = s.talk_chats.later_going(&f.chat, &e.id);
    // Asked as the frame ends: until the next one, nothing tells it is on its way.
    if e.saving.is_none_or(|pressed| going || ui.ctx().cumulative_frame_nr() <= pressed) {
        return;
    }
    e.saving = None;
    if f.error.is_none() && f.refused.is_none() {
        f.editing = None;
    }
}

/// Esc, before the dialog has it: a menu open closes by itself, the form and the question are put
/// away; else the window closes. A change on its way isn't left.
fn escape(ui: &Ui, f: &mut LaterForm) {
    if !ui.input(|i| i.key_pressed(Key::Escape)) || egui::Popup::is_any_open(ui.ctx()) || (f.editing.is_none() && f.deleting.is_none()) {
        return;
    }
    ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    if f.editing.as_ref().is_none_or(|e| e.saving.is_none()) {
        (f.editing, f.deleting, f.error, f.refused) = (None, None, None, None);
    }
}

/// What there is to say above the list or the form: why something wasn't done or read.
fn notes(ui: &mut Ui, f: &LaterForm, s: &Session, t: &Tokens) {
    let unread = s.talk_chats.laters(&f.chat).and_then(|l| l.error);
    let refused = f.refused.as_ref().map(|(_, why)| *why);
    let away = s.talk_away(&f.chat).then_some(LaterError::Offline);
    let mut said: Vec<String> = f.error.clone().into_iter().collect();
    said.extend([refused, unread, away].into_iter().flatten().map(|why| super::why_text(why.said())));
    if s.talk_chats.row(&f.chat).is_none() {
        said.push(tl!("This conversation is no longer there").to_string());
    }
    let mut before = std::collections::HashSet::new();
    for why in said.iter().filter(|w| before.insert(w.as_str())) {
        note(ui, why, t.danger);
    }
}

/// A line of the window, as long as it needs.
fn note(ui: &mut Ui, text: &str, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text).size(12.5).color(color)).wrap());
}

/// When a message goes, as the user's clock says it.
fn when(l: &TalkLater, s: &Session) -> String {
    crate::i18n::date(&dates::full_time(l.at, &s.clock))
}

/// Where a message goes, when that is a thread of `chat`; what it answers.
fn whereto(ui: &mut Ui, chat: &str, l: &TalkLater, s: &Session, t: &Tokens) {
    if let Some(root) = l.thread {
        note(ui, &super::threads::within(s, chat, root), t.dim);
    }
    if let Some(answers) = &l.answers {
        note(ui, &tf!("In answer to “{text}”", text = widgets::shorten(&one_line(answers), ANSWERED)), t.dim);
    }
}

/// A message as the list and the question show it: when it goes, whether anyone is notified, the thread
/// of `chat` it goes in, what it answers, its words, and what the server says of one it didn't send.
fn message(ui: &mut Ui, chat: &str, l: &TalkLater, s: &Session, t: &Tokens) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(when(l, s)).size(12.5).color(t.dim));
        if l.silent {
            let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
            icons::paint(ui.painter(), rect, Icon::Silent, t.dim);
            ui.label(RichText::new(tl!("Silent")).size(12.5).color(t.dim));
        }
    });
    whereto(ui, chat, l, s, t);
    ui.add(egui::Label::new(RichText::new(widgets::shorten(l.text.trim(), SHOWN)).color(t.text)).wrap().selectable(false));
    if l.failed {
        failed(ui, t);
    }
}

/// A message whose time came and that the server says it didn't send: it may have gone.
fn failed(ui: &mut Ui, t: &Tokens) {
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
        icons::paint(ui.painter(), rect, Icon::Warning, t.warn);
        note(ui, &super::why_text(LATER_FAILED), t.warn);
    });
}

/// The row of a message of `chat` and its ⋯, which a right-click opens too; a spinner there while it is
/// being changed or deleted.
fn row(ui: &mut Ui, chat: &str, l: &TalkLater, s: &Session, t: &Tokens) -> Option<Did> {
    let going = s.talk_chats.later_going(chat, &l.id);
    ui.push_id(("talk-later", l.id.as_str()), |ui| {
        let wide = ui.available_width();
        let frame = egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
            ui.set_width((wide - 16.0 - MORE_W).max(100.0));
            message(ui, chat, l, s, t);
        });
        let rect = Rect::from_min_size(frame.response.rect.min, vec2(wide, frame.response.rect.height()));
        ui.painter().hline(rect.x_range(), rect.bottom(), egui::Stroke::new(1.0, t.border));
        let place = Rect::from_center_size(pos2(rect.right() - MORE_W / 2.0, rect.top() + 16.0), vec2(26.0, 24.0));
        if going {
            egui::Spinner::new().size(14.0).paint_at(ui, Rect::from_center_size(place.center(), vec2(14.0, 14.0)));
            return None;
        }
        let whole = ui.interact(rect, ui.scope_id().with("row"), Sense::CLICK);
        let dots = ui.interact(place, ui.scope_id().with("more"), Sense::click());
        widgets::named(ui, &dots, &format!("{}: {}", tl!("More actions"), widgets::shorten(&one_line(&l.text), ANSWERED)), true, None);
        if dots.hovered() || dots.has_focus() {
            ui.painter().rect_filled(place, 4.0, t.hover);
        }
        let ink = if dots.hovered() || whole.hovered() || dots.has_focus() { t.text } else { t.dim };
        for dx in [-5.0, 0.0, 5.0] {
            ui.painter().circle_filled(place.center() + vec2(dx, 0.0), 1.5, ink);
        }
        let key = dots.clicked() && !dots.clicked_by(egui::PointerButton::Primary);
        let open_at = (dots.clicked() || dots.secondary_clicked()).then(|| place.left_bottom());
        let mut did = None;
        conversations::row_menu(ui, &whole, open_at, |ui| {
            ui.set_min_width(160.0);
            let r = ui.add(Button::new((widgets::menu_icon(Some(Icon::Edit)), tl!("Change…"))));
            if r.clicked() {
                did = Some(Did::Change(l.id.clone()));
                ui.close();
            }
            if ui.add(Button::new((widgets::menu_icon(Some(Icon::Delete)), tl!("Delete")))).clicked() {
                did = Some(Did::Delete(l.id.clone()));
                ui.close();
            }
            if key {
                r.request_focus();
            }
        });
        did
    })
    .inner
}

/// The form that changes a message, its words and its time: kept as it is until the server has taken
/// it. What is left of it.
fn change(ui: &mut Ui, f: &mut LaterForm, mut e: Editing, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> Option<Editing> {
    let there = s.talk_chats.later(&f.chat, &e.id);
    let saving = e.saving.is_some();
    title(ui, t, "Change a scheduled message");
    if let Some(l) = there {
        if l.silent {
            note(ui, tl!("No one is notified"), t.dim);
        }
        whereto(ui, &f.chat, l, s, t);
        if l.failed {
            failed(ui, t);
        }
    }
    notes(ui, f, s, t);
    let gone_said = f.refused.as_ref().is_some_and(|(_, why)| *why == LaterError::Gone);
    if there.is_none() && !saving && !gone_said {
        note(ui, tl!("This message is no longer scheduled"), t.danger);
    }
    ui.add_space(4.0);
    let mut at = None;
    ui.add_enabled_ui(!saving, |ui| {
        let words = egui::TextEdit::multiline(&mut e.text).id(Id::unique("talk-later-words")).char_limit(MAX_TEXT).desired_rows(5);
        let area = egui::ScrollArea::vertical().id_salt("talk-later-text").max_height(220.0);
        let r = area.show(ui, |ui| ui.add(words.desired_width(f32::INFINITY))).inner;
        lines(ui, r.id);
        named_field(ui, &r, tl!("Message"));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(tl!("Date")).color(t.dim));
            let day = egui::TextEdit::singleline(&mut e.day).id(Id::unique("talk-later-day")).char_limit(10);
            let r = ui.add(day.desired_width(96.0).hint_text(tl!("YYYY-MM-DD")));
            named_field(ui, &r, tl!("Date"));
            ui.add_space(8.0);
            ui.label(RichText::new(tl!("Time")).color(t.dim));
            let time = egui::TextEdit::singleline(&mut e.time).id(Id::unique("talk-later-time")).char_limit(7);
            let r = ui.add(time.desired_width(56.0).hint_text("HH:MM"));
            named_field(ui, &r, tl!("Time"));
            if saving {
                ui.add(egui::Spinner::new().size(14.0));
            }
        });
        at = e.at(&s.clock).filter(|at| *at > s.clock.now);
        if at.is_none() {
            note(ui, tl!("Pick a time in the future."), t.danger);
        }
    });
    let ready = there.is_some() && !saving && at.is_some() && !e.text.trim().is_empty();
    let (save, cancel) = buttons(ui, t, "Save", ready);
    if let Some(at) = at.filter(|_| save && ready) {
        (f.error, f.refused, e.saving) = (None, None, Some(ui.ctx().cumulative_frame_nr()));
        acts.push(Action::Run("talk.reschedule", json!({"chat": f.chat, "scheduled": e.id, "text": e.text, "at": at})));
    } else if cancel && !saving {
        (f.error, f.refused) = (None, None);
        return None;
    }
    Some(e)
}

/// A field said by its name to a screen reader.
fn named_field(ui: &Ui, r: &egui::Response, name: &str) {
    ui.ctx().accesskit_node_builder(r.id, |node| node.set_label(name));
}

/// "Delete this scheduled message?", with the message as the list draws it. What is still asked.
fn question(
    ui: &mut Ui,
    f: &LaterForm,
    l: &TalkLater,
    since: Option<f64>,
    s: &Session,
    t: &Tokens,
    acts: &mut Vec<Action>,
) -> Option<(String, Option<f64>)> {
    let now = ui.input(|i| i.time);
    let since = since.unwrap_or(now);
    title(ui, t, "Delete a scheduled message");
    note(ui, tl!("Delete this scheduled message? It won't be sent."), t.text);
    ui.add_space(4.0);
    message(ui, &f.chat, l, s, t);
    let (yes, no) = danger_buttons(ui, t, "Delete", true);
    if yes && now - since >= TOO_SOON {
        acts.push(Action::Run("talk.unschedule", json!({"chat": f.chat, "scheduled": l.id})));
        return None;
    }
    (!no).then(|| (l.id.clone(), Some(since)))
}
