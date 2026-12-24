// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The box at the foot of a conversation: a draft per chat (in memory, at most [`DRAFTS_MAX`]
//! chats), bold and italic over the text's [`Styles`] as the mail editor keeps them, the emoji
//! picker of the mail editor, and Enter to send (`teams.send`, with the byte ranges of the bold
//! and italic runs, and of the people @mentioned when there are); Shift+Enter makes a new line.
//! "@" offers the chat's people, mentioned by name (`mentions.rs`); ↑ in an empty box edits the
//! user's last message, Esc lets an edit go (`editing.rs`). The paperclip beside the emoji button
//! asks the window for files to attach, a screenshot pasted asks it to add the picture, files are
//! dropped on the conversation or pasted (`dropping.rs`): they go with the message as chips over the
//! box, sent with the text or alone (`attach.rs`), once they were looked at (`looking.rs`). In a Talk room, the clock's button says how it
//! goes, without notifying anyone or later (`sending.rs`), and where voice messages are taken the
//! microphone's is beside it (`voice.rs`). Where the user can't write in a space of Webex's, why is said
//! in the box's place (`closed.rs`).
//! The new conversation's box is one too (`new_chat.rs`, its draft under [`NEW`]): there's no chat
//! yet, so no "@" offer nor ↑, and Enter hands what's written to the pane, which asks for the
//! conversation with it and keeps it until the chat is made ([`Who::send`]); while one is
//! made, the box waits (its `Ui` disabled) and takes no key.
//! Here are what the box holds ([`ChatDraft`]) and how it's put together ([`writing`]: [`Foot`]'s
//! parts, from top to bottom); its text is `text.rs`', what Enter sends `sending.rs`'. The params
//! sent, and read back from a refusal, are `params.rs`'. These keys (`keys.rs`) act where they
//! come among the frame's events, on the text as it stood when they were pressed (what's typed
//! after them in the same frame waits for the next), and are the box's as it stood at the
//! frame's start: the offer's while people are offered (Esc closes it), an edit's while one is
//! under way (Esc lets it go). An Esc the box doesn't take is the window's, as before (the
//! keyboard let go, the search emptied: `app/keys.rs` asks [`takes_escape`]). In Conversations
//! the window's keys never send the mail being written (`app/keys.rs`), so neither does a key
//! pressed in the box.
//!
//! The text is never lost. A message too long for its service (for Teams, its HTML past [`SEND_MAX`] bytes), or
//! with too many waiting already (the command's own caps, checked first), stays in the box, and
//! the box says why. One the engine refuses all the same goes back in it with its styles and
//! mentions, an edit as an edit of its message again ([`refused`]), the caret where it was; why
//! is said under the box in the interface's language: never in the engine's English words.
//!
//! What is hostile here: the text is the user's, sent as text (the writer escapes it, so what
//! looks like markup goes as it was typed); the chat's members' names (Graph's) are put in as
//! mentions on one line only; a message's words are loaded for an edit only as the box holds
//! them. What it costs is bounded: the drafts kept, the ranges sent and read back at the
//! command's caps, a text weighed again only when it changes.
//!
//! [`SEND_MAX`]: quatrelle_engine::model::pim::teams::SEND_MAX

use std::ops::Range;

use egui::{RichText, Ui};
use quatrelle_engine::Session;
use quatrelle_engine::mime::rich::webex::webex_write;
use quatrelle_engine::mime::rich::{self, Style, Styles};
use quatrelle_engine::mime::{Typed, teams_compose_typed, teams_write_mentions};
use quatrelle_engine::model::pim::teams::{ChatKind, MAX_ID, MAX_MENTIONS, OUTBOX_CHAT_MAX, OUTBOX_MAX, is_internal, mentionable};
use quatrelle_engine::model::pim::webex;
use serde_json::{Map, Value, json};

use super::new_chat::{NEW, NEW_TALK, NEW_WEBEX, Who, is_new};
use super::view::{ChatView, LOCAL, Service};
use super::{ConversationsUi, TeamsAct};
use crate::icons::Icon;
use crate::rich_edit::{self, Picker};
use crate::theme::{self, Tokens};
use crate::{Action, widgets};

mod attach;
mod closed;
mod dropping;
mod editing;
mod keys;
pub(crate) mod looking;
mod mentions;
mod params;
mod reply;
mod sending;
#[cfg(test)]
pub(crate) mod slow;
mod text;
pub(crate) mod voice;

pub(crate) use attach::{add_files, add_picture, files_stay, give_back, people_said, unshared};
#[cfg(test)]
pub(crate) use attach::{paste_into, pasted_dir};
pub(crate) use dropping::pasted;

use editing::{Editing, Words};
use keys::{BoxKey, Mode, keys};
pub(crate) use mentions::BoxMention;
use mentions::Offer;
pub(crate) use params::refused;
use params::{Refusal, mention_pairs, mentions_of, pairs, ranges_of, styled};
pub(crate) use reply::{PRIVATE, keyboard_to, prepare};
pub(crate) use sending::Sendings;
use sending::{create, message, send};
use text::{Chars, byte_at, edit, runs, toggle};
pub use voice::SoundAct;
pub(crate) use voice::SoundUi;

/// The most chats whose drafts are kept: past it, the one drawn longest ago goes (an empty one
/// first).
const DRAFTS_MAX: usize = 20;
/// The tallest the box grows; past it, it scrolls.
const TALLEST: f32 = 160.0;
/// What a chat's box holds between frames.
#[derive(Clone, Debug, Default)]
pub(crate) struct ChatDraft {
    pub(crate) text: String,
    /// Its bold and italic, by character.
    pub(crate) styles: Styles,
    /// It would be longer than its service takes ([`too_long`]): Enter does nothing, and the box says so.
    pub(crate) too_long: bool,
    /// The emoji picker's search and tab, once it was opened.
    pub(crate) emoji: Option<Picker>,
    /// The look of what's typed next, set by Ctrl+B or Ctrl+I with nothing selected.
    typing: Option<Style>,
    /// The selection (characters) at the end of the last frame.
    sel: Range<usize>,
    /// Why the last message (or an edit, a Retry, a Delete, ↑) wasn't taken: said under the box
    /// until the text changes.
    said: Option<Refusal>,
    /// When it was last drawn ([`ConversationsUi::drafted`]).
    used: u64,
    /// What came after one of the box's keys in a frame (typed, pasted, another key), for the
    /// next frame: so the key acts on the text as it stood when it was pressed.
    pending: Vec<egui::Event>,
    /// The people @mentioned in the text, by character, in its order (at most [`MAX_MENTIONS`]).
    pub(crate) mentions: Vec<BoxMention>,
    /// The chat's people offered after an "@" typed.
    offer: Option<Offer>,
    /// The user's own message being edited, and what the box held before.
    editing: Option<Editing>,
    /// Where the caret goes at the next frame (the keyboard given to the box): words put in the
    /// box from elsewhere than its keys (an edit begun or let go, a refusal, a member picked).
    caret_to: Option<Range<usize>>,
    /// The edit handed to the engine this frame (its message, and the words the box had loaded),
    /// for a refusal of it to be an edit judged as before; let go at the next frame.
    handed: Option<(String, Typed)>,
    /// The files and pictures going with the message, in the order added (`attach.rs`).
    pub(crate) parts: Vec<attach::BoxPart>,
    /// Those that are still looked at, and the conversation, or the thread of it, that Enter was pressed
    /// for meanwhile: it is done once they are there (`looking.rs`).
    looked: Vec<looking::Lot>,
    entered: Option<(String, Option<String>)>,
    /// What of the files and pictures added wasn't taken, and why: said under the box until the
    /// text or the parts change.
    not_taken: Vec<String>,
    /// When what is written is to be sent, by the server (Talk; seconds since 1970): as it is sent,
    /// without one.
    pub(crate) go: Option<i64>,
    /// The message that what came back from a refusal answered, to be quoted again.
    answered: Option<String>,
    /// Files are kept inside the organisation, and someone of its conversation is outside: it takes none
    /// (`attach.rs`).
    inside: bool,
    /// The service of its conversation (as it was last drawn): what it holds is weighed as that one
    /// counts, and what is said of its files is said of it. None before it is first drawn.
    service: Option<Service>,
    /// A text pasted, then what came after it for the box, while the window looks at the clipboard
    /// (`dropping.rs`); and the next one pasted is the text alone, asked for with Ctrl+Shift+V.
    held: Vec<egui::Event>,
    plain: bool,
    /// The title of the thread that what is written begins (Talk), while one is (`threads/title.rs`).
    pub(crate) title: Option<String>,
    /// That title was drawn: it had the keyboard given to it.
    pub(super) titling: bool,
}

impl ChatDraft {
    /// What the box holds, as `teams.send` and `teams.edit` take it: the text, the byte ranges of
    /// its bold and italic, and of each mention with its member's id.
    fn typed(&self) -> Typed {
        let (bold, italic) = runs(&self.text, &self.styles);
        let mut mentions = Vec::new();
        if !self.mentions.is_empty() {
            let at = Chars::of(&self.text);
            mentions = self.mentions.iter().filter_map(|m| Some((at.byte(m.chars.start)?..at.byte(m.chars.end)?, m.user.clone()))).collect();
        }
        Typed { text: self.text.clone(), bold, italic, mentions }
    }

    /// Whether it is too long for its service, worked out again (after each change).
    fn weigh(&mut self) {
        self.too_long = too_long(self.service, &self.typed());
    }

    /// Whether it was last drawn in a conversation of `service`.
    pub(super) fn is_of(&self, service: Service) -> bool {
        self.service == Some(service)
    }

    /// It is drawn in a conversation of `service`: one that counts otherwise weighs it again.
    fn drawn_in(&mut self, service: Service) {
        if self.service != Some(service) {
            self.service = Some(service);
            self.weigh();
        }
    }

    /// Whether each file going with it is a message of its own in its conversation, a picture pasted
    /// too: what is written goes with them once Enter is pressed, and a picture is one by its name.
    fn files_apart(&self) -> bool {
        match self.service {
            Some(Service::Talk | Service::Webex) => true,
            None | Some(Service::Teams) => false,
        }
    }

    /// `text` put in place of the selection, in the look typing has there; the cursor after it.
    fn insert(&mut self, text: &str) {
        self.styles.fit(&self.text);
        let n = self.text.chars().count();
        let sel = self.sel.start.min(n)..self.sel.end.min(n);
        let (Some(head), Some(tail)) = (self.text.get(..byte_at(&self.text, sel.start)), self.text.get(byte_at(&self.text, sel.end)..)) else {
            return;
        };
        let new = format!("{head}{text}{tail}");
        let style = self.typing.clone().unwrap_or_else(|| rich_edit::typing_style(&self.text, &self.styles, sel.start));
        let at = sel.start + text.chars().count();
        self.styles.edit_at(&self.text, &new, &style, Some(at));
        mentions::follow(&mut self.mentions, &self.text, &new);
        self.text = new;
        self.sel = at..at;
        self.changed();
    }

    /// Whether the user put something in the box: words, files, the title of a thread, or an edit.
    fn written(&self) -> bool {
        !self.text.is_empty() || self.editing.is_some() || !self.parts.is_empty() || !self.looked.is_empty() || self.title.is_some()
    }

    /// `why` said under the box, which keeps what it holds.
    pub(super) fn refuse(&mut self, why: &str) {
        attach::changing(self);
        attach::say(self, why.to_string());
    }

    /// What was said under the box no longer holds.
    pub(super) fn unsay(&mut self) {
        attach::changing(self);
    }

    /// The keyboard goes back to the box, where it was.
    pub(super) fn focus_box(&mut self) {
        attach::back_to_the_box(self);
    }

    /// What's said under the box of the last refusal.
    #[cfg(test)]
    pub(crate) fn said(&self) -> Option<&'static str> {
        self.said.map(Refusal::sentence)
    }

    /// The message being edited in the box.
    #[cfg(test)]
    pub(crate) fn editing(&self) -> Option<&str> {
        self.editing.as_ref().map(|e| e.message.as_str())
    }

    /// What follows a change of the text or of its looks.
    fn changed(&mut self) {
        self.typing = None;
        self.said = None;
        self.entered = None;
        self.not_taken.clear();
        self.weigh();
    }
}

/// Whether `typed` is longer than `service` takes in a message, as that one counts. Teams counts the
/// HTML sent. Talk's box is weighed the same way: its server's own limit, in characters, is the
/// engine's to say. Webex counts the bytes of what is sent. A draft not drawn yet is weighed as Teams'
/// until it is.
fn too_long(service: Option<Service>, typed: &Typed) -> bool {
    match service {
        None | Some(Service::Teams | Service::Talk) => {
            let (body, mentions) = teams_compose_typed(typed);
            teams_write_mentions(&body, &mentions).is_err()
        }
        Some(Service::Webex) => {
            let (body, mentions) = teams_compose_typed(typed);
            webex_write(&body, &mentions).is_err()
        }
    }
}

/// The text box's id, by its draft's key.
fn box_id(key: &str) -> egui::Id {
    egui::Id::unique(("teams-box", key))
}

/// Whether Esc is the open chat's box's: it has the keyboard, and people are offered (Esc closes
/// the offer) or a message is edited (Esc lets the edit go), or the title of a thread being begun has
/// it (Esc lets the thread go). The window's own Esc (emptying the search) waits then.
pub(crate) fn takes_escape(ctx: &egui::Context, c: &ConversationsUi, open: Option<&str>) -> bool {
    let Some(chat) = open else { return false };
    // The conversation's box, or that of the thread beside it.
    [&c.reading, &c.threads.reading].into_iter().map(|r| r.key(chat)).any(|key| {
        let held = |d: &ChatDraft| d.offering() || d.editing.is_some();
        super::threads::title::has_keyboard(ctx, &key) || (ctx.memory(|m| m.has_focus(box_id(&key))) && c.drafts.get(&key).is_some_and(held))
    })
}

/// Whether the box whose draft is `key` has the keyboard and holds something.
pub(crate) fn written_in(ctx: &egui::Context, c: &ConversationsUi, key: &str) -> bool {
    ctx.memory(|m| m.has_focus(box_id(key))) && c.drafts.get(key).is_some_and(|d| !d.text.is_empty() || !d.parts.is_empty())
}

/// The draft of key `chat` (`Reading::key`), made when there is none: past [`DRAFTS_MAX`], the one
/// drawn longest ago goes, an empty one first (one with an edit under way, or files, isn't empty);
/// never the new conversation's (it goes with its pane, perhaps set aside).
pub(crate) fn draft<'a>(c: &'a mut ConversationsUi, chat: &str) -> &'a mut ChatDraft {
    c.drafted = c.drafted.saturating_add(1);
    if !c.drafts.contains_key(chat) && c.drafts.len() >= DRAFTS_MAX {
        let oldest =
            c.drafts.iter().filter(|(k, _)| !is_new(k) && k.as_str() != PRIVATE).min_by_key(|(_, d)| (d.written(), d.used)).map(|(k, _)| k.clone());
        // Its pasted pictures' files go with it.
        if let Some(gone) = oldest.and_then(|k| c.drafts.remove(&k)) {
            attach::all_let_go(&gone);
        }
    }
    let d = c.drafts.entry(chat.to_string()).or_default();
    d.used = c.drafted;
    d
}

/// What the box of a thread of `chat` holds that is no longer there, put in the conversation's own, which
/// says why: the thread's is never drawn again. Not over what is written in that one, nor in with it: it
/// waits until that box is empty.
pub(crate) fn from_threads_left(s: &Session, c: &mut ConversationsUi, chat: &str) {
    if c.drafts.get(chat).is_some_and(ChatDraft::written) {
        return;
    }
    let left = |key: &str| {
        let root = super::threads::root_of(chat, key).and_then(|root| root.parse().ok());
        root.is_some_and(|root| s.talk_chats.thread_left(chat, root))
    };
    let key = c.drafts.iter().filter(|(k, d)| d.written() && left(k)).max_by_key(|(_, d)| d.used).map(|(k, _)| k.clone());
    if let Some(mut d) = key.and_then(|k| c.drafts.remove(&k)) {
        // An Enter that waited was for the thread.
        d.entered = None;
        d.refuse(tl!("This thread is no longer there"));
        c.drafts.insert(chat.to_string(), d);
    }
}

/// `chat`'s draft let go, the files of its pasted pictures with it unless they go out (`sent`).
pub(super) fn drop_draft(c: &mut ConversationsUi, chat: &str, sent: bool) {
    if let Some(d) = c.drafts.remove(chat).filter(|_| !sent) {
        attach::all_let_go(&d);
    }
}

/// The draft kept under `from` put in the box of `to`, its files with it, for the user to send from there; over
/// what is written there already, it isn't: that box keeps its own, and this one goes on waiting where it was.
pub(super) fn hand_on(c: &mut ConversationsUi, from: &str, to: &str) {
    if c.drafts.get(to).is_some_and(ChatDraft::written) {
        return;
    }
    if let Some(mut d) = c.drafts.remove(from) {
        // An Enter that waited was for the new conversation.
        d.entered = None;
        c.drafts.insert(to.to_string(), d);
    }
}

/// The panel at the foot of the pane drawn at `place` (`Reading::place`), where the box is, or a
/// recording in its place.
fn at_foot(place: &str, t: &Tokens) -> egui::Panel {
    let frame = egui::Frame::new().fill(t.surface).inner_margin(egui::Margin { left: 16, right: 16, top: 6, bottom: 10 });
    egui::Panel::bottom(("teams-box", place)).resizable(false).show_separator_line(false).frame(frame)
}

/// The box as a frame draws it: whose it is and what it takes, as each of its parts reads them. From
/// top to bottom, what is over it ([`Foot::over`]), its line ([`Foot::line`]: the text, then its
/// buttons), what is said under it ([`Foot::under`]).
struct Foot<'a> {
    s: &'a Session,
    view: &'a ChatView<'a>,
    t: &'a Tokens,
    chat: &'a str,
    /// The key of its draft, which its text box is named by ([`box_id`]).
    key: &'a str,
    id: egui::Id,
    /// The new conversation's: there's no chat yet.
    new: bool,
    /// The private reply it holds, when it holds one: the message it answers, and whom it's for.
    private: Option<((String, String), String)>,
    /// A Talk room's own, which takes its voice messages; and whether one can be recorded now.
    rooms: bool,
    mic: bool,
    /// The outbox has no room for another message.
    full: bool,
    /// What is sent here notifies no one.
    quiet: bool,
    /// Files can go with what is written here (but not with an edit: [`Foot::takes_files`]).
    files: bool,
    /// Whom outside the organisation a file sent here goes to, as they are said (`attach.rs`).
    outsiders: Option<Vec<String>>,
}

/// What was clicked over the box, to act once the text box has taken the frame's typing.
struct Over {
    /// Whether anyone is notified of what is sent here is to change.
    turned: bool,
    /// Someone offered after the "@": their id and their name.
    picked: Option<(String, String)>,
    /// The edit's Cancel, and the private reply's cross.
    cancelled: bool,
    dropped: bool,
}

/// The box of `chat` (the open one), at the foot of the pane: none for a chat the user left or
/// one Teams won't let be read. The new conversation's ([`NEW`]) while its pane is open.
pub(crate) fn writing(s: &Session, view: &ChatView, c: &mut ConversationsUi, ui: &mut Ui, t: &Tokens, chat: &str, acts: &mut Vec<Action>) {
    let new = is_new(chat);
    // The room's voice messages: one being recorded, or listened to before it goes, takes the
    // box's place, and what the box holds waits as it is.
    let rooms = !new && view.can.rooms && !view.read_only;
    let own = rooms && view.row_of(s, chat).is_some_and(|r| !r.left && !r.unreadable);
    if own && voice::bars::in_place(view, c, ui, t, chat, acts) {
        sending::over_a_recording(c, ui, t, chat);
        return;
    }
    // A private reply being written is what the open room's box holds, under its own key.
    let private = c.reading.private_draft.as_ref().filter(|p| p.origin.0 == chat && !new).map(|p| (p.origin.clone(), p.name.clone()));
    let edit_asked = if new || private.is_some() { None } else { c.reading.edit_asked.take() };
    // Where the user can't write, why, in its place.
    let there = !new && view.row_of(s, chat).is_some_and(|r| !r.left && !r.unreadable);
    if let Some(why) = closed::why(s, view).filter(|_| there) {
        closed::line(ui, t, &c.reading.place, why);
        return;
    }
    // The pane's people and name, for Enter: put back once the box is drawn.
    let mut who = if new { Who::take(c, chat) } else { None };
    if (view.read_only && !new) || (new && who.is_none()) || (!new && view.row_of(s, chat).is_none_or(|r| r.left || r.unreadable)) {
        return;
    }
    // The command's caps, the open chat's share then all of it: past them nothing is taken.
    let all = usize::try_from(view.unsent).unwrap_or(usize::MAX) >= OUTBOX_MAX;
    let full = all || (!new && view.outgoing.len() >= OUTBOX_CHAT_MAX);
    // The quote of a message answered, put back with the box's state.
    let mut reply = reply::take(c, chat, new);
    // So are the voice messages, and how what is sent goes.
    let mut sound = std::mem::take(&mut c.sound);
    let mut sendings = std::mem::take(&mut c.sendings);
    let key = if private.is_some() { PRIVATE.to_string() } else { c.reading.key(chat) };
    let quiet = rooms && private.is_none() && sendings.quiet(chat);
    // A server that would notify of a file all the same is given none, no more than a voice message,
    // while nobody is to be notified.
    let kept_quiet = !quiet || voice::engine::can_silence(s, chat, true);
    let thread = view.thread.as_ref().map(|t| t.root.as_str());
    let mic = rooms && private.is_none() && kept_quiet && voice::offered(s, &sound, chat, thread);
    // The browser has no files, and a room's first message none either (they're shared in a
    // conversation there is).
    let files = view.can.attach && private.is_none() && !cfg!(target_arch = "wasm32");
    let files = files && (!view.can.rooms || (rooms && kept_quiet && voice::engine::can_send_files(s, chat)));
    // Nor has the first message of a space of Webex's: it makes it.
    let files = files && !(new && view.service == Service::Webex);
    let inside = attach::kept_inside(s, view, chat, who.as_ref());
    let with_files = !inside && c.drafts.get(&key).is_some_and(attach::has_files);
    let outsiders = if with_files { attach::outsiders(s, view, chat, who.as_ref()) } else { None };
    let foot = Foot { s, view, t, chat, key: &key, id: box_id(&key), new, private, rooms, mic, full, quiet, files, outsiders };
    let panel = at_foot(&c.reading.place, t);
    let d = draft(c, &key);
    d.handed = None;
    d.drawn_in(view.service);
    attach::keep_inside(d, inside);
    if let Some(message) = d.answered.take()
        && !new
        && view.can.reply
        && reply.is_none()
    {
        reply = Some((chat.to_string(), message));
    }
    dropping::dropped(&foot, ui, d, acts);
    if rooms && sound.at.as_deref() == thread && std::mem::take(&mut sound.to_box) && d.caret_to.is_none() {
        let end = d.text.chars().count();
        d.caret_to = Some(end..end);
    }
    if let Some(message) = edit_asked {
        editing::asked(s, view, d, &message);
    }
    let (mut dropped, mut turn) = (false, false);
    panel.show(ui, |ui| {
        let id = foot.id;
        if let Some(r) = d.caret_to.take() {
            rich_edit::set_caret(ui.ctx(), id, r.start, r.end);
            ui.memory_mut(|m| m.request_focus(id));
            // egui holds the box's keys (Esc among them) only from the frame after the one that
            // gave it the keyboard: that frame is drawn at once, so an Esc right after is the box's.
            ui.ctx().request_repaint();
        }
        let typing = ui.is_enabled() && ui.memory(|m| m.has_focus(id));
        dropping::hold(&foot, ui, d, typing, acts);
        // A box that waits takes no key.
        let key = if typing {
            let mode = Mode::of(s, view, d, new || foot.private.is_some() || !view.can.edit);
            keys(ui, d, id, &mode)
        } else {
            // The keyboard went elsewhere: what was left for the box isn't given to another.
            d.pending.clear();
            None
        };
        let focused = ui.is_enabled() && ui.memory(|m| m.has_focus(id));
        dropping::watch(&foot, ui, d, focused, &mut sendings);
        // A screenshot pasted goes with the message (an edit takes none): the window writes it.
        if focused && foot.takes_pictures(d) {
            for png in ui.input(|i| attach::pasted(&i.events)) {
                acts.push(Action::Teams(TeamsAct::Paste { chat: foot.key.to_string(), png }));
            }
        }
        // The offer and the edit's banner over the box, as the frame found them; what's clicked
        // in them acts once the text box has taken this frame's typing.
        let over = foot.over(ui, d, &mut reply, &sound, focused, acts);
        foot.line(ui, d, &mut sound, &mut turn, focused, acts);
        // An Enter that waited for the files, on what it was pressed for: nothing was typed since.
        let key = key.or_else(|| looking::entered(d));
        // The key acts on the text as it stood when it was pressed: what came before it in the
        // frame was given to the text box just now.
        foot.pressed(ui, d, key, who.as_mut(), &mut reply, acts);
        if let Some((user, name)) = over.picked {
            mentions::pick(d, &user, &name);
        }
        if over.cancelled {
            editing::cancel(d);
        }
        dropped = over.dropped;
        if turn || over.turned {
            sendings.turn(chat);
            ui.ctx().request_repaint();
        }
        foot.offer(ui, d, acts);
        if key.is_some() || !d.pending.is_empty() || d.caret_to.is_some() {
            ui.ctx().request_repaint();
        }
        // Someone picked since: who to write to is no longer asked for.
        if d.said == Some(Refusal::NoOne) && who.as_ref().is_some_and(|n| !n.no_one()) {
            d.said = None;
        }
        foot.under(ui, d, &sound);
    });
    if rooms {
        sound.keyboard_at(thread, ui.memory(|m| m.has_focus(foot.id)));
    }
    let held = foot.private.is_some();
    c.reading.replying = reply;
    c.sound = sound;
    c.sendings = sendings;
    c.reading.private_cancel |= dropped;
    if let (Some(p), Some(d)) = (c.reading.private_draft.as_mut().filter(|_| held), c.drafts.get(PRIVATE)) {
        p.text.clone_from(&d.text);
    }
    if let Some(who) = who {
        who.put_back(c);
    }
}

impl Foot<'_> {
    /// The thread what is written here goes in (its first message's id); none: the conversation.
    fn thread(&self) -> Option<&str> {
        self.view.thread.as_ref().map(|t| t.root.as_str())
    }

    /// Whether the files copied in the system's files are pasted here as files: in a room of Talk's, and
    /// in a space of Webex's.
    fn files_apart(&self) -> bool {
        self.rooms || (!self.new && self.view.service == Service::Webex)
    }

    /// Whether a picture pasted can be added to what is written: an edit takes none.
    fn takes_pictures(&self, d: &ChatDraft) -> bool {
        self.files && d.editing.is_none()
    }

    /// Whether a file can: nor does a conversation with someone outside while files are kept inside.
    fn takes_files(&self, d: &ChatDraft) -> bool {
        self.takes_pictures(d) && !d.inside
    }

    /// Over the box: the quote of the message answered or whom the private reply is for, how what is
    /// written goes when that isn't as usual, the people offered, the edit's banner, the files and
    /// pictures going with the message (set aside with its words while one's own is edited), and the
    /// voice messages and files on their way or not sent.
    fn over(
        &self,
        ui: &mut Ui,
        d: &mut ChatDraft,
        reply: &mut Option<(String, String)>,
        sound: &SoundUi,
        focused: bool,
        acts: &mut Vec<Action>,
    ) -> Over {
        let t = self.t;
        let own = self.rooms && self.private.is_none();
        let mut dropped = false;
        if let Some((_, name)) = &self.private {
            dropped = reply::private_banner(ui, t, name);
        } else {
            match self.view.service {
                Service::Teams | Service::Talk => reply::banner(ui, t, self.view, reply),
                Service::Webex => reply::banner_among(ui, t, self.view, &self.s.webex_chats.members, reply),
            }
        }
        if own && self.view.thread.is_none() && d.editing.is_none() {
            super::threads::title::field(ui, t, d, self.key, reply);
        }
        let turned = own && sending::lines(self, ui, d);
        let picked = if focused { mentions::rows(ui, t, d) } else { None };
        let cancelled = d.editing.is_some() && editing::banner(ui, t);
        if d.editing.is_none() {
            attach::chips(ui, t, d);
            attach::goes_outside(ui, t, self.outsiders.as_deref());
            looking::line(ui, t, d);
        }
        if own {
            voice::bars::waiting(ui, t, sound, self.chat, self.thread(), acts);
            sending::going(self, ui);
        }
        Over { turned, picked, cancelled, dropped }
    }

    /// The box itself: its text, and its buttons at the end of it (an emoji, how it goes, which is to
    /// `turn` when that is clicked, the files, the microphone).
    fn line(&self, ui: &mut Ui, d: &mut ChatDraft, sound: &mut SoundUi, turn: &mut bool, focused: bool, acts: &mut Vec<Action>) {
        let (t, chat) = (self.t, self.chat);
        let border = egui::Frame::new()
            .fill(if t.dark { t.surface } else { egui::Color32::WHITE })
            .stroke(egui::Stroke::new(1.0, if focused { t.accent } else { t.border }))
            .corner_radius(6)
            .inner_margin(egui::Margin::symmetric(10, 6));
        border.show(ui, |ui| {
            ui.horizontal_top(|ui| {
                let clip = attach::has_clip(self, d);
                // Neither a voice message nor a poll begins a thread: they would go in the conversation.
                let mic = self.mic && d.editing.is_none() && d.title.is_none();
                let clock = self.rooms && self.private.is_none() && d.editing.is_none() && sending::has_clock(self.s, chat);
                // Each button and the gap before it.
                let buttons = 1 + usize::from(clock) + usize::from(clip) + usize::from(mic);
                let room = (ui.available_width() - buttons as f32 * (28.0 + ui.spacing().item_spacing.x)).max(80.0);
                egui::ScrollArea::vertical()
                    .id_salt(("teams-box-scroll", self.key))
                    .max_height(TALLEST)
                    .max_width(room)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let before = sound.refused.is_some().then(|| d.text.clone());
                        // Of the two boxes of a conversation and its thread, which is which.
                        let hint = if self.view.thread.is_some() { tl!("Reply in the thread") } else { tl!("Write a message") };
                        edit(ui, t, d, self.id, hint);
                        if before.is_some_and(|b| b != d.text) && sound.at.as_deref() == self.thread() {
                            sound.refused = None;
                        }
                    });
                emoji(ui, t, d, self.id, &self.s.prefs.recent_emoji, acts);
                if clock {
                    sending::clock(self, ui, d, turn);
                }
                if clip {
                    attach::clip(self, ui, d, acts);
                }
                if mic {
                    voice::bars::button(ui, t, chat, self.thread(), acts);
                }
            });
        });
    }

    /// What `key`, one of the box's own, does; Enter first: the new conversation asked for, or the
    /// private reply, the edit or the message sent.
    fn pressed(
        &self,
        ui: &Ui,
        d: &mut ChatDraft,
        key: Option<BoxKey>,
        who: Option<&mut Who>,
        reply: &mut Option<(String, String)>,
        acts: &mut Vec<Action>,
    ) {
        let (chat, full) = (self.chat, self.full);
        match key {
            // What goes with it isn't all there: done once it is.
            Some(BoxKey::Send) if !d.looked.is_empty() && self.private.is_none() && d.editing.is_none() => {
                d.entered = Some((chat.to_string(), self.thread().map(str::to_string)));
            }
            Some(BoxKey::Send) if self.new => create(d, who, full, acts),
            Some(BoxKey::Send) if self.private.is_some() => reply::send_private(self.s, d, self.private.as_ref().map(|(o, _)| o), acts),
            Some(BoxKey::Send) if d.editing.is_some() => editing::send_edit(d, self.view, chat, full, acts),
            Some(BoxKey::Send) => send(self, ui, d, reply, acts),
            // Where the words alone are taken, no bold or italic is offered.
            Some(BoxKey::Bold | BoxKey::Italic) if !self.view.can.rich => {}
            Some(BoxKey::Bold) => toggle(d, |s| s.bold, |s, on| s.bold = on),
            Some(BoxKey::Italic) => toggle(d, |s| s.italic, |s, on| s.italic = on),
            Some(BoxKey::Pick) => mentions::pick_chosen(d),
            Some(BoxKey::Previous) => mentions::choose(d, true),
            Some(BoxKey::Next) => mentions::choose(d, false),
            Some(BoxKey::Close) => mentions::close(d),
            Some(BoxKey::Cancel) => editing::cancel(d),
            Some(BoxKey::EditLast) => editing::edit_last(self.s, self.view, d),
            Some(BoxKey::LetGo) => ui.memory_mut(|m| m.surrender_focus(self.id)),
            None => {}
        }
    }

    /// The people offered after an "@", as the text stands once the frame's keys are taken, and the
    /// keys egui leaves to the box from the next frame on.
    fn offer(&self, ui: &Ui, d: &mut ChatDraft, acts: &mut Vec<Action>) {
        let (s, id) = (self.s, self.id);
        let focused = ui.memory(|m| m.has_focus(id));
        if !self.new && self.private.is_none() && self.view.can.mention {
            match self.view.service {
                Service::Talk => mentions::refresh_talk(ui.ctx(), d, s, focused, acts),
                Service::Teams => {
                    let (me, tenant) = (&s.prefs.teams.object_id, &s.prefs.teams.tenant_id);
                    mentions::refresh(d, s.teams.members(), |m| mentionable(m, tenant), |m| !is_internal(m, tenant), me, None, focused);
                }
                Service::Webex => {
                    let (me, members) = (&s.prefs.webex_chat.me, &s.webex_chats.members);
                    // With one other person, there is no one to call for.
                    let group = self.view.row_of(s, self.chat).is_some_and(|r| r.kind != ChatKind::OneOnOne);
                    let everyone = Some((webex::assumed::EVERYONE, tl!("Everyone")));
                    // The user is left out here, by their exact id: two of Webex's may differ by their capitals.
                    mentions::refresh(d, members, |m| m.user_id != me.id, |m| !webex::is_internal(m, &me.org), "", everyone, focused && group);
                }
            }
        }
        // While people are offered or a message is edited, Tab and Esc are the box's (picking,
        // closing the offer, letting the edit go), not egui's (moving the keyboard, dropping it).
        let (offering, held) = (d.offering(), d.offering() || d.editing.is_some());
        let filter = egui::EventFilter { tab: offering, horizontal_arrows: true, vertical_arrows: true, escape: held };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
    }

    /// What is said under the box: why what it holds can't go or wasn't taken, then what of the
    /// files wasn't (a sentence said already isn't said twice), then why there's no microphone.
    fn under(&self, ui: &mut Ui, d: &ChatDraft, sound: &SoundUi) {
        let said = if d.too_long {
            Some(match self.view.service {
                Service::Talk => tl!("This message is too long for Talk"),
                Service::Teams => tl!("This message is too long for Teams"),
                Service::Webex => tl!("This message is too long for Webex"),
            })
        } else if self.full {
            Some(tl!("Too many messages are waiting"))
        } else {
            d.said.map(Refusal::sentence)
        };
        let mut lines: Vec<&str> = said.into_iter().chain(d.not_taken.iter().map(String::as_str).filter(|l| Some(*l) != said)).collect();
        lines.extend(sound.refused.as_deref().filter(|_| self.mic && sound.at.as_deref() == self.thread()));
        if !lines.is_empty() {
            ui.add_space(4.0);
        }
        for line in lines {
            ui.label(RichText::new(line).size(12.5).color(self.t.danger));
        }
    }
}

/// The emoji button and its picker (the mail editor's): the emoji chosen goes in at the cursor,
/// and the box gets the keyboard back.
fn emoji(ui: &mut Ui, t: &Tokens, d: &mut ChatDraft, id: egui::Id, recent: &[String], acts: &mut Vec<Action>) {
    let r = widgets::bar_icon_button(ui, Icon::Emoji, "Emoji", t);
    let mut chosen = None;
    egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        chosen = rich_edit::picker(ui, t, recent, d.emoji.get_or_insert_with(Picker::default));
    });
    if let Some(e) = chosen {
        d.insert(&e);
        rich_edit::set_caret(ui.ctx(), id, d.sel.start, d.sel.end);
        ui.memory_mut(|m| m.request_focus(id));
        acts.push(Action::Run("emoji.used", json!({ "emoji": e })));
    }
}

#[cfg(test)]
mod tests {
    use quatrelle_engine::model::pim::teams::SEND_MAX;

    use super::*;

    /// A draft of `text`, all of it bold when `bold`, as it is once drawn in a conversation of `service`.
    fn drafted(service: Option<Service>, text: &str, bold: bool) -> ChatDraft {
        let mut d = ChatDraft::default();
        d.insert(text);
        if bold {
            d.styles = styled(text, std::slice::from_ref(&(0..text.len())), &[]);
            d.changed();
        }
        if let Some(service) = service {
            d.drawn_in(service);
        }
        d
    }

    /// Teams' and Talk's boxes hold as much as before: the HTML Teams is sent, whichever the service, and
    /// a draft put back in a box not drawn yet weighs the same once it is.
    #[test]
    fn a_draft_weighs_as_its_service_counts() {
        for (text, bold) in [("", false), ("Shall we meet at ten?", false), ("Shall we meet at ten?", true)] {
            for service in [None, Some(Service::Teams), Some(Service::Talk)] {
                assert!(!drafted(service, text, bold).too_long, "{service:?}: {text:?}");
            }
        }
        // The longest text whose HTML goes: the paragraph's marks around it, and the bold's.
        let longest = (0..=64).map(|marks| "a".repeat(SEND_MAX - marks)).find(|t| !drafted(None, t, false).too_long).expect("one that goes");
        let escaped = "&".repeat(SEND_MAX / 4);
        for service in [None, Some(Service::Teams), Some(Service::Talk)] {
            assert!(!drafted(service, &longest, false).too_long, "{service:?}");
            assert!(drafted(service, &longest, true).too_long, "{service:?}: the bold's marks are counted");
            assert!(drafted(service, &format!("{longest}a"), false).too_long, "{service:?}");
            assert!(drafted(service, &escaped, false).too_long, "{service:?}: as it is written, not as it is typed");
        }
    }
}
