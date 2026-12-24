// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is written in a space: a message sent, one of the user's own edited or deleted, what wasn't sent
//! sent again or let go. Each is handed to the worker as a job under a local id made here, and shown at
//! once; the worker's outbox, once it lists it, is what is shown.
//!
//! * A message takes one file: several make as many messages, the words with the last, each an answer to
//!   the same one ([`assumed::reply_parent`]).
//! * What the worker refused at its door (no number, not sent) it doesn't keep: the job is kept here, so
//!   that nothing written is lost and Retry hands the same one over again.
//! * What may be there already isn't let go as if it weren't: handed over and not listed yet, or being
//!   sent.
//! * Webex takes [`assumed::EDITS`] edits of a message. Those made from here are counted, in memory: it
//!   refuses the others itself.
//!
//! What is hostile here: the commands' params (a text, its mentions, paths, ids), checked before
//! anything changes: all of a message's parts go, or none. A mention names a member of the open space by
//! their exact id, so that nobody else is told; one for everyone goes to a group only.

use std::collections::HashSet;

use quatrelle_mime::rich::webex::webex_write;
use quatrelle_mime::{Typed, teams_compose_typed, teams_typed};
use quatrelle_model::pim::teams::{
    ChatKind, ChatText, Mention, MessageKind, OUTBOX_CHAT_MAX, OUTBOX_MAX, OutKind, OutState, Part, Sender, Unsent, one_line,
};
use quatrelle_model::pim::webex::{ATTACH, NewText, assumed};

use super::super::common::chat_change_in;
use super::super::teams::{NOT_A_MEMBER, mention_shapes_ok, parts_ok, shown_part};
use super::super::{TEAMS_ATTACH_AGAIN, TEAMS_LEFT, TEAMS_NOTHING_LEFT, TEAMS_TOO_MANY};
use super::*;

/// The refusals the window says in its own words, beside those of any conversation (`TEAMS_LEFT`…).
pub const WEBEX_TOO_LONG: &str = "This message is too long for Webex";
pub const WEBEX_MAY_BE_THERE: &str = "Not confirmed: it may be in Webex";
pub const WEBEX_TEN_EDITS: &str = "Webex takes at most ten edits of a message";
pub const WEBEX_MODERATORS: &str = "Only moderators write here";
/// Nothing is written there: said by what was asked.
const READ_ONLY: &str = "Webex doesn't let this conversation be written to here";
const NOT_GOING: &str = "that message isn't going out";
/// The most messages whose edits are counted, the oldest forgotten first.
const COUNTED: usize = 1_000;

/// Something handed to the worker that its outbox doesn't list: as it is shown, and what it was asked.
struct Handed {
    shown: Outgoing,
    job: webex::Job,
}

/// What `writing.rs` keeps.
#[derive(Default)]
pub(super) struct Writing {
    /// In the order they were written; within the outbox's caps.
    handed: Vec<Handed>,
    /// The edits made from here, by message: their local ids.
    edits: VecDeque<(String, HashSet<String>)>,
}

impl Writing {
    /// What the outbox doesn't list, as it is shown.
    pub(super) fn handed(&self) -> impl Iterator<Item = &Outgoing> {
        self.handed.iter().map(|h| &h.shown)
    }

    /// `chat` is gone: the changes to its messages mean nothing any more. What was written there stays, for
    /// its writer to be told and to copy ([`WebexChats::adrift`]).
    pub(super) fn forget(&mut self, chat: &str) {
        self.handed.retain(|h| h.shown.chat != chat || h.shown.what == OutKind::Send);
    }

    /// How many the worker hasn't said it has: they are in memory alone.
    fn on_the_way(&self) -> usize {
        self.handed.iter().filter(|h| !not_sent(&h.shown)).count()
    }

    /// How many messages it didn't take: they are in memory alone, and don't go by themselves.
    fn not_taken(&self) -> usize {
        self.handed.iter().filter(|h| not_sent(&h.shown) && h.shown.what == OutKind::Send).count()
    }

    /// Those messages, alone: what is left once the worker ends without the user having said so.
    pub(super) fn taken_by_nobody(&mut self) -> Writing {
        let handed = std::mem::take(&mut self.handed).into_iter().filter(|h| not_sent(&h.shown) && h.shown.what == OutKind::Send);
        Writing { handed: handed.collect(), edits: std::mem::take(&mut self.edits) }
    }

    fn edits_of(&self, message: &str) -> Option<&HashSet<String>> {
        self.edits.iter().find(|(m, _)| m == message).map(|(_, locals)| locals)
    }

    /// Whether one more edit of `message` (`local`, when it was made already) is within what Webex takes.
    fn may_edit(&self, message: &str, local: Option<&str>) -> bool {
        let Some(made) = self.edits_of(message) else { return true };
        made.iter().filter(|l| Some(l.as_str()) != local).count() < usize::try_from(assumed::EDITS).unwrap_or(usize::MAX)
    }

    fn count_edit(&mut self, message: &str, local: &str) {
        match self.edits.iter_mut().find(|(m, _)| m == message) {
            Some((_, locals)) => {
                locals.insert(local.to_string());
            }
            None => {
                if self.edits.len() >= COUNTED {
                    self.edits.pop_front();
                }
                self.edits.push_back((message.to_string(), HashSet::from([local.to_string()])));
            }
        }
    }

    /// The edit `o` wasn't made: Webex didn't count it.
    fn uncount(&mut self, o: &Outgoing) {
        let OutKind::Edit { message, .. } = &o.what else { return };
        if let Some((_, locals)) = self.edits.iter_mut().find(|(m, _)| m == message) {
            locals.remove(&o.local);
        }
    }
}

fn not_sent(o: &Outgoing) -> bool {
    matches!(o.state, OutState::NotSent { .. })
}

/// Whether `o` wasn't sent for sure: one not confirmed may be there.
fn surely_not_sent(o: &Outgoing) -> bool {
    matches!(o.state, OutState::NotSent { reason, .. } if reason != Unsent::Unconfirmed)
}

/// An edit of `message` that wasn't made.
fn edit_not_made(o: &Outgoing, message: &str) -> bool {
    not_sent(o) && matches!(&o.what, OutKind::Edit { message: m, .. } if m == message)
}

/// Something not made in a conversation that isn't on screen, which is said.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NotMade {
    Send,
    /// A message that may have gone: its writer is to look before writing it again.
    Doubt,
    Edit,
    Deletion,
}

fn not_made(o: &Outgoing) -> Option<NotMade> {
    match &o.what {
        OutKind::Send if surely_not_sent(o) => Some(NotMade::Send),
        OutKind::Send => Some(NotMade::Doubt),
        OutKind::Edit { .. } => Some(NotMade::Edit),
        OutKind::Delete { .. } => Some(NotMade::Deletion),
        OutKind::React { .. } | OutKind::Undelete { .. } => None,
    }
}

/// `typed` as it goes, once written within what Webex takes.
pub(super) fn text_of(typed: &Typed) -> Result<NewText, CmdError> {
    let (body, mentions) = teams_compose_typed(typed);
    webex_write(&body, &mentions).map_err(|_| CmdError::Params(WEBEX_TOO_LONG.into()))?;
    Ok(NewText { body, mentions })
}

/// A message to send.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewSend {
    /// The space it goes to.
    pub chat: String,
    pub typed: Typed,
    /// The message it answers, one of the open space's.
    pub reply_to: Option<String>,
    /// The files that go with it: each in a message of its own, the words with the last.
    pub parts: Vec<Part>,
}

impl WebexChats {
    /// What is going out under the id `local`, in any space.
    pub(super) fn going_out(&self, local: &str) -> Option<&Outgoing> {
        self.writing.handed().chain(&self.reading.outbox).find(|o| o.local == local)
    }

    fn going_out_mut(&mut self, local: &str) -> Option<&mut Outgoing> {
        self.writing.handed.iter_mut().map(|h| &mut h.shown).chain(&mut self.reading.outbox).find(|o| o.local == local)
    }

    /// What is shown of what goes out, and how many messages do, made again.
    pub(super) fn outgoing_changed(&mut self) {
        let sends = self.reading.outbox.iter().chain(self.writing.handed()).filter(|o| o.what == OutKind::Send).count();
        self.unsent = u32::try_from(sends).unwrap_or(u32::MAX);
        self.remake_outgoing();
    }

    /// Whether `n` more may go to `chat`: its share, then the whole.
    fn room_for(&self, chat: &str, n: usize) -> bool {
        let all = || self.reading.outbox.iter().chain(self.writing.handed());
        all().filter(|o| o.chat == chat).count().saturating_add(n) <= OUTBOX_CHAT_MAX && all().count().saturating_add(n) <= OUTBOX_MAX
    }

    /// The edits of `message` that weren't made, let go: the ids of those the worker keeps.
    fn drop_edits_not_made(&mut self, message: &str) -> Vec<String> {
        self.writing.handed.retain(|h| !edit_not_made(&h.shown, message));
        let (gone, kept) = std::mem::take(&mut self.reading.outbox).into_iter().partition(|o| edit_not_made(o, message));
        self.reading.outbox = kept;
        let gone: Vec<Outgoing> = gone;
        gone.into_iter().map(|o| o.local).collect()
    }

    /// A space's `chat` as it can be written to: listed, not left, readable; the open one, in which the
    /// user may write.
    fn writable(&self, chat: &str) -> Result<&ChatRow, CmdError> {
        let row = self.row(chat).ok_or_else(|| CmdError::Params("that conversation isn't listed".into()))?;
        if row.left {
            return Err(CmdError::Disabled(TEAMS_LEFT.into()));
        }
        let open = self.open.as_deref() == Some(chat);
        match self.may_write {
            _ if row.unreadable => Err(CmdError::Disabled(READ_ONLY.into())),
            MayWrite::Moderators if open => Err(CmdError::Disabled(WEBEX_MODERATORS.into())),
            MayWrite::ReadOnly | MayWrite::Unreadable if open => Err(CmdError::Disabled(READ_ONLY.into())),
            _ => Ok(row),
        }
    }

    /// `typed`'s mentions, checked: each a name of the text for a member of the open space `row`, by
    /// their exact id, for everyone in a group, or for one of `known` (whom the message edited mentions
    /// already). The members of a space that isn't open aren't known: it takes none.
    pub(super) fn mentions_ok(&self, row: &ChatRow, typed: &Typed, known: &[&str]) -> Result<(), CmdError> {
        mention_shapes_ok(typed)?;
        let open = self.open.as_deref() == Some(row.id.as_str());
        let named = |id: &str| match id {
            assumed::EVERYONE => row.kind != ChatKind::OneOnOne,
            _ => self.members.get(id).is_some_and(|m| m.user_id == id),
        };
        if typed.mentions.iter().all(|(_, id)| known.contains(&id.as_str()) || (open && named(id))) {
            Ok(())
        } else {
            Err(CmdError::Params(NOT_A_MEMBER.into()))
        }
    }

    /// The message an answer to `message`, shown in the open space `chat`, goes under.
    fn parent_of(&self, chat: &str, message: &str) -> Result<String, CmdError> {
        let shown = self.message(message).filter(|_| self.open.as_deref() == Some(chat));
        let answered = shown.filter(|m| m.kind == MessageKind::Message && m.deleted.is_none() && !m.unshowable);
        answered.map(|m| assumed::reply_parent(m).to_string()).ok_or_else(|| CmdError::Disabled("that message can't be answered here".into()))
    }
}

impl Session {
    /// `new` handed to the worker: the local id of each message it makes, in order.
    pub(crate) fn webex_send(&mut self, new: NewSend) -> Result<Vec<String>, CmdError> {
        let NewSend { chat, typed, reply_to, parts } = new;
        let c = &self.webex_chats;
        let row = c.writable(&chat)?;
        c.mentions_ok(row, &typed, &[])?;
        parts_ok(&parts)?;
        if !parts.is_empty() && !ATTACH {
            return Err(CmdError::Disabled("files can't be sent to Webex by this version".into()));
        }
        let text = text_of(&typed)?;
        if text.body.blocks.is_empty() && parts.is_empty() {
            return Err(CmdError::Params("there's nothing to send".into()));
        }
        let reply_to = reply_to.map(|m| c.parent_of(&chat, &m)).transpose()?;
        let messages = parts.len().max(1);
        if !c.room_for(&chat, messages) {
            return Err(CmdError::Disabled(TEAMS_TOO_MANY.into()));
        }
        if c.newer_left_out && c.open.as_deref() == Some(chat.as_str()) {
            // Gone far back: what is sent shows after the newest.
            self.webex_show(Some(chat.clone()));
        }
        let mut files: Vec<Option<Part>> = parts.into_iter().map(Some).collect();
        let last = files.pop().flatten();
        let mut locals = Vec::with_capacity(messages);
        for file in files {
            locals.push(self.webex_send_one(&chat, NewText::default(), reply_to.clone(), file));
        }
        locals.push(self.webex_send_one(&chat, text, reply_to, last));
        self.webex_chats.outgoing_changed();
        Ok(locals)
    }

    fn webex_send_one(&mut self, chat: &str, text: NewText, reply_to: Option<String>, file: Option<Part>) -> String {
        let parts = file.iter().map(shown_part).collect();
        let shown = Outgoing { parts, ..self.webex_going(chat, OutKind::Send, &text) };
        let (chat, local) = (chat.to_string(), shown.local.clone());
        self.webex_hand(shown, webex::Job::Send { chat, local, text, reply_to, file })
    }

    /// Something of `what`'s kind, with `text`, as it is shown before the worker has it, under an id of
    /// its own.
    fn webex_going(&mut self, chat: &str, what: OutKind, text: &NewText) -> Outgoing {
        let n = self.fresh_id();
        let (body, mentions): (ChatText, Vec<Mention>) = (text.body.clone(), text.mentions.clone());
        let local = self.webex_local(n);
        Outgoing {
            seq: 0,
            local,
            chat: chat.into(),
            body,
            mentions,
            what,
            parts: vec![],
            state: OutState::Waiting,
            thread: None,
            title: None,
            page: None,
            refused: Vec::new(),
        }
    }

    /// The id something is known by until Webex gives it one: two runs that write in the same second
    /// count on from different seconds.
    pub(super) fn webex_local(&self, n: u64) -> String {
        format!("webex-{}-{n}", self.clock.now)
    }

    /// `job` handed to the worker, and `shown` until its outbox lists it: its local id.
    fn webex_hand(&mut self, shown: Outgoing, job: webex::Job) -> String {
        let local = shown.local.clone();
        self.webex_chats.writing.handed.push(Handed { shown, job: job.clone() });
        self.push_job(Job::WebexChat { job });
        local
    }

    /// A change of the user's own `message`, handed to the worker in the place of its edits that weren't
    /// made.
    fn webex_change(&mut self, message: &str, shown: Outgoing, job: webex::Job) -> Result<String, CmdError> {
        for local in self.webex_chats.drop_edits_not_made(message) {
            self.push_job(Job::WebexChat { job: webex::Job::Discard { local } });
        }
        let local = self.webex_hand(shown, job);
        self.webex_chats.outgoing_changed();
        Ok(local)
    }

    /// The message `message` of the open space `chat`.
    fn webex_shown(&self, chat: &str, message: &str) -> Result<&ChatMessage, CmdError> {
        let shown = self.webex_chats.message(message).filter(|_| self.webex_chats.open.as_deref() == Some(chat));
        shown.ok_or_else(|| CmdError::Disabled("that message isn't in the open conversation".into()))
    }

    /// The words of the user's own `message` of the open space `chat` are now `typed`: the edit's local
    /// id.
    pub(crate) fn webex_edit_message(&mut self, chat: &str, message: &str, typed: &Typed) -> Result<String, CmdError> {
        let c = &self.webex_chats;
        let m = self.webex_shown(chat, message)?;
        let row = c.writable(chat)?;
        if !self.webex_editable(m) {
            return Err(CmdError::Disabled("only one's own message, without a file, can be edited".into()));
        }
        let going = c.outgoing.iter().filter(|o| matches!(&o.what, OutKind::Edit { message: of, .. } if of == message));
        let known: Vec<&str> = going.flat_map(|o| &o.mentions).chain(&m.mentions).filter_map(|x| x.user_id.as_deref()).collect();
        c.mentions_ok(row, typed, &known)?;
        let text = text_of(typed)?;
        if text.body.blocks.is_empty() {
            return Err(CmdError::Params(TEAMS_NOTHING_LEFT.into()));
        }
        if !c.writing.may_edit(message, None) {
            return Err(CmdError::Disabled(WEBEX_TEN_EDITS.into()));
        }
        if !c.room_for(chat, 1) {
            return Err(CmdError::Disabled(TEAMS_TOO_MANY.into()));
        }
        let (message, created) = (message.to_string(), m.created);
        let shown = self.webex_going(chat, OutKind::Edit { message: message.clone(), created }, &text);
        let local = shown.local.clone();
        self.webex_chats.writing.count_edit(&message, &local);
        let job = webex::Job::Edit { chat: chat.to_string(), local, message: message.clone(), created, text };
        self.webex_change(&message, shown, job)
    }

    /// The user's own `message` of the open space `chat` deleted: the deletion's local id.
    pub(crate) fn webex_delete_message(&mut self, chat: &str, message: &str) -> Result<String, CmdError> {
        let m = self.webex_shown(chat, message)?;
        if self.webex_chats.row(chat).is_some_and(|r| r.left) {
            return Err(CmdError::Disabled(TEAMS_LEFT.into()));
        }
        if !self.webex_deletable(m) {
            return Err(CmdError::Disabled("only one's own message can be deleted, once".into()));
        }
        if !self.webex_chats.room_for(chat, 1) {
            return Err(CmdError::Disabled(TEAMS_TOO_MANY.into()));
        }
        let (message, created) = (message.to_string(), m.created);
        let shown = self.webex_going(chat, OutKind::Delete { message: message.clone(), created }, &NewText::default());
        let job = webex::Job::Delete { chat: chat.to_string(), local: shown.local.clone(), message: message.clone(), created };
        self.webex_change(&message, shown, job)
    }

    /// What wasn't sent, sent again: under the same id, so that the worker, which knows whether it may
    /// have gone, never makes two of it.
    pub(crate) fn webex_retry(&mut self, local: &str) -> Result<(), CmdError> {
        let c = &self.webex_chats;
        let o = c.going_out(local).ok_or_else(|| CmdError::Params(NOT_GOING.into()))?;
        if !not_sent(o) {
            return Err(CmdError::Disabled("only a message that wasn't sent can be sent again".into()));
        }
        // The first message of a conversation has no space yet: it makes it.
        if c.first(local).is_none() && c.row(&o.chat).is_none_or(|r| r.left) {
            return Err(CmdError::Disabled(TEAMS_LEFT.into()));
        }
        let edited = if let OutKind::Edit { message, .. } = &o.what { Some(message.clone()) } else { None };
        if let Some(message) = &edited {
            let mut all = c.reading.outbox.iter().chain(c.writing.handed());
            if all.any(|o| matches!(&o.what, OutKind::Delete { message: m, .. } if m == message)) {
                return Err(CmdError::Disabled("this message is being deleted".into()));
            }
            if !c.writing.may_edit(message, Some(local)) {
                return Err(CmdError::Disabled(WEBEX_TEN_EDITS.into()));
            }
        }
        let kept_here = c.writing.handed.iter().find(|h| h.shown.local == local).map(|h| h.job.clone());
        let job = match kept_here {
            Some(job) => job,
            // Refused at the worker's door before this window knew of it: nobody has its files.
            None if o.seq == 0 => return Err(CmdError::Disabled(if o.parts.is_empty() { NOT_GOING } else { TEAMS_ATTACH_AGAIN }.into())),
            None => webex::Job::Retry { local: local.to_string() },
        };
        if let Some(message) = &edited {
            self.webex_chats.writing.count_edit(message, local);
        }
        if let Some(o) = self.webex_chats.going_out_mut(local) {
            o.state = OutState::Waiting;
        }
        self.webex_chats.outgoing_changed();
        self.push_job(Job::WebexChat { job });
        Ok(())
    }

    /// What wasn't sent, or waits its turn, let go. What may be there already isn't.
    pub(crate) fn webex_discard(&mut self, local: &str) -> Result<(), CmdError> {
        let c = &mut self.webex_chats;
        let o = c.going_out(local).ok_or_else(|| CmdError::Params(NOT_GOING.into()))?;
        let waiting = o.state == OutState::Waiting && o.seq != 0;
        if !not_sent(o) && !waiting {
            return Err(CmdError::Disabled(WEBEX_MAY_BE_THERE.into()));
        }
        let uncounted = (waiting || surely_not_sent(o)).then(|| o.clone());
        if let Some(o) = &uncounted {
            c.writing.uncount(o);
        }
        c.writing.handed.retain(|h| h.shown.local != local);
        c.reading.outbox.retain(|o| o.local != local);
        c.outgoing_changed();
        // One it didn't take too: it holds it to be told, and would say it again.
        self.push_job(Job::WebexChat { job: webex::Job::Discard { local: local.to_string() } });
        Ok(())
    }

    /// How many of the messages, edits and deletions written here Quatrelle would lose by closing now: the
    /// worker, busy, hasn't said it has them; and a conversation that is being begun.
    pub fn webex_on_the_way(&self) -> usize {
        let starting = matches!(self.webex_chats.starting, Some(WebexStarting::Waiting { .. }));
        self.webex_chats.writing.on_the_way().saturating_add(usize::from(starting))
    }

    /// How many messages that weren't sent closing now would lose: the worker didn't take them, and they
    /// are in memory alone. Those it turned away before this window knew of them are too: they have no number.
    pub fn webex_not_taken(&self) -> usize {
        let c = &self.webex_chats;
        let turned_away = c.reading.outbox.iter().filter(|o| o.seq == 0 && not_sent(o) && o.what == OutKind::Send).count();
        c.writing.not_taken().saturating_add(turned_away)
    }

    /// The worker's word on everything going out, in every space (`said`, bounded): it takes the place of
    /// what was handed to it. What is newly not made in a space that isn't on screen is said, once for
    /// each space and kind.
    pub(super) fn webex_outbox_said(&mut self, mut said: Vec<Outgoing>) {
        let c = &mut self.webex_chats;
        let mut new: Vec<(String, String, NotMade)> = Vec::new();
        for o in said.iter().filter(|o| not_sent(o)) {
            if surely_not_sent(o) {
                c.writing.uncount(o);
            }
            // One first heard of so (the outbox of a start before) was said then.
            let news = c.going_out(&o.local).filter(|before| !not_sent(before)).and_then(|_| not_made(o));
            let of = c.first(&o.local).map(|f| if f.name.is_empty() { f.address.clone() } else { f.name.clone() });
            let named = of.or_else(|| c.row(&o.chat).map(|r| one_line(&r.name))).filter(|n| !n.is_empty()).unwrap_or_else(|| "Webex".into());
            new.extend(news.map(|what| (o.chat.clone(), named, what)).filter(|n| !new.contains(n)));
        }
        c.writing.handed.retain_mut(|h| {
            let Some(i) = said.iter().position(|o| o.local == h.shown.local) else { return true };
            let refused = said.get(i).filter(|o| o.seq == 0 && not_sent(o)).map(|o| o.state.clone());
            let Some(state) = refused else { return false };
            h.shown.state = state;
            said.remove(i);
            true
        });
        c.reading.outbox = said;
        c.outgoing_changed();
        for (chat, name, what) in new {
            if self.webex_on_screen(&chat) {
                continue;
            }
            let named = [("chat", name.as_str())];
            match what {
                NotMade::Send => self.notice_with("A message to {chat} wasn't sent", &named, true),
                NotMade::Doubt => self.notice_with("A message to {chat} isn't confirmed: it may be in Webex", &named, true),
                NotMade::Edit => self.notice_with("Your edit in {chat} wasn't made", &named, true),
                NotMade::Deletion => self.notice_with("Your deletion in {chat} wasn't made", &named, true),
            }
        }
    }

    /// Whether `m`, a message of the open space, is the user's own, and not being deleted.
    fn webex_own(&self, m: &ChatMessage) -> bool {
        let me = self.prefs.webex_chat.me.id.as_str();
        let deleting = chat_change_in(&self.webex_chats.outgoing, &m.id).is_some_and(|o| matches!(o.what, OutKind::Delete { .. }));
        let mine = !me.is_empty() && matches!(&m.sender, Sender::User { id, .. } if id == me);
        mine && m.kind == MessageKind::Message && m.deleted.is_none() && !deleting
    }

    /// Whether `m`, a message of the open space, can be edited now: the user's own, without a file, in a
    /// space they can write in, and whose words the box can hold whole.
    pub fn webex_editable(&self, m: &ChatMessage) -> bool {
        let there = self.webex_own(m) && !m.unshowable && m.attachments.is_empty() && self.webex_chats.may_write == MayWrite::Yes;
        there && self.webex_typed(&m.id).is_some()
    }

    /// Whether `m`, a message of the open space, can be deleted now: the user's own.
    pub fn webex_deletable(&self, m: &ChatMessage) -> bool {
        self.webex_own(m)
    }

    /// What the box loads to edit `message`, of the open space: the words of its edit going out when
    /// there is one, else its own; none when it can't hold them whole.
    pub fn webex_typed(&self, message: &str) -> Option<Typed> {
        let c = &self.webex_chats;
        let edit = c.outgoing.iter().rev().find(|o| matches!(&o.what, OutKind::Edit { message: m, .. } if m == message));
        match edit {
            Some(o) => teams_typed(&o.body, &o.mentions),
            None => c.message(message).and_then(|m| teams_typed(&m.body, &m.mentions)),
        }
    }
}
