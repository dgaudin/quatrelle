// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A new conversation (decision 14), written where the open chat is: Ctrl+N or the list's "New
//! conversation" opens it ([`open`]), Cancel closes it, what was typed let go; Esc sets it aside as
//! it is, for New conversation to bring back (it goes to a popup over the pane first, then to the
//! people listed under "To:": [`escape`]). The chat it hides isn't on screen (`MailApp::announce`
//! tells the engine so); a chat opened from behind it takes its place, the pane set aside the same
//! way ([`leave`], [`each_frame`]). "To:" (`people_row.rs`) picks the people, at most
//! `NEW_CHAT_PEOPLE`, in the organisation's directory (`teams.people`), and people of other
//! organisations: met already, or by a whole address (`new_chat/outside.rs`: how each is marked, and what
//! to do when Teams refuses); from two on, a group name. At the foot, a chat's box (`writing.rs`, its draft under [`NEW`]:
//! bold, italic, emoji, files and pictures; no "@" offer, no ↑): Enter there creates the
//! conversation with its first message ([`send`]), what was written staying in the pane until the
//! chat is made. While it is created, everything waits, Cancel too (the request is out: its answer
//! settles it); a failure the pane asked for says why, the people, the name, the text and the files
//! still there to try again; the chat made, or the one-to-one chat already there, takes the pane's
//! place ([`each_frame`]).
//!
//! Talk has a pane of its own (`new_chat/talk.rs`: [`NewTalk`]), its people from the account's
//! Nextcloud server, its draft under [`NEW_TALK`], and its own place aside: going from one module to
//! the other mixes neither the people nor the texts. So has Webex (`new_chat/webex.rs`: [`NewWebex`],
//! under [`NEW_WEBEX`]), for one person. The box is one for them all ([`Who`]).
//!
//! What is hostile here: the directory's names and addresses (Graph's), drawn and bounded by
//! `people_row.rs`; Teams' code for a refusal, on one line; an address pasted, never cut to a shorter one,
//! which would be someone else's ([`TO_CHARS`]). The engine takes only the people the directory gave (H13).

use egui::{Align, Color32, Layout, RichText, Ui};
use quatrelle_engine::model::pim::teams::{NAME_CHARS, NEW_CHAT_PEOPLE, NotCreated, Person, TEAMS_QUERY_CHARS, one_line, person_key};
use quatrelle_engine::{Session, TeamsCreating, TeamsCreation};
use serde_json::{Map, Value, json};

use super::ConversationsUi;
use super::people_row::{Answer, Found, PeopleRow, Takes};
use crate::Action;
use crate::theme::{self, Tokens};

mod outside;
mod talk;
mod webex;

pub(crate) use talk::{NewTalk, escape as escape_talk, leave as leave_talk, open as open_talk, pane as talk_pane};
pub(crate) use webex::{NewWebex, found_there as webex_found_there, leave as leave_webex, open as open_webex, pane as webex_pane};
// The window's keys (`app/keys.rs`) are to ask it, as they do Talk's.
#[cfg(test)]
pub(crate) use talk::{ended as talk_ended, left_out};
pub(crate) use webex::escape as escape_webex;

/// The new conversation's draft's key: no chat has an empty id.
pub(crate) const NEW: &str = "";
/// The new Talk conversation's: no row's id begins so.
pub(crate) const NEW_TALK: &str = "\u{1}new";
/// The new Webex conversation's.
pub(crate) const NEW_WEBEX: &str = "\u{1}webex";
/// The longest text "To:" takes, in characters: more than the longest address, so that none is cut to
/// another.
const TO_CHARS: usize = 320;
/// The widest the group name's field is.
const TOPIC_W: f32 = 360.0;

/// What the new conversation's pane holds between frames: its "To:" (read and written as the
/// pane's own: `Deref`), and what is asked beside it.
#[derive(Clone, Debug)]
pub(crate) struct NewChat {
    people: PeopleRow<Person>,
    /// The group's name (sent from two people on).
    pub(crate) topic: String,
    /// The conversation the pane asked for, by the name the engine gave it: how it ended is the pane's own
    /// ([`Session::teams_creation`]), and a failure is said. One an agent or a command asked for isn't, nor one
    /// left from before the pane opened.
    pub(super) asked: Option<String>,
    /// Whom it was asked for with: a refusal is about them, whoever is picked since.
    asked_of: Vec<Person>,
    /// A chat was opened from behind the pane: at the next frame it takes the pane's place.
    pub(super) leaving: bool,
}

impl Default for NewChat {
    fn default() -> Self {
        let takes = Takes { most: NEW_CHAT_PEOPLE, chars: TO_CHARS, asked: TEAMS_QUERY_CHARS, whole: |_| None };
        NewChat { people: PeopleRow::taking(takes), topic: String::new(), asked: None, asked_of: Vec::new(), leaving: false }
    }
}

impl std::ops::Deref for NewChat {
    type Target = PeopleRow<Person>;
    fn deref(&self) -> &PeopleRow<Person> {
        &self.people
    }
}

impl std::ops::DerefMut for NewChat {
    fn deref_mut(&mut self) -> &mut PeopleRow<Person> {
        &mut self.people
    }
}

/// Whether `chat` is a new conversation's draft, of any service.
pub(super) fn is_new(chat: &str) -> bool {
    matches!(chat, NEW | NEW_TALK | NEW_WEBEX)
}

/// The new conversation the box is of, while the box is drawn.
pub(super) enum Who {
    Teams(NewChat),
    Talk(NewTalk),
    Webex(NewWebex),
}

impl Who {
    /// The pane whose draft is under `chat`, taken for the time of the box; none when it's closed.
    pub(super) fn take(c: &mut ConversationsUi, chat: &str) -> Option<Who> {
        match chat {
            NEW_TALK => c.new_talk.take().map(Who::Talk),
            NEW_WEBEX => c.new_webex.take().map(Who::Webex),
            _ => c.new_chat.take().map(Who::Teams),
        }
    }

    pub(super) fn put_back(self, c: &mut ConversationsUi) {
        match self {
            Who::Teams(n) => c.new_chat = Some(n),
            Who::Talk(n) => c.new_talk = Some(n),
            Who::Webex(n) => c.new_webex = Some(n),
        }
    }

    /// No one is picked yet.
    pub(super) fn no_one(&self) -> bool {
        match self {
            Who::Teams(n) => n.picked.is_empty(),
            Who::Talk(n) => n.picked.is_empty(),
            Who::Webex(n) => n.picked.is_empty(),
        }
    }

    /// The conversation asked for, `message` (the box's params) its first message.
    pub(super) fn send(&mut self, message: Map<String, Value>, acts: &mut Vec<Action>) {
        match self {
            Who::Teams(n) => send(n, message, acts),
            Who::Talk(n) => n.send(&message, acts),
            Who::Webex(n) => n.send(message, acts),
        }
    }
}

/// A person as Teams knows them: their address after the name, "External" before it for someone of another
/// organisation, "Guest" for a guest of the user's. The same person whatever the capitals of what tells them.
impl From<&Person> for Found {
    fn from(p: &Person) -> Found {
        outside::said_of(p)
    }
}

/// "To:"'s field's id.
fn to_id() -> egui::Id {
    egui::Id::unique("teams-new-chat-to")
}

/// The pane opened, or "To:" given the keyboard again, while Teams is on and signed in: the one
/// set aside for a chat opened meanwhile comes back as it was. The open chat's delete question and
/// the picture shown big go.
pub(crate) fn open(s: &Session, c: &mut ConversationsUi) {
    if s.prefs.teams.on && s.prefs.teams.signed_in {
        (c.reading.deleting, c.viewing) = (None, None);
        let n = c.new_chat.get_or_insert_with(|| c.new_chat_aside.take().unwrap_or_default());
        (n.focus, n.leaving) = (true, false);
    }
}

/// The pane closed (shown or set aside): what was written goes, the files of its pasted pictures
/// with it, unless a creation is waited for (its first message reads them).
fn close(s: &Session, c: &mut ConversationsUi) {
    let (shown, aside) = (c.new_chat.take(), c.new_chat_aside.take());
    if shown.is_some() || aside.is_some() {
        super::writing::drop_draft(c, NEW, matches!(s.teams.creating, Some(TeamsCreating::Waiting { .. })));
    }
}

/// A chat opened from behind the pane (a row of the list, Alt+↑ or ↓): it takes the pane's place
/// at the next frame ([`each_frame`]).
pub(crate) fn leave(c: &mut ConversationsUi) {
    if let Some(n) = c.new_chat.as_mut() {
        n.leaving = true;
    }
}

/// Esc in Conversations while the pane is open (`app/keys.rs`, once a dialog had it): a popup over
/// the pane (the emoji picker…) closes by itself, and nothing else goes; with people listed under
/// "To:", "To:" is emptied (the list goes, the keyboard stays there); else the pane is set aside as
/// it is (nothing typed is lost by a key: only Cancel lets it go), New conversation bringing it
/// back.
pub(crate) fn escape(ctx: &egui::Context, s: &Session, c: &mut ConversationsUi) {
    if c.reading.deleting.is_some() || egui::Popup::is_any_open(ctx) {
        return;
    }
    let Some(n) = c.new_chat.as_mut() else { return };
    if !n.take_escape(answer(s).as_ref()) {
        (n.leaving, n.focus) = (false, false);
        c.new_chat_aside = c.new_chat.take();
    }
}

/// What the pane learns each frame, before the window tells the engine what's on screen
/// (`MailApp::announce`): Teams off or signed out, it goes; the chat its creation ended in, or the
/// one-to-one chat found there already (the engine shows it), closes it, its draft going, its files
/// the message's now; the chat of someone to be accepted first, which nothing was sent to, closes it too, what
/// was typed waiting in that chat's box; one created for an agent or a command leaves it as it is; a chat
/// opened from behind it takes its place, the pane set aside as it is.
pub(crate) fn each_frame(s: &mut Session, c: &mut ConversationsUi) {
    if !(s.prefs.teams.on && s.prefs.teams.signed_in) {
        close(s, c);
    }
    let asked = [&c.new_chat, &c.new_chat_aside].into_iter().flatten().find_map(|n| n.asked.as_deref());
    match asked.and_then(|local| s.teams_creation(local)) {
        Some(TeamsCreation::Begun { .. }) => {
            (c.new_chat, c.new_chat_aside) = (None, None);
            super::writing::drop_draft(c, NEW, true);
        }
        Some(TeamsCreation::HeldBack { chat }) => {
            (c.new_chat, c.new_chat_aside) = (None, None);
            super::writing::hand_on(c, NEW, chat);
        }
        Some(TeamsCreation::NotMade { .. }) | None => {}
    }
    if c.new_chat.as_ref().is_some_and(|n| n.leaving) {
        c.new_chat_aside = c.new_chat.take().map(|n| NewChat { leaving: false, ..n });
    }
    talk::each_frame(s, c);
    webex::each_frame(s, c);
}

/// The pane's heading, and Cancel at its end (not while the conversation is created: the request is
/// out). Whether Cancel was clicked.
fn heading(ui: &mut Ui, t: &Tokens, waiting: bool) -> bool {
    ui.horizontal(|ui| {
        ui.label(RichText::new(tl!("New conversation")).font(theme::bold(17.0)).color(t.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.add_enabled(!waiting, egui::Link::new(tl!("Cancel"))).clicked()).inner
    })
    .inner
}

/// A sentence of the pane's, on as many lines as it takes.
fn line(ui: &mut Ui, text: &str, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text).size(12.5).color(color)).wrap());
}

/// Enter in the box with someone picked and something to send (`message`, the box's params):
/// the conversation asked for with them (by their ids, or their addresses for those known by it alone), the
/// group's name from two people on, and that first message.
pub(super) fn send(n: &mut NewChat, mut message: Map<String, Value>, acts: &mut Vec<Action>) {
    let people: Vec<String> = n.picked.iter().map(person_key).collect();
    message.insert("people".into(), json!(people));
    let topic = n.topic.trim();
    if n.picked.len() >= 2 && !topic.is_empty() {
        message.insert("topic".into(), json!(topic));
    }
    n.asked = None;
    n.asked_of.clone_from(&n.people.picked);
    acts.push(Action::Run("teams.create", Value::Object(message)));
}

/// The engine took what the pane asked for ([`send`]), and answered `v`: the pane goes by how that ends.
pub(crate) fn taken(c: &mut ConversationsUi, v: &Value) {
    let local = v.get("creating").or_else(|| v.get("local")).and_then(Value::as_str);
    if let (Some(n), Some(local)) = (c.new_chat.as_mut().or(c.new_chat_aside.as_mut()), local) {
        n.asked = Some(local.to_string());
    }
}

/// What the organisation's directory last answered.
fn answer(s: &Session) -> Option<Answer<'_, Person>> {
    s.teams.people.as_ref().map(|p| Answer { query: &p.query, people: &p.people, waiting: p.waiting, failed: p.failed })
}

/// The directory asked for the text "To:" gave, if any (an empty one: the people found forgotten); not for
/// one longer than an address.
fn look_up(query: Option<String>, acts: &mut Vec<Action>) {
    if let Some(query) = query.filter(|q| q.chars().count() <= TEAMS_QUERY_CHARS) {
        acts.push(Action::Run("teams.people", json!({"query": query})));
    }
}

/// The pane: the heading and Cancel, where the creation stands, "To:" and the group's name; the
/// box at the foot; the people found between. While the conversation is created, everything waits,
/// Cancel too.
pub(crate) fn pane(s: &Session, c: &mut ConversationsUi, ui: &mut Ui, t: &Tokens, acts: &mut Vec<Action>) {
    // Teams switched off or signed out meanwhile: nothing can be created.
    if !(s.prefs.teams.on && s.prefs.teams.signed_in) {
        close(s, c);
        return;
    }
    let waiting = matches!(s.teams.creating, Some(TeamsCreating::Waiting { .. }));
    let (mut cancel, mut way) = (false, None);
    egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 10)).show(ui, |ui| {
        cancel = heading(ui, t, waiting);
        // Cancel first: nothing typed or pressed in the same frame goes out.
        if cancel {
            return;
        }
        let Some(n) = c.new_chat.as_mut() else { return };
        way = state(s, n, ui, t);
        if waiting {
            ui.disable();
        }
        ui.add_space(6.0);
        look_up(n.line(to_id(), answer(s).as_ref(), ui, t), acts);
        if n.picked.len() >= 2 {
            ui.add_space(6.0);
            let name = egui::TextEdit::singleline(&mut n.topic).hint_text(tl!("Group name (optional)")).char_limit(NAME_CHARS);
            ui.add(name.desired_width(ui.available_width().min(TOPIC_W)));
        }
    });
    if cancel {
        close(s, c);
        return;
    }
    let line = ui.available_rect_before_wrap();
    ui.painter().hline(line.x_range(), line.top(), egui::Stroke::new(1.0, t.border));
    if waiting {
        ui.disable();
    }
    // The box first: it takes the foot of the pane, the people found the rest.
    super::writing::writing(s, &super::view::ChatView::of_teams(s), c, ui, t, NEW, acts);
    if let Some(n) = c.new_chat.as_mut() {
        let area = egui::ScrollArea::vertical().id_salt("teams-new-chat-found").auto_shrink([false, false]);
        let margin = egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 8));
        let answer = answer(s);
        let found = |ui: &mut Ui| {
            if outside::personal(n, answer.as_ref()) {
                way = outside::personal_ways(s, n, ui, t).or(way.take());
                return None;
            }
            n.list(to_id(), answer.as_ref(), ui, t)
        };
        let picked = area.show(ui, |ui| margin.show(ui, found).inner);
        look_up(picked.inner, acts);
    }
    let written = c.drafts.get(NEW).map(|d| d.text.as_str()).unwrap_or_default();
    outside::take(s, way, written, acts);
}

/// Where the creation stands, under the heading: "Creating the conversation…" while it's waited
/// for; a failure the pane asked for, why, and the ways out ([`outside::refusal`]), the one chosen.
fn state(s: &Session, n: &NewChat, ui: &mut Ui, t: &Tokens) -> outside::Chosen {
    if let Some(TeamsCreating::Waiting { .. }) = &s.teams.creating {
        line(ui, tl!("Creating the conversation…"), t.dim);
        return None;
    }
    // Its own: the last to fail may be another's.
    match n.asked.as_deref().and_then(|local| s.teams_creation(local)) {
        Some(TeamsCreation::NotMade { why, code }) => outside::refusal(s, n, *why, code.as_deref(), ui, t),
        _ => None,
    }
}

/// Why a conversation wasn't created, as the window says it (Teams' code on one line).
fn why_not(why: NotCreated, code: Option<&str>) -> String {
    match why {
        NotCreated::Offline => tl!("Teams can't be reached: try again").to_string(),
        NotCreated::Refused => match code {
            Some(code) => format!("{} ({})", tl!("Teams refused it"), one_line(code)),
            None => tl!("Teams refused it").to_string(),
        },
        NotCreated::TooMany => tl!("Another conversation is being created").to_string(),
        NotCreated::Outside => tl!("Either no one uses Teams at this address, or one of the two organizations doesn't allow it.").to_string(),
        // Teams' is made or isn't: only Webex loses an answer.
        NotCreated::Unconfirmed => tl!("Teams can't be reached: try again").to_string(),
    }
}
