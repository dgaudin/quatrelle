// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Webex's new conversation of two, written where the open space is, as Teams' (`new_chat.rs`) and
//! Talk's (`talk.rs`) are: [`open`]ed as they are, Cancel lets it go, Esc and a space opened from
//! anywhere set it aside as it is ([`escape`], [`leave`]). "To:" takes one person: someone the
//! organisation's directory finds (`webex.people`), or a whole address, which is offered on a row of its
//! own ("Write to …") whatever the directory says, unless it has them. Once someone is picked the
//! keyboard goes to the box.
//!
//! Enter in the box asks for the conversation with its first message (`webex.startWith`), its words and
//! their looks: no file goes with that one. Everything stays until it is answered ([`each_frame`],
//! [`found_there`]). Made, or there already, it takes the pane's place, open as soon as the list has it
//! ([`show_made`]); one an agent began meanwhile sets the pane aside, what was typed kept. The people picked are of the directory of whoever is signed in:
//! with someone else signed in, they go.
//!
//! What is hostile here: the directory's names and addresses, drawn by `people_row.rs`, "External" before
//! a name of another organisation. An address is taken only when it is plainly one
//! ([`webex_address_ok`]), and whole: it is never cut to what a search takes, or a shorter one would be
//! someone else's.

use egui::Ui;
use quatrelle_engine::model::pim::teams::{NotCreated, PEOPLE_FOUND, PEOPLE_QUERY_CHARS, Person};
use quatrelle_engine::model::pim::webex::{webex_address_ok, webex_id_ok};
use quatrelle_engine::{Session, WebexStarting};
use serde_json::{Map, Value, json};

use super::super::people_row::{Answer, Found, PeopleRow, Takes};
use super::super::view::{ChatView, Service};
use super::super::{ConversationsUi, writing};
use super::{NEW_WEBEX, heading, line};
use crate::Action;
use crate::theme::Tokens;

/// The longest text "To:" takes, in characters: more than the longest address, so that none is cut to
/// another.
const TO_CHARS: usize = 320;

/// Whom a conversation is begun with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum To {
    /// Someone the directory found.
    Person(Person),
    /// A whole address, typed.
    Address(String),
}

/// A person as Teams' are: their address after the name, "External" before it for one of another
/// organisation. An address is its own name. An id is the same only to the letter.
impl From<&To> for Found {
    fn from(to: &To) -> Found {
        match to {
            // Webex's own word for someone of another organisation: they aren't a guest of the user's.
            To::Person(p) => Found { key: p.id.clone(), tag: p.guest.then(|| tl!("External")), note: None, ..Found::from(p) },
            To::Address(a) => Found { key: a.to_ascii_lowercase(), name: a.clone(), detail: String::new(), tag: None, note: None },
        }
    }
}

/// What Webex's new conversation holds between frames: its "To:".
#[derive(Clone, Debug)]
pub(crate) struct NewWebex {
    people: PeopleRow<To>,
    /// Whose directory the person picked is of (the id of who was signed in).
    of: String,
    /// The pane asked for the conversation and the engine took it: a failure since is the pane's own,
    /// and said.
    pub(crate) asked: bool,
    /// What it asked isn't answered yet: the conversation made is this one.
    pub(crate) sending: bool,
}

impl Default for NewWebex {
    fn default() -> Self {
        let takes = Takes { most: 1, chars: TO_CHARS, asked: PEOPLE_QUERY_CHARS, whole };
        NewWebex { people: PeopleRow::taking(takes), of: String::new(), asked: false, sending: false }
    }
}

impl std::ops::Deref for NewWebex {
    type Target = PeopleRow<To>;
    fn deref(&self) -> &PeopleRow<To> {
        &self.people
    }
}

impl std::ops::DerefMut for NewWebex {
    fn deref_mut(&mut self) -> &mut PeopleRow<To> {
        &mut self.people
    }
}

/// Whoever `typed` names by itself, a whole address, and what their row says.
fn whole(typed: &str) -> Option<(To, String)> {
    webex_address_ok(typed).then(|| (To::Address(typed.to_string()), tf!("Write to {address}", address = typed)))
}

impl NewWebex {
    /// The directory is that of `me` from now on: whoever was picked in another's goes.
    fn written_by(&mut self, me: &str) {
        if self.of != me {
            self.of = me.to_string();
            self.picked.clear();
            self.look_again();
        }
    }

    /// The conversation asked for with whom is picked, and `message` (the box's params), its words and
    /// their looks alone.
    pub(super) fn send(&mut self, mut message: Map<String, Value>, acts: &mut Vec<Action>) {
        let (key, who) = match self.picked.first() {
            Some(To::Person(p)) => ("person", p.id.clone()),
            Some(To::Address(a)) => ("address", a.clone()),
            None => return,
        };
        message.retain(|k, _| matches!(k.as_str(), "text" | "bold" | "italic"));
        message.insert(key.into(), json!(who));
        (self.asked, self.sending) = (true, true);
        acts.push(Action::Run("webex.startWith", Value::Object(message)));
    }
}

/// "To:"'s field's id.
fn to_id() -> egui::Id {
    egui::Id::unique("webex-new-chat-to")
}

/// The pane opened, or its "To:" given the keyboard again (the box, once someone is picked): the one set
/// aside comes back as it was. Nothing while Webex's messaging is off, or not allowed.
pub(crate) fn open(s: &Session, c: &mut ConversationsUi) {
    if s.webex_unavailable().is_some() {
        return;
    }
    (c.reading.deleting, c.viewing, c.webex_made) = (None, None, None);
    let n = c.new_webex.get_or_insert_with(|| c.new_webex_aside.take().unwrap_or_default());
    n.written_by(&s.prefs.webex_chat.me.id);
    n.look_again();
    if n.picked.is_empty() {
        n.focus = true;
    } else {
        writing::keyboard_to(c, NEW_WEBEX);
    }
}

/// The pane set aside as it is, for New conversation to bring back: Esc, or a space opened from anywhere
/// (the list, a notification), which is what is to be shown from then on.
pub(crate) fn leave(c: &mut ConversationsUi) {
    c.webex_made = None;
    if let Some(mut n) = c.new_webex.take() {
        n.focus = false;
        c.new_webex_aside = Some(n);
    }
}

/// Esc in Webex while the pane is open (`app/keys.rs`); whether it was the pane's. As Talk's: a popup over it or a
/// question closes by itself, then the people listed go, then the pane is set aside.
pub(crate) fn escape(ctx: &egui::Context, s: &Session, c: &mut ConversationsUi) -> bool {
    let Some(n) = c.new_webex.as_mut() else { return false };
    let over = c.asking.is_some() || egui::Popup::is_any_open(ctx);
    let people = found(s);
    if !over && !n.people.take_escape(answer(s, &people).as_ref()) {
        leave(c);
    }
    true
}

/// What the pane learns each frame, shown or aside: the conversation it asked for is made (it takes the
/// pane's place), Webex can't be used any more (the pane is set aside: nothing typed is lost), or someone
/// else signed in.
pub(super) fn each_frame(s: &mut Session, c: &mut ConversationsUi) {
    others_drafts(&s.prefs.webex_chat.me.id, c);
    if let Some(made) = s.take_webex_started() {
        if [&c.new_webex, &c.new_webex_aside].into_iter().flatten().any(|n| n.sending) {
            found_there(c)
        } else {
            leave(c)
        }
        c.webex_made = Some(made);
    }
    show_made(s, c);
    if s.webex_unavailable().is_some() {
        leave(c);
        return;
    }
    let waiting = matches!(s.webex_chats.starting, Some(WebexStarting::Waiting { .. }));
    for n in [c.new_webex.as_mut(), c.new_webex_aside.as_mut()].into_iter().flatten() {
        n.sending &= waiting;
        n.written_by(&s.prefs.webex_chat.me.id);
    }
}

/// Someone else than before is signed in (`me`): what was being written in the spaces of the other one goes.
/// The two may be in the same space, and one's words never leave under the other's name.
fn others_drafts(me: &str, c: &mut ConversationsUi) {
    if me.is_empty() || c.webex_of == me {
        return;
    }
    let before = std::mem::replace(&mut c.webex_of, me.to_string());
    if before.is_empty() {
        return;
    }
    let theirs = |(key, d): &(&String, &writing::ChatDraft)| d.is_of(Service::Webex) && key.as_str() != NEW_WEBEX;
    let gone: Vec<String> = c.drafts.iter().filter(theirs).map(|(key, _)| key.clone()).collect();
    for key in gone {
        writing::drop_draft(c, &key, false);
    }
}

/// The conversation just made open, once the list has its row: it is told apart from the first message's
/// going.
fn show_made(s: &mut Session, c: &mut ConversationsUi) {
    let Some(made) = c.webex_made.take() else { return };
    if s.webex_chats.row(&made).is_none() {
        c.webex_made = Some(made);
    } else if let Err(e) = s.run("webex.open", &json!({"chat": made})) {
        log::warn!("webex: the conversation made isn't shown: {e}");
    }
}

/// The conversation the pane asked for is there, its first message in it or on its way: the pane goes,
/// with what was written in it.
pub(crate) fn found_there(c: &mut ConversationsUi) {
    (c.new_webex, c.new_webex_aside) = (None, None);
    writing::drop_draft(c, NEW_WEBEX, true);
}

/// The people the directory last found, those who can be written to.
fn found(s: &Session) -> Vec<To> {
    let people = s.webex_chats.found.as_ref().map(|f| f.people.as_slice()).unwrap_or_default();
    people.iter().filter(|p| webex_id_ok(&p.id)).take(PEOPLE_FOUND).cloned().map(To::Person).collect()
}

/// What the directory last answered, `people` the ones it [`found`].
fn answer<'a>(s: &'a Session, people: &'a [To]) -> Option<Answer<'a, To>> {
    s.webex_chats.found.as_ref().map(|f| Answer { query: &f.query, people, waiting: f.waiting, failed: f.failed })
}

/// The directory asked for the text "To:" gave, if any (an empty one: the people found forgotten); not
/// for one longer than a name.
fn look_up(query: Option<String>, acts: &mut Vec<Action>) {
    if let Some(query) = query.filter(|q| q.chars().count() <= PEOPLE_QUERY_CHARS) {
        acts.push(Action::Run("webex.people", json!({"query": query})));
    }
}

/// The pane, as Teams' is: the heading and Cancel, where the creation stands, and "To:"; the box at the
/// foot, the people found between. While the conversation is created, everything waits.
pub(crate) fn pane(s: &Session, c: &mut ConversationsUi, ui: &mut Ui, t: &Tokens, acts: &mut Vec<Action>) {
    let waiting = matches!(s.webex_chats.starting, Some(WebexStarting::Waiting { .. }));
    let people = found(s);
    let mut cancel = false;
    let mut before = c.new_webex.as_ref().map_or(0, |n| n.picked.len());
    egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 10)).show(ui, |ui| {
        cancel = heading(ui, t, waiting);
        // Cancel first: nothing typed or pressed in the same frame goes out.
        if cancel {
            return;
        }
        let Some(n) = c.new_webex.as_mut() else { return };
        state(s, n, ui, t);
        if waiting {
            ui.disable();
        }
        ui.add_space(6.0);
        look_up(n.people.line(to_id(), answer(s, &people).as_ref(), ui, t), acts);
    });
    if cancel {
        c.new_webex = None;
        writing::drop_draft(c, NEW_WEBEX, false);
        return;
    }
    keyboard(c, ui, &mut before);
    let edge = ui.available_rect_before_wrap();
    ui.painter().hline(edge.x_range(), edge.top(), egui::Stroke::new(1.0, t.border));
    if waiting {
        ui.disable();
    }
    // The box first: it takes the foot of the pane, the people found the rest.
    writing::writing(s, &ChatView::of_webex(s), c, ui, t, NEW_WEBEX, acts);
    if let Some(n) = c.new_webex.as_mut() {
        let area = egui::ScrollArea::vertical().id_salt("webex-new-chat-found").auto_shrink([false, false]);
        let margin = egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 8));
        let picked = area.show(ui, |ui| margin.show(ui, |ui| n.people.list(to_id(), answer(s, &people).as_ref(), ui, t)).inner);
        look_up(picked.inner, acts);
        keyboard(c, ui, &mut before);
    }
}

/// Where the keyboard goes once the person picked changes (`before`: how many were): to the box, which is
/// what is left to do, or back to "To:" when they were taken away.
fn keyboard(c: &mut ConversationsUi, ui: &Ui, before: &mut usize) {
    let Some(n) = c.new_webex.as_mut() else { return };
    let now = n.picked.len();
    match std::mem::replace(before, now) {
        0 if now > 0 => writing::keyboard_to(c, NEW_WEBEX),
        1.. if now == 0 => n.focus = true,
        _ => return,
    }
    ui.ctx().request_repaint();
}

/// Where the creation stands, under the heading; a failure the pane asked for, in the danger colour, and
/// why. A lost answer isn't said to be a failure: the conversation may be there.
fn state(s: &Session, n: &NewWebex, ui: &mut Ui, t: &Tokens) {
    match &s.webex_chats.starting {
        Some(WebexStarting::Waiting { .. }) => line(ui, tl!("Creating the conversation…"), t.dim),
        Some(WebexStarting::Failed { why: NotCreated::Unconfirmed }) if n.asked => {
            line(ui, tl!("The conversation may have been created: look at the list before trying again"), t.danger);
        }
        Some(WebexStarting::Failed { why }) if n.asked => {
            line(ui, tl!("Webex didn't create the conversation"), t.danger);
            line(ui, why_not(*why), t.dim);
        }
        _ => {}
    }
}

/// Why a conversation wasn't created, as the window says it.
fn why_not(why: NotCreated) -> &'static str {
    match why {
        NotCreated::Offline => tl!("Webex can't be reached: a conversation is created online"),
        NotCreated::Refused | NotCreated::Outside => tl!("Webex refused it"),
        NotCreated::TooMany => tl!("Another conversation is being created"),
        NotCreated::Unconfirmed => tl!("The conversation may have been created: look at the list before trying again"),
    }
}
