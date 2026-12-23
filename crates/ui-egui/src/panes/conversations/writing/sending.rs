// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Enter in the box: what's written, with its files and pictures, as a message's params
//! ([`message`]), handed to the engine ([`send`]) or, in the new conversation's box, to its pane
//! ([`create`]). An edit goes in `editing.rs`, a private reply in `reply.rs`.
//!
//! In a Talk conversation, how it goes is chosen in the clock's menu ([`clock`]) and said over the
//! text in so many words ([`lines`]) until it is taken back: nobody notified, which is the
//! conversation's until Quatrelle closes ([`Sendings`]), and when, which is this message's. Choosing
//! sends nothing: Enter does, the files with their words together (`talk.sendFiles`), a text to the
//! server that sends it at its time (`talk.schedule`). The server sends no file later: the times
//! can't be chosen while there are files, nor files added once a time is.

use std::collections::HashSet;

use egui::{Align, Layout, Sense, Ui, vec2};
use quatrelle_engine::CmdError;
use quatrelle_engine::model::dates;
use quatrelle_engine::model::pim::talk::LaterError;
use quatrelle_engine::model::pim::teams::check_ahead;

use super::*;
use crate::icons;
use crate::panes::talk::why_text;
use crate::reading::when_menu;
use voice::engine;

/// How what is written in each conversation goes, chosen once for it and kept until Quatrelle closes.
#[derive(Clone, Debug, Default)]
pub(crate) struct Sendings {
    /// The conversations (their ids) where what is sent notifies no one.
    pub(crate) silent: HashSet<String>,
    /// The draft's key of the box that has the keyboard and takes the files pasted, as it was last
    /// drawn (`dropping.rs`).
    pub(crate) pasting: Option<String>,
}

impl Sendings {
    /// Whether what is sent to `chat` notifies no one: a text, files and voice messages alike.
    pub(crate) fn quiet(&self, chat: &str) -> bool {
        self.silent.contains(chat)
    }

    /// The other way than it was for `chat`.
    pub(super) fn turn(&mut self, chat: &str) {
        if !self.silent.remove(chat) {
            self.silent.insert(chat.to_string());
        }
    }
}

/// Whether the clock's button is there: in a Talk conversation whose server sends messages later, or
/// without notifying anyone.
pub(super) fn has_clock(s: &Session, chat: &str) -> bool {
    engine::can_schedule(s, chat) || engine::can_silence(s, chat, false)
}

/// The clock's button beside the emoji one, and its menu: "Send without notifying", then when what is
/// written goes, chosen in the mail's own menu ([`when_menu`]). `turn`: whether anyone is notified is
/// to change.
pub(super) fn clock(foot: &Foot, ui: &mut Ui, d: &mut ChatDraft, turn: &mut bool) {
    let (s, t, chat) = (foot.s, foot.t, foot.chat);
    let (silence, later) = (engine::can_silence(s, chat, false), engine::can_schedule(s, chat));
    let (icon, label) = if later { (Icon::DelayDelivery, "Send later") } else { (Icon::Silent, "Send without notifying") };
    let r = widgets::bar_icon_button(ui, icon, label, t);
    let (id, before) = (egui::Popup::default_response_id(&r), d.go);
    let was_open = egui::Popup::is_id_open(ui.ctx(), id);
    let menu = egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let shown = menu.show(|ui| {
        if silence {
            let mut quiet = foot.quiet;
            if ui.checkbox(&mut quiet, tl!("Send without notifying")).clicked() {
                *turn = true;
                ui.close();
            }
            if later {
                ui.separator();
            }
        }
        if later {
            let files = !d.parts.is_empty();
            if files {
                ui.label(RichText::new(tl!("Files can't be sent later")).size(12.5).color(t.text));
            }
            ui.add_enabled_ui(!files, |ui| when_menu(ui, t, egui::Id::unique(("talk-send-later", foot.key)), &mut d.go, &s.clock));
        }
    });
    if d.go != before {
        attach::changing(d);
    }
    // Chosen, or let go with Esc: Enter is the box's again. A click elsewhere is for what is there.
    let elsewhere = ui.input(|i| i.pointer.any_pressed() || i.pointer.any_click())
        && shown.as_ref().is_some_and(|m| ui.ctx().pointer_interact_pos().is_some_and(|p| !m.response.rect.contains(p)));
    if was_open && !elsewhere && !egui::Popup::is_id_open(ui.ctx(), id) {
        attach::back_to_the_box(d);
    }
}

/// A line over the box saying how what is written goes: its icon, its words, whole, and a cross that
/// takes it back, named `cross`. True when it was clicked.
fn line(ui: &mut Ui, t: &Tokens, icon: Icon, words: &str, color: egui::Color32, cross: &str) -> bool {
    ui.horizontal(|ui| {
        let (toward, away) = (Layout::left_to_right(Align::Center), Layout::right_to_left(Align::Center));
        let (toward, away) = if ui.layout().prefer_right_to_left() { (away, toward) } else { (toward, away) };
        let (r, _) = ui.allocate_exact_size(vec2(16.0, 28.0), Sense::hover());
        icons::paint(ui.painter(), icons::centered(r, 16.0), icon, color);
        ui.with_layout(away, |ui| {
            let clicked = widgets::bar_icon_button(ui, Icon::Close, cross, t).clicked();
            ui.with_layout(toward, |ui| ui.add(egui::Label::new(RichText::new(words).size(12.5).color(color)).wrap()));
            clicked
        })
        .inner
    })
    .inner
}

/// Over the box of a conversation, or over the recording in its place: what is sent there notifies no
/// one. True when the user takes it back.
pub(super) fn quiet_line(ui: &mut Ui, t: &Tokens) -> bool {
    line(ui, t, Icon::Silent, tl!("What you send here notifies no one"), t.text, "Notify again")
}

/// [`quiet_line`] over a recording in the box's place, which goes as the rest does.
pub(super) fn over_a_recording(c: &mut ConversationsUi, ui: &mut Ui, t: &Tokens, chat: &str) {
    if !c.sendings.quiet(chat) {
        return;
    }
    let frame = egui::Frame::new().fill(t.surface).inner_margin(egui::Margin { left: 16, right: 16, top: 6, bottom: 0 });
    let panel = egui::Panel::bottom(("teams-box-quiet", &c.reading.place)).resizable(false).show_separator_line(false).frame(frame);
    if panel.show(ui, |ui| quiet_line(ui, t)).inner {
        c.sendings.turn(chat);
        ui.ctx().request_repaint();
    }
}

/// Over the box, how what is written in it goes, while that isn't as usual: `quiet`, then the time
/// chosen (in red once it is past). True when the user takes the first back.
pub(super) fn lines(foot: &Foot, ui: &mut Ui, d: &mut ChatDraft) -> bool {
    let (t, clock) = (foot.t, &foot.s.clock);
    let turned = foot.quiet && quiet_line(ui, t);
    if let Some(at) = d.go.filter(|_| d.editing.is_none()) {
        let when = crate::i18n::date(&dates::full_time(at, clock));
        let color = if at > clock.now { t.text } else { t.danger };
        if line(ui, t, Icon::DelayDelivery, &tf!("Will be sent {when}", when = when), color, "Send right away") {
            d.go = None;
            attach::changing(d);
            attach::back_to_the_box(d);
        }
    }
    if turned {
        attach::back_to_the_box(d);
    }
    turned
}

/// Over the box, the files on their way to the conversation: how many of them are there.
pub(super) fn going(foot: &Foot, ui: &mut Ui) {
    let Some((done, of)) = engine::parcel(foot.s, foot.chat) else { return };
    let t = foot.t;
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(16.0, 22.0), Sense::hover());
        icons::paint(ui.painter(), icons::centered(r, 16.0), Icon::Attach, t.dim);
        ui.add(egui::Spinner::new().size(12.0).color(t.dim));
        ui.label(RichText::new(tf!("Sending files: {done} of {of}", done = done, of = of)).size(12.5).color(t.dim));
    });
}

/// What the engine or the server refused of what was written, back in the box with how it was to go:
/// the words and the files are back in it already (`params.rs`). When it was to go, unless another
/// time was chosen since; what it answered, which is quoted again when the conversation is next drawn.
pub(super) fn put_back(d: &mut ChatDraft, params: &Value) {
    d.go = d.go.or(params.get("at").and_then(Value::as_i64));
    let answered = params.get("replyTo").and_then(Value::as_str).filter(|m| !m.is_empty() && m.len() <= MAX_ID);
    d.answered = answered.map(str::to_string).or(d.answered.take());
}

/// A message that was to go later and that the server didn't take: as it was asked (`talk.schedule`'s
/// params), and why.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LaterLeft {
    pub(crate) chat: String,
    pub(crate) params: Value,
    pub(crate) why: LaterError,
}

/// `left` back in the box of its conversation, with its time, as a command refused ([`refused`]), and
/// why, said. `open`: the conversation on screen.
pub(crate) fn give_back_later(c: &mut ConversationsUi, open: Option<&str>, left: &LaterLeft) {
    refused(c, open, "talk.schedule", &left.params, &CmdError::Failed(left.why.said().into()));
    let d = draft(c, &left.chat);
    match left.why {
        // Not "it couldn't be": it may have been, and the list tells.
        LaterError::MaybeMade => {
            d.said = None;
            attach::say(d, why_text(left.why.said()));
        }
        LaterError::Offline => attach::say(d, why_text(left.why.said())),
        LaterError::Time | LaterError::TooLong | LaterError::Gone | LaterError::Refused { .. } => {}
    }
}

/// What's written as a message's params, when there's something to send (judged on what would be
/// sent: spaces, blank lines or control characters alone are nothing; files alone are a message),
/// it isn't too long and the outbox has room: the text, its bold and italic, and the people
/// @mentioned as `mentions`, the files as `files` and the pictures as `pictures` (their paths),
/// when there are.
pub(super) fn message(d: &ChatDraft, full: bool) -> Option<Map<String, Value>> {
    if d.too_long || full {
        return None;
    }
    let typed = d.typed();
    if teams_compose_typed(&typed).0.blocks.is_empty() && d.parts.is_empty() {
        return None;
    }
    let (files, pictures) = attach::paths(&d.parts);
    let mut params = Map::new();
    params.insert("text".into(), json!(typed.text));
    params.insert("bold".into(), pairs(&typed.bold));
    params.insert("italic".into(), pairs(&typed.italic));
    let lists = [("mentions", mention_pairs(&typed.mentions)), ("files", json!(files)), ("pictures", json!(pictures))];
    for (k, list) in lists.into_iter().filter(|(_, l)| l.as_array().is_some_and(|l| !l.is_empty())) {
        params.insert(k.into(), list);
    }
    Some(params)
}

/// Enter in the new conversation's box: with no one picked, the box says so; else what's written,
/// when it can go ([`message`]), asked for as the conversation's first message, and kept.
pub(super) fn create(d: &mut ChatDraft, who: Option<&mut Who>, full: bool, acts: &mut Vec<Action>) {
    let Some(n) = who else { return };
    if n.no_one() {
        d.said = Some(Refusal::NoOne);
    } else if let Some(message) = message(d, full) {
        d.said = None;
        n.send(message, acts);
    }
}

/// What `params`, a Talk message's, are to be asked with, and the verb that asks it: at its time when
/// one was chosen, with its files when there are, else as it is. None, and why said under the box,
/// when it can't go so.
fn way(d: &mut ChatDraft, mut params: Map<String, Value>, now: i64) -> Option<(&'static str, Map<String, Value>)> {
    if d.go.is_none() && d.parts.is_empty() {
        return Some(("send", params));
    }
    params.retain(|k, _| matches!(k.as_str(), "text" | "mentions"));
    let Some(at) = d.go else {
        // Files without a word have no caption.
        if d.text.trim().is_empty() {
            params.clear();
        }
        let paths: Vec<_> = d.parts.iter().map(|p| p.path.to_string_lossy().into_owned()).collect();
        params.insert("paths".into(), json!(paths));
        return Some(("sendFiles", params));
    };
    if !d.parts.is_empty() {
        attach::say_not_later(d);
        return None;
    }
    if check_ahead(at, now).is_err() {
        d.said = Some(Refusal::TimePast);
        return None;
    }
    params.insert("at".into(), json!(at));
    Some(("schedule", params))
}

/// What's written sent with its files and pictures, when it can go ([`message`]), as the box says it
/// goes: the box emptied, its time gone, the keyboard kept. Otherwise it stays.
pub(super) fn send(foot: &Foot, ui: &Ui, d: &mut ChatDraft, reply: &mut Option<(String, String)>, acts: &mut Vec<Action>) {
    let Some(params) = message(d, foot.full) else { return };
    let service = foot.view.service;
    let asked = if service == Service::Talk { way(d, params, foot.s.clock.now) } else { Some(("send", params)) };
    let Some((verb, mut params)) = asked else { return };
    params.insert("chat".into(), json!(foot.chat));
    if foot.quiet {
        params.insert("silent".into(), json!(true));
    }
    reply::attach(&mut params, reply);
    acts.extend(service.act(verb, Value::Object(params)));
    d.text.clear();
    d.styles = Styles::default();
    d.mentions.clear();
    d.parts.clear();
    d.offer = None;
    d.go = None;
    d.sel = 0..0;
    d.changed();
    rich_edit::set_caret(ui.ctx(), foot.id, 0, 0);
}
