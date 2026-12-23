// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Talk's new conversation, written where the open one is: Ctrl+N in Talk, the head of its list or
//! the ribbon opens it ([`open`]), as Teams' is (`new_chat.rs`): Cancel lets it go, Esc and a
//! conversation opened from anywhere set it aside as it is ([`escape`], [`leave`]). "To:" picks
//! people, groups and teams in the directory of the account's server (`talk.people`), and with
//! several accounts the pane says which; a group can be named, else it has its people's names, shown
//! before. What a pick brings with it is said before anything is sent: a group's people all join, an
//! e-mail address is invited by the server.
//!
//! Enter in the box asks for the conversation with its first message (`talk.startWith`), its words
//! alone; everything stays until it is answered ([`each_frame`]). Made, it takes the pane's place,
//! and who isn't in it is said ([`ended`]); a conversation someone else began meanwhile (an agent)
//! sets the pane aside, what was typed kept.
//!
//! What is hostile here: the directory's names and details, drawn by `people_row.rs`, their kind
//! before the name; an answer for another account or another window, which isn't this "To:"'s; the
//! server's refusal, of which the number alone is drawn.

use egui::Ui;
use quatrelle_engine::model::pim::talk::{Left, MAX_NAME, NewRoom, NotStarted, TalkPick, TalkSource};
use quatrelle_engine::model::pim::teams::one_line;
use quatrelle_engine::{Session, TalkStarted, TalkStarting};
use serde_json::{Map, Value, json};

use super::super::people_row::{Answer, PeopleRow};
use super::super::view::ChatView;
use super::super::{ConversationsUi, writing};
use super::{NEW_TALK, TOPIC_W, heading, line};
use crate::theme::Tokens;
use crate::{Action, widgets};

/// The longest a name is in the sentence saying who wasn't added, and that sentence's names.
const LEFT_NAME: usize = 60;
const LEFT_NAMES: usize = 400;

/// What Talk's new conversation holds between frames: its "To:" (its own, as Teams' is), and what is
/// asked beside it.
#[derive(Clone, Debug, Default)]
pub(crate) struct NewTalk {
    people: PeopleRow<TalkPick>,
    /// The account whose server makes it: changed, the people picked go.
    pub(crate) account: String,
    /// A group's name (sent as typed; empty, its people's names are it).
    pub(crate) name: String,
    /// The pane asked for the conversation and the engine took it: a failure since is the pane's
    /// own, and said.
    pub(crate) asked: bool,
    /// What it asked isn't answered yet: the conversation made is this one.
    pub(crate) sending: bool,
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

impl NewTalk {
    /// The conversation as it would be asked for.
    fn room(&self) -> NewRoom {
        NewRoom { people: self.picked.clone(), name: self.name.clone() }
    }

    /// It is a group's: several people, or anyone but one account of the server.
    fn is_group(&self) -> bool {
        !self.picked.is_empty() && self.room().one_to_one().is_none()
    }

    fn has(&self, kinds: &[TalkSource]) -> bool {
        self.picked.iter().any(|p| kinds.contains(&p.source))
    }

    /// The account whose server makes it, `account` from now on: the people picked were the other's.
    fn write_from(&mut self, account: &str) {
        if self.account != account {
            self.account = account.to_string();
            self.picked.clear();
            self.look_again();
        }
    }

    /// The conversation asked for with the people picked, a group's name when one is typed, and
    /// `message` (the box's params), its words alone.
    pub(super) fn send(&mut self, message: &Map<String, Value>, acts: &mut Vec<Action>) {
        let people: Vec<Value> = self.picked.iter().map(|p| json!({"source": p.source.code(), "id": p.id})).collect();
        let mut params = json!({"account": self.account, "people": people, "text": message.get("text")});
        let name = self.name.trim();
        if self.is_group()
            && !name.is_empty()
            && let Some(o) = params.as_object_mut()
        {
            o.insert("name".into(), json!(name));
        }
        (self.asked, self.sending) = (true, true);
        acts.push(Action::Run("talk.startWith", params));
    }
}

/// "To:"'s field's id.
fn to_id() -> egui::Id {
    egui::Id::unique("talk-new-chat-to")
}

/// The account a new conversation is begun with: the open conversation's, else the first that can.
fn first_account(s: &Session) -> Option<String> {
    let writers = s.talk_writers();
    let open = s.talk_chats.open.as_deref().and_then(|o| s.talk_chats.account_of(o)).filter(|a| writers.contains(a));
    open.or(writers.first().copied()).map(str::to_string)
}

/// The pane opened, or its "To:" given the keyboard again: the one set aside comes back as it was
/// (what "To:" holds looked up again, another window may have searched since). Nothing while no
/// account's server chats.
pub(crate) fn open(s: &Session, c: &mut ConversationsUi) {
    if !s.talk_can_chat() {
        return;
    }
    let Some(account) = first_account(s) else { return };
    (c.reading.deleting, c.viewing) = (None, None);
    let n = c.new_talk.get_or_insert_with(|| c.new_talk_aside.take().unwrap_or_default());
    if !s.talk_writers().contains(&n.account.as_str()) {
        n.write_from(&account);
    }
    n.look_again();
    n.focus = true;
}

/// The pane set aside as it is, for New conversation to bring back: Esc, or a conversation opened
/// from anywhere (the list, a search, a notification).
pub(crate) fn leave(c: &mut ConversationsUi) {
    if let Some(mut n) = c.new_talk.take() {
        n.focus = false;
        c.new_talk_aside = Some(n);
    }
}

/// Esc in Talk while the pane is open; whether it was the pane's. As Teams': a popup over it or a
/// question closes by itself, then the people listed go, then the pane is set aside.
pub(crate) fn escape(ctx: &egui::Context, s: &Session, c: &mut ConversationsUi) -> bool {
    let Some(n) = c.new_talk.as_mut() else { return false };
    let over = c.asking.is_some() || egui::Popup::is_any_open(ctx);
    if !over && !n.people.take_escape(answer(s, &n.account).as_ref()) {
        leave(c);
    }
    true
}

/// What the pane learns each frame, shown or aside: the conversation it asked for is made (it takes
/// the pane's place), its account no longer chats (another's people are picked), or none does (the
/// pane is set aside: nothing typed is lost).
pub(super) fn each_frame(s: &mut Session, c: &mut ConversationsUi) {
    if let Some(started) = s.take_talk_started() {
        ended(s, c, &started);
    }
    let waiting = matches!(s.talk_chats.groups.starting, Some(TalkStarting::Waiting { .. }));
    let account = first_account(s);
    if account.is_none() {
        leave(c);
    }
    for n in [c.new_talk.as_mut(), c.new_talk_aside.as_mut()].into_iter().flatten() {
        n.sending &= waiting;
        if let Some(account) = &account
            && !s.talk_writers().contains(&n.account.as_str())
        {
            n.write_from(account);
        }
    }
}

/// A conversation was made, or found, and is open: the pane that asked for it goes, what was written
/// with it (it is in the conversation now, or waits in its box); one that didn't is set aside. Those
/// who aren't in it are named, with why.
pub(crate) fn ended(s: &mut Session, c: &mut ConversationsUi, started: &TalkStarted) {
    if [&c.new_talk, &c.new_talk_aside].into_iter().flatten().any(|n| n.sending) {
        (c.new_talk, c.new_talk_aside) = (None, None);
        writing::drop_draft(c, NEW_TALK, true);
    } else {
        leave(c);
    }
    let left = (!started.left.is_empty()).then(|| tf!("Not added: {names}", names = left_out(&started.left)));
    let unsent = (!started.sent).then(|| tl!("No one could be added: your message wasn't sent").to_string());
    let said: Vec<String> = unsent.into_iter().chain(left).collect();
    if !said.is_empty() {
        s.notice(said.join("\n"), true);
    }
}

/// Those who weren't added, each with why.
pub(crate) fn left_out(left: &[(TalkPick, Left)]) -> String {
    let one = |(p, why): &(TalkPick, Left)| format!("{} ({})", widgets::shorten(&one_line(&p.name), LEFT_NAME), why_left(*why));
    widgets::shorten(&left.iter().map(one).collect::<Vec<_>>().join(", "), LEFT_NAMES)
}

/// Why someone wasn't added.
fn why_left(why: Left) -> String {
    match why {
        Left::NotFound => tl!("not found").to_string(),
        Left::Banned => tl!("banned from this conversation").to_string(),
        Left::OtherServers => tl!("people of other servers aren't allowed here").to_string(),
        Left::Guests => tl!("guests aren't allowed here").to_string(),
        Left::NoAnswer => tl!("no answer").to_string(),
        Left::Offline => tl!("Offline: nothing was done").to_string(),
        Left::NotModerator => tf!("refused ({status})", status = 403),
        Left::Refused { status } => tf!("refused ({status})", status = status),
    }
}

/// What `account`'s directory last answered to this "To:" (not to someone to be added to a
/// conversation there is).
fn answer<'a>(s: &'a Session, account: &str) -> Option<Answer<'a, TalkPick>> {
    let found = s.talk_chats.groups.found.as_ref().filter(|f| f.account == account && f.chat.is_none())?;
    Some(Answer { query: &found.query, people: &found.people, waiting: found.waiting, failed: found.failed })
}

/// `account`'s directory asked for the text "To:" gave, if any (an empty one: the people found
/// forgotten).
fn look_up(account: &str, query: Option<String>, acts: &mut Vec<Action>) {
    if let Some(query) = query {
        acts.push(Action::Run("talk.people", json!({"account": account, "query": query})));
    }
}

/// The pane, as Teams' is: the heading and Cancel, where the creation stands, the account when there
/// are several, "To:", a group's name and what its people bring; the box at the foot, the people
/// found between. While the conversation is created, everything waits.
pub(crate) fn pane(s: &Session, c: &mut ConversationsUi, ui: &mut Ui, t: &Tokens, acts: &mut Vec<Action>) {
    let waiting = matches!(s.talk_chats.groups.starting, Some(TalkStarting::Waiting { .. }));
    let mut cancel = false;
    egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 10)).show(ui, |ui| {
        cancel = heading(ui, t, waiting);
        // Cancel first: nothing typed or pressed in the same frame goes out.
        if cancel {
            return;
        }
        let Some(n) = c.new_talk.as_mut() else { return };
        state(s, n, ui, t);
        if waiting {
            ui.disable();
        }
        ui.add_space(6.0);
        accounts(s, n, ui, t);
        let query = n.people.line(to_id(), answer(s, &n.account).as_ref(), ui, t);
        look_up(&n.account, query, acts);
        group(s, n, ui, t);
    });
    if cancel {
        c.new_talk = None;
        writing::drop_draft(c, NEW_TALK, false);
        return;
    }
    let edge = ui.available_rect_before_wrap();
    ui.painter().hline(edge.x_range(), edge.top(), egui::Stroke::new(1.0, t.border));
    if waiting {
        ui.disable();
    }
    // The box first: it takes the foot of the pane, the people found the rest.
    writing::writing(s, &ChatView::of_talk(s), c, ui, t, NEW_TALK, acts);
    if let Some(n) = c.new_talk.as_mut() {
        let area = egui::ScrollArea::vertical().id_salt("talk-new-chat-found").auto_shrink([false, false]);
        let margin = egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 8));
        let found = answer(s, &n.account);
        let picked = area.show(ui, |ui| margin.show(ui, |ui| n.people.list(to_id(), found.as_ref(), ui, t)).inner);
        look_up(&n.account, picked.inner, acts);
    }
}

/// With several accounts, the one whose server makes the conversation; another chosen, the people
/// picked go: they are the first one's.
fn accounts(s: &Session, n: &mut NewTalk, ui: &mut Ui, t: &Tokens) {
    let writers = s.talk_writers();
    if writers.len() < 2 {
        return;
    }
    let named = |id: &str| s.account(id).map(|a| widgets::shorten(&one_line(&a.config.email), 48)).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(tl!("With the account")).size(13.5).color(t.dim));
        egui::ComboBox::from_id_salt("talk-new-chat-account").selected_text(named(&n.account)).show_ui(ui, |ui| {
            for id in writers {
                if ui.selectable_label(id == n.account, named(id)).clicked() {
                    n.write_from(id);
                    n.focus = true;
                }
            }
        });
    });
    ui.add_space(6.0);
}

/// A group's name, from two people on or for a group alone, the name it has without one shown in its
/// place; and what follows from who is picked.
fn group(s: &Session, n: &mut NewTalk, ui: &mut Ui, t: &Tokens) {
    if !n.is_group() {
        return;
    }
    ui.add_space(6.0);
    if !s.talk_makes_groups(&n.account) {
        line(ui, tl!("This server only lets you write to one person at a time"), t.danger);
        return;
    }
    let named = NewRoom { name: String::new(), ..n.room() }.shown_name();
    ui.horizontal(|ui| {
        let width = ui.available_width().min(TOPIC_W);
        let hint = widgets::shorten(&named, 48);
        ui.add(egui::TextEdit::singleline(&mut n.name).hint_text(hint).char_limit(MAX_NAME).desired_width(width));
        ui.label(egui::RichText::new(tl!("Group name (optional)")).size(12.5).color(t.dim));
    });
    if n.has(&[TalkSource::Group, TalkSource::Team]) {
        ui.add_space(4.0);
        line(ui, tl!("Everyone in the group or team joins; people added to it later may join too"), t.dim);
    }
    if n.has(&[TalkSource::Email]) {
        ui.add_space(4.0);
        line(ui, tl!("The server sends them an invitation; guests may then join with the link"), t.dim);
    }
}

/// Where the creation stands, under the heading; a failure the pane asked for, in the danger colour,
/// and why. A lost answer isn't said to be a failure: the conversation may be there.
fn state(s: &Session, n: &NewTalk, ui: &mut Ui, t: &Tokens) {
    match &s.talk_chats.groups.starting {
        Some(TalkStarting::Waiting { .. }) => line(ui, tl!("Creating the conversation…"), t.dim),
        Some(TalkStarting::Failed { why: NotStarted::MayExist }) if n.asked => {
            line(ui, tl!("The conversation may have been created: look at the list before trying again"), t.danger);
        }
        Some(TalkStarting::Failed { why }) if n.asked => {
            line(ui, tl!("Talk didn't create the conversation"), t.danger);
            line(ui, &why_not(*why), t.dim);
        }
        _ => {}
    }
}

/// Why a conversation wasn't created, as the window says it (of the server's words, its number).
fn why_not(why: NotStarted) -> String {
    match why {
        NotStarted::Offline => tl!("Talk can't be reached: a conversation is created online").to_string(),
        NotStarted::MayExist => tl!("The conversation may have been created: look at the list before trying again").to_string(),
        NotStarted::OnlyOne => tl!("This server only lets you write to one person at a time").to_string(),
        NotStarted::Refused { status } => tf!("Nextcloud answered with an error ({status})", status = status),
    }
}
