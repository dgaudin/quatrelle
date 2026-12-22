// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The people of a Talk conversation (`talk.members`): who is there and with which role, people
//! added, someone taken out, a moderator made or unmade. The window asks for the list as it opens
//! and only ever draws the one the server last said (`TalkChats::groups`); its rows are in
//! `members/rows.rs`. A moderator has "To:" at the top (`people_row.rs`: what the directory finds
//! is listed in the place of the people while something is typed) and a ⋯ on each row; anyone else
//! has the list alone. Taking someone out is asked first, naming them and the conversation, and
//! that question takes the list's place: Cancel is its default button, and a click that lands on
//! it as it appears (the second of a double one on "Remove…") does nothing.
//!
//! A conversation of two has no one to add to: "Add people…", at the foot of its participants'
//! menu, begins a new group with the other person already picked ([`new_group`]).
//!
//! What is hostile here: every name came from the server or from people on others: drawn on one
//! line, its kind before it, whole. A right the server announces only shows an entry: its refusal
//! decides; one lost while the window is open takes away what was picked and what was asked.

use egui::{Color32, Key, Modifiers, RichText, Ui, vec2};
use quatrelle_engine::model::pim::talk::{Left, MAX_PICKS, MEMBERS_HIDDEN, MemberError, TalkMember, TalkPick, TalkSource, pick_of};
use quatrelle_engine::model::pim::teams::{ChatKind, ChatRow, one_line};
use quatrelle_engine::{ChatActionId, ChatService, Session, TalkMembers};
use serde_json::{Value, json};

use crate::dialogs::{button_row, danger_buttons, title};
use crate::panes::conversations::people_row::{Answer, PeopleRow};
use crate::panes::conversations::{self, ConversationsUi, Pick};
use crate::theme::Tokens;
use crate::{Action, Dialog, widgets};

mod rows;

/// The window is written: "Manage people…" is offered where the engine says the conversation has
/// people to manage. Until then no menu, ribbon or bar shows it.
const WRITTEN: bool = true;
/// Talk's new conversation opens (`new_chat.rs`, its own `TALK_WRITTEN`) and says "A new group is
/// made; this conversation stays as it is" with it: "Add people…" is offered in a conversation of
/// two. Until then its menu doesn't have it.
const NEW_GROUP_WRITTEN: bool = false;

/// How wide the window is, inside: as wide as a dialog gets by itself, or what the app's window
/// has room for.
const WIDTH: f32 = 556.0;
/// The most characters of a name in a sentence (the row and its tip have it whole).
const SAID: usize = 60;
/// How long after the question about taking someone out appeared its yes isn't taken, in seconds.
const TOO_SOON: f64 = 0.4;

/// What the window holds.
#[derive(Clone, Debug, Default)]
pub struct MembersForm {
    /// The conversation (a row id), and its name.
    pub(crate) chat: String,
    pub(crate) name: String,
    /// "To:", whom to add; those the server refuses stay in it.
    pub(crate) people: PeopleRow<TalkPick>,
    /// Someone asked to be taken out (their number): the question is shown in the list's place.
    pub(crate) confirming: Option<i64>,
    pub(crate) error: Option<String>,
    /// When the question was first drawn (the window's clock, in seconds).
    confirming_since: Option<f64>,
    /// The list was asked for, and has come.
    asked: bool,
    listed: bool,
    /// People are being added; an addition ended here since the window opened (what it left out,
    /// and that guests can now join, are said only then).
    adding: bool,
    added: bool,
    /// Someone's place was changed from here (why the last wasn't is said only then).
    changed: bool,
}

/// What the participants' menu of the bar ends with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Foot {
    /// "Manage people…": this window.
    Manage,
    /// "Add people…", in a conversation of two: a new group.
    NewGroup,
}

/// Whether the entry is shown at all, possible or not.
pub(crate) fn offered() -> bool {
    WRITTEN
}

/// What opens the window for conversation `chat`; nothing for one not listed.
pub(crate) fn open(s: &Session, chat: &str) -> Option<Action> {
    let name = one_line(&s.talk_chats.row(chat)?.name);
    Some(Action::Dialog(Dialog::TalkMembers(Box::new(MembersForm { chat: chat.to_string(), name, ..MembersForm::default() }))))
}

/// What the participants' menu of conversation `row` ends with, if anything.
pub(super) fn foot(s: &Session, row: &ChatRow) -> Option<Foot> {
    if WRITTEN && s.talk_has_people(&row.id) {
        return Some(Foot::Manage);
    }
    (NEW_GROUP_WRITTEN && grows(s, row)).then_some(Foot::NewGroup)
}

/// Whether a group can be begun from conversation `row`: one of two, with an account of this
/// server, which makes groups.
pub(super) fn grows(s: &Session, row: &ChatRow) -> bool {
    let account = s.talk_chats.account_of(&row.id);
    s.talk_can_chat() && row.kind == ChatKind::OneOnOne && !row.federated && row.person.is_some() && account.is_some_and(|a| s.talk_makes_groups(a))
}

/// What a click on that entry does.
pub(super) fn picked(s: &Session, row: &ChatRow, foot: Foot) -> Option<Action> {
    match foot {
        Foot::Manage => open(s, &row.id),
        Foot::NewGroup => {
            let pick = Pick { service: ChatService::Talk, chat: row.id.clone(), message: None, id: ChatActionId::NewChat, params: json!({}) };
            Some(Action::ChatPick(pick))
        }
    }
}

/// "Add people…" in the conversation of two `chat`: Talk's new conversation opened with the other
/// person picked, alone: whoever was picked in one set aside is let go of, so that nobody the user
/// doesn't expect is written to (the text typed stays). Nothing where a group can't be begun.
pub(crate) fn new_group(s: &Session, c: &mut ConversationsUi, chat: &str) {
    let Some(row) = s.talk_chats.row(chat).filter(|r| grows(s, r)) else { return };
    let (Some(account), Some(id)) = (s.talk_chats.account_of(chat), row.person.as_deref()) else { return };
    let Some(other) = pick_of(TalkSource::User, id, &row.name, "") else { return };
    conversations::open_new_talk(s, c);
    let Some(n) = c.new_talk.as_mut() else { return };
    n.account = account.to_string();
    n.name.clear();
    n.to.clear();
    n.picked = vec![other];
    n.focus = true;
}

/// Whether someone can be acted on from here: of a kind and with a role that are known, and as the
/// model says ([`TalkMember::removable`]).
fn acted_on(p: &TalkMember) -> bool {
    p.source != TalkSource::Other && p.removable()
}

/// Someone's name in a sentence: on one line, not too long; "Guest" for one who gave none.
fn said_name(p: &TalkMember) -> String {
    let name = rows::name_of(p);
    if name.is_empty() { tl!("Guest").to_string() } else { widgets::shorten(&name, SAID) }
}

/// "To:"'s field's id.
fn to_id() -> egui::Id {
    egui::Id::unique("talk-members-to")
}

/// The window; whether it stays open.
pub(crate) fn draw(ui: &mut Ui, f: &mut MembersForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    let wide = WIDTH.min(ui.ctx().content_rect().width() - 60.0).max(280.0);
    ui.set_width(wide);
    // As it is called now: the question about taking someone out names it.
    if let Some(row) = s.talk_chats.row(&f.chat) {
        f.name = one_line(&row.name);
    }
    let list = s.talk_chats.groups.members.as_ref().filter(|m| m.chat == f.chat);
    // Asked as the window opens, and once more if another conversation's took its place.
    if !f.asked || (f.listed && list.is_none()) {
        f.people.focus |= !f.asked;
        (f.asked, f.listed) = (true, false);
        acts.push(Action::Run("talk.members", json!({"chat": f.chat})));
    }
    f.listed |= list.is_some();
    let manages = s.talk_manages_people(&f.chat);
    settle(f, list, manages);
    let answer = answer(s, &f.chat);
    escape(ui, f, answer.as_ref());
    let going = f.confirming.and_then(|n| list?.people.iter().find(|p| p.attendee == n)).filter(|p| acted_on(p));
    if let (Some(who), Some(m)) = (going, list) {
        question(ui, f, who, m, t, acts);
        return true;
    }
    (f.confirming, f.confirming_since) = (None, None);

    title(ui, t, &tf!("People in “{name}”", name = widgets::shorten(&f.name, SAID)));
    if manages {
        to_line(ui, f, list, answer.as_ref(), s, t, acts);
    }
    notes(ui, f, s, list, manages, t);
    ui.add_space(4.0);
    let top = ui.cursor().min;
    ui.painter().hline(top.x..=top.x + wide, top.y, egui::Stroke::new(1.0, t.border));
    ui.add_space(4.0);
    let people = list.map(|m| m.people.as_slice()).unwrap_or_default();
    // What the directory finds takes the people's place, as tall: the window doesn't move under
    // the pointer while one types.
    let tall = rows::height_of(people.len());
    if manages && !f.people.to.trim().is_empty() && f.people.picked.len() < MAX_PICKS {
        let found = egui::ScrollArea::vertical().id_salt("talk-members-found").max_height(tall).min_scrolled_height(tall).auto_shrink([false, false]);
        let query = found.show(ui, |ui| f.people.list(to_id(), answer.as_ref(), ui, t)).inner;
        look_up(f, s, query, acts);
    } else if let Some(m) = list.filter(|m| !m.people.is_empty()) {
        if let Some(did) = rows::list(ui, m, manages, tall, t) {
            act(f, did, acts);
        }
        if m.cut {
            note(ui, &tf!("The first {n} people", n = widgets::count_text(m.people.len() as u64)), t.dim);
        }
    } else {
        let failed = f.error.is_some() || list.is_some_and(|m| m.error.is_some());
        ui.allocate_ui(vec2(wide, tall), |ui| {
            ui.set_min_size(vec2(wide, tall));
            if !failed {
                busy(ui, tl!("Loading…"), t);
            }
        });
    }
    button_row(ui, |ui| !ui.button(tl!("Close")).clicked())
}

/// What changed since the last frame: the right to manage lost, nothing is left to add nor to take
/// out; an addition over, only those left out stay picked (all of them when it wasn't begun).
fn settle(f: &mut MembersForm, list: Option<&TalkMembers>, manages: bool) {
    if !manages {
        (f.people, f.confirming, f.adding) = (PeopleRow::default(), None, false);
        return;
    }
    let Some(m) = list else { return };
    if m.adding {
        f.adding = true;
    } else if std::mem::take(&mut f.adding) && f.error.is_none() {
        f.people.picked = m.not_added.iter().take(MAX_PICKS).map(|(p, _)| p.clone()).collect();
        (f.people.focus, f.added) = (true, true);
    }
    // No answer came, but the list shows them: they are there.
    if f.added && m.not_added.iter().any(|(_, why)| *why == Left::NoAnswer) {
        let there = |p: &TalkPick| why_left(m, p) == Some(Left::NoAnswer) && m.people.iter().any(|q| p.is(q.source, &q.id));
        f.people.picked.retain(|p| !there(p));
    }
}

/// Why `p` wasn't added the last time.
fn why_left(m: &TalkMembers, p: &TalkPick) -> Option<Left> {
    m.not_added.iter().find(|(q, _)| q.is(p.source, &p.id)).map(|(_, why)| *why)
}

/// Esc, before the dialog has it: a menu open closes by itself, the question is a no, what is
/// typed is emptied; else the window closes.
fn escape(ui: &Ui, f: &mut MembersForm, answer: Option<&Answer<'_, TalkPick>>) {
    let pressed = ui.input(|i| i.key_pressed(Key::Escape)) && !egui::Popup::is_any_open(ui.ctx());
    if pressed && (f.confirming.take().is_some() || f.people.take_escape(answer)) {
        ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    }
}

/// What the server's directory last answered for this conversation.
fn answer<'a>(s: &'a Session, chat: &str) -> Option<Answer<'a, TalkPick>> {
    let found = s.talk_chats.groups.found.as_ref().filter(|g| g.chat.as_deref() == Some(chat))?;
    Some(Answer { query: &found.query, people: &found.people, waiting: found.waiting, failed: found.failed })
}

/// The directory asked for the text "To:" gave, if any (an empty one: the people found forgotten),
/// those already in the conversation left out. What was refused before is said no longer.
fn look_up(f: &mut MembersForm, s: &Session, query: Option<String>, acts: &mut Vec<Action>) {
    if let (Some(query), Some(account)) = (query, s.talk_chats.account_of(&f.chat)) {
        f.error = None;
        acts.push(Action::Run("talk.people", json!({"account": account, "query": query, "chat": f.chat})));
    }
}

/// "To:" and Add, nothing taken while people are being added; what adding those picked does, said
/// before it's done.
fn to_line(
    ui: &mut Ui,
    f: &mut MembersForm,
    list: Option<&TalkMembers>,
    answer: Option<&Answer<'_, TalkPick>>,
    s: &Session,
    t: &Tokens,
    acts: &mut Vec<Action>,
) {
    let adding = list.is_some_and(|m| m.adding);
    ui.add_enabled_ui(!adding, |ui| {
        ui.horizontal_top(|ui| {
            let room = ui.available_width() - widgets::primary_button_w(ui, "Add") - ui.spacing().item_spacing.x;
            let query = ui.vertical(|ui| {
                ui.set_width(room.max(120.0));
                f.people.line(to_id(), answer, ui, t)
            });
            look_up(f, s, query.inner, acts);
            let ready = list.is_some() && !adding && !f.people.picked.is_empty();
            if widgets::primary_button(ui, "Add", t, ready).clicked() {
                let people: Vec<Value> = f.people.picked.iter().map(|p| json!({"source": p.source.code(), "id": p.id})).collect();
                (f.error, f.adding, f.added) = (None, true, false);
                acts.push(Action::Run("talk.addPeople", json!({"chat": f.chat, "people": people})));
            }
        });
    });
    if adding {
        busy(ui, tl!("Adding…"), t);
        return;
    }
    let picks = |of: fn(TalkSource) -> bool| f.people.picked.iter().any(|p| of(p.source));
    if picks(|k| matches!(k, TalkSource::Group | TalkSource::Team)) {
        note(ui, tl!("Everyone in the group or team joins; people added to it later may join too"), t.dim);
    }
    if picks(|k| k == TalkSource::Email) {
        note(ui, tl!("The server sends them an invitation; guests may then join with the link"), t.dim);
    }
}

/// What there is to say above the list: why something wasn't done, who wasn't added, what the
/// user can't do.
fn notes(ui: &mut Ui, f: &MembersForm, s: &Session, list: Option<&TalkMembers>, manages: bool, t: &Tokens) {
    if let Some(why) = f.error.as_ref() {
        note(ui, why, t.danger);
    }
    let hidden = list.is_some_and(|m| m.error.as_deref() == Some(MEMBERS_HIDDEN));
    if let Some(why) = list.and_then(|m| m.error.as_deref()) {
        note(ui, &super::why_text(why), if hidden { t.dim } else { t.danger });
    }
    if s.talk_chats.row(&f.chat).is_none() {
        note(ui, tl!("This conversation is no longer there"), t.danger);
    } else if !manages && !hidden {
        note(ui, tl!("Only moderators add or remove people"), t.dim);
    }
    let Some(m) = list.filter(|_| manages) else { return };
    if f.added {
        let left: Vec<(&TalkPick, Left)> = f.people.picked.iter().filter_map(|p| Some((p, why_left(m, p)?))).collect();
        if let Some(said) = not_added(&left) {
            // Twenty people can each have a reason: the lines have a place of their own.
            let area = egui::ScrollArea::vertical().id_salt("talk-members-left").max_height(72.0).auto_shrink([false, true]);
            area.show(ui, |ui| note(ui, &said, t.danger));
        }
        if left.iter().any(|(_, why)| *why == Left::NotModerator) {
            note(ui, tl!("Only moderators add or remove people"), t.danger);
        }
        if m.opened {
            note(ui, tl!("Guests can now join this conversation with its link"), t.warn);
        }
    }
    if let Some((who, why)) = m.refused.filter(|_| f.changed) {
        let why = why_refused(why);
        match m.people.iter().find(|p| p.attendee == who) {
            Some(p) => note(ui, &format!("{}: {why}", said_name(p)), t.danger),
            None => note(ui, &why, t.danger),
        }
    }
}

/// "Not added: Dora (banned from this conversation)", each with why; none when nobody was left
/// out. Someone the user may not add is named without: that is said once, after.
pub(crate) fn not_added(left: &[(&TalkPick, Left)]) -> Option<String> {
    let one = |(p, why): &(&TalkPick, Left)| {
        let name = widgets::shorten(&one_line(&p.name), SAID);
        match left_text(*why) {
            Some(why) => format!("{name} ({why})"),
            None => name,
        }
    };
    let names: Vec<String> = left.iter().map(one).collect();
    (!names.is_empty()).then(|| tf!("Not added: {names}", names = names.join(", ")))
}

/// Why someone wasn't added, to go after their name; none for what is said of the user themself.
fn left_text(why: Left) -> Option<String> {
    Some(match why {
        Left::NotFound => tl!("not found").to_string(),
        Left::Banned => tl!("banned from this conversation").to_string(),
        Left::OtherServers => tl!("people of other servers aren't allowed here").to_string(),
        Left::Guests => tl!("guests aren't allowed here").to_string(),
        Left::NotModerator => return None,
        Left::Refused { status } => tf!("refused ({status})", status = status),
        Left::NoAnswer => tl!("no answer").to_string(),
    })
}

/// Why someone's place wasn't changed.
fn why_refused(why: MemberError) -> String {
    match why {
        MemberError::LastModerator => tl!("The last moderator can't be removed").to_string(),
        MemberError::Owner => tl!("An owner can't be removed").to_string(),
        MemberError::NotModerator => tl!("Only moderators add or remove people").to_string(),
        MemberError::Gone => tl!("This conversation is no longer there").to_string(),
        MemberError::NotHere => tl!("This person is no longer in the conversation").to_string(),
        MemberError::Refused { status } => tf!("Nextcloud answered with an error ({status})", status = status),
        MemberError::Offline => tl!("Nextcloud can't be reached right now").to_string(),
    }
}

/// What was picked in someone's ⋯: taking them out is asked first.
fn act(f: &mut MembersForm, did: rows::Did, acts: &mut Vec<Action>) {
    f.error = None;
    match did {
        rows::Did::Remove(person) => (f.confirming, f.confirming_since) = (Some(person), None),
        rows::Did::Moderator(person, on) => {
            f.changed = true;
            acts.push(Action::Run("talk.setModerator", json!({"chat": f.chat, "person": person, "on": on})));
        }
    }
}

/// "Remove … from …?", with who it is as the list draws them.
fn question(ui: &mut Ui, f: &mut MembersForm, who: &TalkMember, m: &TalkMembers, t: &Tokens, acts: &mut Vec<Action>) {
    let now = ui.input(|i| i.time);
    let since = *f.confirming_since.get_or_insert(now);
    title(ui, t, &tf!("Remove {name} from “{chat}”?", name = said_name(who), chat = widgets::shorten(&f.name, SAID)));
    rows::alone(ui, m, who, t);
    let after = if who.is_group() {
        tl!("The people who are here only through this group leave with it.")
    } else {
        tl!("They will no longer see its messages.")
    };
    note(ui, after, t.text);
    let (yes, no) = danger_buttons(ui, t, "Remove", true);
    if yes && now - since >= TOO_SOON {
        (f.confirming, f.changed) = (None, true);
        acts.push(Action::Run("talk.removePerson", json!({"chat": f.chat, "person": who.attendee})));
    } else if no {
        f.confirming = None;
    }
}

/// A line of the window, as long as it needs.
fn note(ui: &mut Ui, text: &str, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text).size(12.5).color(color)).wrap());
}

/// Something waited for.
fn busy(ui: &mut Ui, text: &str, t: &Tokens) {
    ui.horizontal(|ui| {
        ui.add(egui::Spinner::new().size(14.0));
        ui.label(RichText::new(text).size(12.5).color(t.dim));
    });
}
