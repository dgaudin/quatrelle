// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A new conversation (decision 14), written where the open chat is: Ctrl+N or the list's "New
//! conversation" opens it ([`open`]), Cancel closes it, what was typed let go; Esc sets it aside as
//! it is, for New conversation to bring back (it goes to a popup over the pane first, then to the
//! people listed under "To:": [`escape`]). The chat it hides isn't on screen (`MailApp::announce`
//! tells the engine so); a chat opened from behind it takes its place, the pane set aside the same
//! way ([`leave`], [`each_frame`]). "To:" (`people_row.rs`) picks the people, at most
//! `NEW_CHAT_PEOPLE`, in the organisation's directory (`teams.people`), a guest marked "External";
//! from two on, a group name. At the foot, a chat's box (`writing.rs`, its draft under [`NEW`]:
//! bold, italic, emoji, files and pictures; no "@" offer, no ↑): Enter there creates the
//! conversation with its first message ([`send`]), what was written staying in the pane until the
//! chat is made. While it is created, everything waits, Cancel too (the request is out: its answer
//! settles it); a failure the pane asked for says why, the people, the name, the text and the files
//! still there to try again; the chat made, or the one-to-one chat already there, takes the pane's
//! place ([`each_frame`]).
//!
//! Talk has a pane of its own, its people from the account's Nextcloud server ([`NewTalk`], its
//! draft under [`NEW_TALK`], `talk.people` and `talk.startWith`), and its own place aside: going from
//! one module to the other mixes neither the people nor the texts. The box is one for both
//! ([`Who`]).
//!
//! What is hostile here: the directory's names and addresses (Graph's), drawn and bounded by
//! `people_row.rs`; Teams' code for a refusal, on one line. The engine takes only the people the
//! directory gave (H13).

use egui::{Align, Color32, Layout, RichText, Ui};
use quatrelle_engine::model::pim::talk::TalkPick;
use quatrelle_engine::model::pim::teams::{NAME_CHARS, NotCreated, Person, one_line};
use quatrelle_engine::{Session, TeamsCreating};
use serde_json::{Map, Value, json};

use super::ConversationsUi;
use super::people_row::{Answer, Found, PeopleRow};
use crate::Action;
use crate::theme::{self, Tokens};

/// The new conversation's draft's key: no chat has an empty id.
pub(crate) const NEW: &str = "";
/// The new Talk conversation's: no row's id begins so.
pub(crate) const NEW_TALK: &str = "\u{1}new";
/// Talk's pane is written: Ctrl+N in Talk opens it. Until then nothing does.
const TALK_WRITTEN: bool = false;
/// The widest the group name's field is.
const TOPIC_W: f32 = 360.0;

/// What the new conversation's pane holds between frames: its "To:" (read and written as the
/// pane's own: `Deref`), and what is asked beside it.
#[derive(Clone, Debug, Default)]
pub(crate) struct NewChat {
    people: PeopleRow<Person>,
    /// The group's name (sent from two people on).
    pub(crate) topic: String,
    /// The pane asked for the conversation and the engine took it: a failure since is the pane's
    /// own, and said (one left from before it opened isn't).
    pub(super) asked: bool,
    /// A chat was opened from behind the pane: at the next frame it takes the pane's place.
    pub(super) leaving: bool,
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

/// What Talk's new conversation holds between frames: its "To:" (its own, as [`NewChat`]'s), and
/// what is asked beside it.
#[derive(Clone, Debug, Default)]
pub(crate) struct NewTalk {
    people: PeopleRow<TalkPick>,
    /// The account whose server makes it: changed, the people picked go.
    pub(crate) account: String,
    /// A group's name (sent as typed; empty, its people's names are it).
    pub(crate) name: String,
    /// As [`NewChat`]'s.
    pub(super) asked: bool,
}

impl std::ops::Deref for NewTalk {
    type Target = PeopleRow<TalkPick>;
    fn deref(&self) -> &PeopleRow<TalkPick> {
        &self.people
    }
}

impl std::ops::DerefMut for NewTalk {
    fn deref_mut(&mut self) -> &mut PeopleRow<TalkPick> {
        &mut self.people
    }
}

/// Whether `chat` is a new conversation's draft, of either service.
pub(super) fn is_new(chat: &str) -> bool {
    chat == NEW || chat == NEW_TALK
}

/// The new conversation the box is of, while the box is drawn.
pub(super) enum Who {
    Teams(NewChat),
    Talk(NewTalk),
}

impl Who {
    /// The pane whose draft is under `chat`, taken for the time of the box; none when it's closed.
    pub(super) fn take(c: &mut ConversationsUi, chat: &str) -> Option<Who> {
        if chat == NEW_TALK { c.new_talk.take().map(Who::Talk) } else { c.new_chat.take().map(Who::Teams) }
    }

    pub(super) fn put_back(self, c: &mut ConversationsUi) {
        match self {
            Who::Teams(n) => c.new_chat = Some(n),
            Who::Talk(n) => c.new_talk = Some(n),
        }
    }

    /// No one is picked yet.
    pub(super) fn no_one(&self) -> bool {
        match self {
            Who::Teams(n) => n.picked.is_empty(),
            Who::Talk(n) => n.picked.is_empty(),
        }
    }

    /// The conversation asked for, `message` (the box's params) its first message.
    pub(super) fn send(&mut self, message: Map<String, Value>, acts: &mut Vec<Action>) {
        match self {
            Who::Teams(n) => send(n, message, acts),
            Who::Talk(n) => send_talk(n, &message, acts),
        }
    }
}

/// Talk's: the conversation asked for with the people picked, the name typed from two on (or for a
/// group), and that first message, its words alone.
fn send_talk(n: &mut NewTalk, message: &Map<String, Value>, acts: &mut Vec<Action>) {
    let people: Vec<Value> = n.picked.iter().map(|p| json!({"source": p.source.code(), "id": p.id})).collect();
    let mut params = json!({"account": n.account, "people": people, "text": message.get("text")});
    let name = n.name.trim();
    if !name.is_empty()
        && let Some(o) = params.as_object_mut()
    {
        o.insert("name".into(), json!(name));
    }
    n.asked = true;
    acts.push(Action::Run("talk.startWith", params));
}

/// Talk's pane opened, or its "To:" given the keyboard again: the one set aside comes back as it
/// was. Nothing while no account's server chats.
pub(crate) fn open_talk(s: &Session, c: &mut ConversationsUi) {
    if TALK_WRITTEN && s.talk_can_chat() {
        (c.deleting, c.viewing) = (None, None);
        let n = c.new_talk.get_or_insert_with(|| c.new_talk_aside.take().unwrap_or_default());
        n.focus = true;
    }
}

/// A person of the organisation's directory: their address after the name, "External" before it for
/// a guest. An id is the same whatever its capitals.
impl From<&Person> for Found {
    fn from(p: &Person) -> Found {
        Found { key: p.id.to_ascii_lowercase(), name: p.name.clone(), detail: p.address.clone(), tag: p.guest.then(|| tl!("External")) }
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
        (c.deleting, c.viewing) = (None, None);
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
    if c.deleting.is_some() || egui::Popup::is_any_open(ctx) {
        return;
    }
    let Some(n) = c.new_chat.as_mut() else { return };
    if !n.take_escape(answer(s).as_ref()) {
        (n.leaving, n.focus) = (false, false);
        c.new_chat_aside = c.new_chat.take();
    }
}

/// What the pane learns each frame, before the window tells the engine what's on screen
/// (`MailApp::announce`): Teams off or signed out, it goes; the chat a creation ended in, or the
/// one-to-one chat found there already (the engine shows it), closes it, its draft going, its files
/// the message's now; a chat opened from behind it takes its place, the pane set aside as it is.
pub(crate) fn each_frame(s: &mut Session, c: &mut ConversationsUi) {
    if !(s.prefs.teams.on && s.prefs.teams.signed_in) {
        close(s, c);
    }
    if s.take_teams_created().is_some() {
        (c.new_chat, c.new_chat_aside) = (None, None);
        super::writing::drop_draft(c, NEW, true);
    }
    if c.new_chat.as_ref().is_some_and(|n| n.leaving) {
        c.new_chat_aside = c.new_chat.take().map(|n| NewChat { leaving: false, ..n });
    }
}

/// Enter in the box with someone picked and something to send (`message`, the box's params):
/// the conversation asked for with them, the group's name from two people on, and that first
/// message.
pub(super) fn send(n: &mut NewChat, mut message: Map<String, Value>, acts: &mut Vec<Action>) {
    let people: Vec<&str> = n.picked.iter().map(|p| p.id.as_str()).collect();
    message.insert("people".into(), json!(people));
    let topic = n.topic.trim();
    if n.picked.len() >= 2 && !topic.is_empty() {
        message.insert("topic".into(), json!(topic));
    }
    n.asked = true;
    acts.push(Action::Run("teams.create", Value::Object(message)));
}

/// What the organisation's directory last answered.
fn answer(s: &Session) -> Option<Answer<'_, Person>> {
    s.teams.people.as_ref().map(|p| Answer { query: &p.query, people: &p.people, waiting: p.waiting, failed: p.failed })
}

/// The directory asked for the text "To:" gave, if any (an empty one: the people found forgotten).
fn look_up(query: Option<String>, acts: &mut Vec<Action>) {
    if let Some(query) = query {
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
    let mut cancel = false;
    egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 10)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(tl!("New conversation")).font(theme::bold(17.0)).color(t.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| cancel = ui.add_enabled(!waiting, egui::Link::new(tl!("Cancel"))).clicked());
        });
        // Cancel first: nothing typed or pressed in the same frame goes out.
        if cancel {
            return;
        }
        let Some(n) = c.new_chat.as_mut() else { return };
        state(s, n, ui, t);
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
        let picked = area.show(ui, |ui| margin.show(ui, |ui| n.list(to_id(), answer(s).as_ref(), ui, t)).inner);
        look_up(picked.inner, acts);
    }
}

/// Where the creation stands, under the heading: "Creating the conversation…" while it's waited
/// for; a failure the pane asked for, in the danger colour, and why.
fn state(s: &Session, n: &NewChat, ui: &mut Ui, t: &Tokens) {
    let line = |ui: &mut Ui, text: &str, color: Color32| {
        ui.add(egui::Label::new(RichText::new(text).size(12.5).color(color)).wrap());
    };
    match &s.teams.creating {
        Some(TeamsCreating::Waiting { .. }) => line(ui, tl!("Creating the conversation…"), t.dim),
        Some(TeamsCreating::Failed { why, code }) if n.asked => {
            line(ui, tl!("Teams didn't create the conversation"), t.danger);
            line(ui, &why_not(*why, code.as_deref()), t.dim);
        }
        _ => {}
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
    }
}
