// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The threads of the conversations, as the engine keeps them ([`Threads`]): those its workers know
//! of, the one open beside the conversation ([`OpenThread`], a window of its messages as the
//! conversation has one), those the user follows. A thread opened, gone back in, begun, renamed, and
//! how it tells of its replies are asked here; what came in them is sorted, said to be new and
//! announced in `threads/news.rs`.
//!
//! The threads are kept apart from the conversation only on a server that has them and once every
//! part of them is written ([`Threads::apart`]): until then a server that has threads is as one that
//! hasn't, its replies are messages of the conversation, and no command asks anything of them.
//!
//! What is hostile here: the threads are strangers' and their lists the server's (the worker read them
//! within bounds, they are bounded again); the commands' params: a thread is named by its first
//! message's id, and what is written for one goes nowhere else, so another than the one open is
//! refused. A message is in the open thread, or in the conversation, never lost between the two.

use quatrelle_model::pim::talk::{NOT_YET, THREAD_GONE, THREADS_KEPT, ThreadPage, thread_title, threads_written};
use quatrelle_model::pim::teams::{NotifyLevel, OutKind, ThreadSummary, listed_threads};

use super::super::*;

mod news;

/// What the engine keeps of the threads.
#[derive(Debug)]
pub struct Threads {
    /// They are kept apart from the conversations, on the servers that have them: once all of them is
    /// written ([`threads_written`]). A test of a part of them sets it.
    pub apart: bool,
    /// By conversation (a row id): those its worker said, the most recently active first.
    rooms: HashMap<String, Vec<ThreadSummary>>,
    /// The last message the open conversation has, as its worker said: a thread's reply, or one
    /// that isn't shown, may be it. 0: not said.
    pub(in super::super) up_to: i64,
    /// What each running account's worker was told of [`apart`](Self::apart) as it started.
    told: HashMap<String, bool>,
    /// The change of a thread on its way (its title, how it tells of its replies): the ask, the
    /// conversation, the thread.
    pub going: Option<(u64, String, i64)>,
    /// Why the last one wasn't made, until another is asked: the conversation, the thread, why (one
    /// of the model's sentences, or a refusal's).
    pub refused: Option<(String, i64, String)>,
}

impl Default for Threads {
    fn default() -> Threads {
        Threads { apart: threads_written(), rooms: HashMap::new(), up_to: 0, told: HashMap::new(), going: None, refused: None }
    }
}

impl Threads {
    pub(in super::super) fn forget_account(&mut self, account: &str) {
        let of = |row: &str| talk::split_row_id(row).is_none_or(|(a, _)| a == account);
        self.rooms.retain(|row, _| !of(row));
        self.told.remove(account);
        self.going.take_if(|(_, row, _)| of(row));
        self.refused.take_if(|(row, ..)| of(row));
    }

    pub(in super::super) fn forget_room(&mut self, row: &str) {
        self.rooms.remove(row);
    }

    /// Another conversation is open: what is said of the last one no longer holds.
    pub(in super::super) fn room_opened(&mut self) {
        self.up_to = 0;
        self.refused = None;
    }

    /// Whether the worker of `account` is to be told again, `on` being whether its threads are kept
    /// apart now.
    pub(in super::super) fn changes(&mut self, account: &str, on: bool) -> bool {
        self.told.insert(account.to_string(), on).is_some_and(|told| told != on)
    }
}

/// The thread open beside the conversation.
#[derive(Clone, Debug, Default)]
pub struct OpenThread {
    /// The id of its first message, which names it.
    pub root: i64,
    /// As the worker last said it (its title, how many replies).
    pub summary: ThreadSummary,
    /// Its first message; none until it is said, and once it is no longer there.
    pub head: Option<ChatMessage>,
    /// Its replies, in creation order, at most [`WINDOW_MAX`].
    pub window: VecDeque<ChatMessage>,
    /// There are replies before the window's first.
    pub more_before: bool,
    /// The newest end was dropped, or it was opened at an earlier one.
    pub newer_left_out: bool,
    /// What it shows is being asked for.
    pub loading: bool,
    /// The reply it was opened at (its id), to be shown first.
    pub focus: Option<String>,
    /// Why it isn't all here (one of [`talk::THREAD_SAID`], or a refusal's sentence).
    pub note: Option<String>,
    /// It is drawn in the conversation's place, which isn't seen meanwhile (the window says so).
    pub alone: bool,
    /// The messages going out in it, and the changes going out of those it shows.
    pub outgoing: Vec<Outgoing>,
    /// The page last asked for (its `before`): asked once.
    asked_before: Option<i64>,
    scrolled_back: bool,
}

impl OpenThread {
    /// Replies into its window, as the conversation's take its messages.
    pub(super) fn take(&mut self, token: &str, messages: Vec<ChatMessage>, older: bool) {
        put_in(&mut self.window, &mut self.newer_left_out, self.scrolled_back, token, messages, older);
    }

    /// The page before the window to ask for, unless it was asked already: its `before`.
    fn older_page(&mut self) -> Option<i64> {
        let before: i64 = self.window.front()?.id.parse().ok()?;
        if self.asked_before == Some(before) {
            return None;
        }
        self.asked_before = Some(before);
        self.scrolled_back = true;
        Some(before)
    }
}

/// The threads the user follows, in all the conversations.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TalkFollowed {
    /// The list shows them in place of the conversations.
    pub shown: bool,
    /// Each with its conversation's row id, the most recently active first.
    pub list: Vec<(String, ThreadSummary)>,
    /// Some account has more than are kept.
    pub more: bool,
    /// The accounts whose answer is waited for.
    pub waiting: HashSet<String>,
    /// Why an account's couldn't be read; what it said before stays.
    pub error: Option<String>,
}

impl TalkFollowed {
    pub(in super::super) fn forget_account(&mut self, account: &str) {
        self.waiting.remove(account);
        self.list.retain(|(row, _)| talk::split_row_id(row).is_some_and(|(a, _)| a != account));
    }

    pub(in super::super) fn forget_room(&mut self, row: &str) {
        self.list.retain(|(r, _)| r != row);
    }
}

/// Where something going out is shown.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shown {
    Conversation,
    Thread,
    Both,
    /// In a thread that isn't open.
    Nowhere,
}

impl TalkChats {
    /// Whether the threads of `account` are kept apart from its conversations: its server has them,
    /// and they are written.
    pub fn threads_on(&self, account: &str) -> bool {
        self.threads.apart && self.gestures.get(account).is_some_and(|c| c.threads)
    }

    /// The threads known of conversation `chat` (a row id), the most recently active first.
    pub fn threads_of(&self, chat: &str) -> &[ThreadSummary] {
        self.threads.rooms.get(chat).map(Vec::as_slice).unwrap_or_default()
    }

    /// The thread `root` of conversation `chat`, when it is known here: the one open, one of the
    /// conversation's, or one the user follows.
    pub fn thread_known(&self, chat: &str, root: i64) -> Option<&ThreadSummary> {
        let named = |t: &&ThreadSummary| t.root.parse::<i64>() == Ok(root);
        let open = self.thread.as_ref().filter(|t| self.open.as_deref() == Some(chat) && t.root == root).map(|t| &t.summary);
        let followed = self.followed.list.iter().filter(|(row, _)| row == chat).map(|(_, t)| t);
        open.into_iter().chain(self.threads_of(chat)).chain(followed).find(named)
    }

    /// The message `id` of the open conversation that a window holds: the conversation's, else the
    /// open thread's, its first message among them.
    pub fn held(&self, id: &str) -> Option<&ChatMessage> {
        self.window.iter().chain(self.thread_messages()).find(|m| m.id == id)
    }

    /// The messages of the open thread, its first one first.
    pub(in super::super) fn thread_messages(&self) -> impl Iterator<Item = &ChatMessage> {
        self.thread.iter().flat_map(|t| t.head.iter().chain(&t.window))
    }

    /// The same, to be changed.
    pub(in super::super) fn thread_messages_mut(&mut self) -> impl Iterator<Item = &mut ChatMessage> {
        self.thread.iter_mut().flat_map(|t| t.head.iter_mut().chain(&mut t.window))
    }

    /// Whether message `id` is held by the open thread alone: what answers it goes there.
    pub(in super::super) fn in_thread_alone(&self, id: &str) -> bool {
        self.thread.as_ref().is_some_and(|t| t.window.iter().any(|m| m.id == id)) && !self.window.iter().any(|m| m.id == id)
    }

    /// What goes out from the open conversation and its open thread.
    pub(in super::super::super) fn going_out(&self) -> impl Iterator<Item = &Outgoing> {
        self.outgoing.iter().chain(self.thread.iter().flat_map(|t| &t.outgoing))
    }

    /// The open conversation's messages going out, each to where it is shown: a reply written in a
    /// thread there alone, a change where its message is. Without threads, all of them in the
    /// conversation.
    pub(in super::super) fn share_outgoing(&mut self) {
        let on = self.open.as_deref().and_then(|o| self.account_of(o)).is_some_and(|a| self.threads_on(a));
        if !on {
            if let Some(t) = self.thread.as_mut() {
                t.outgoing.clear();
            }
            return;
        }
        let all = std::mem::take(&mut self.outgoing);
        let shown: Vec<Shown> = all.iter().map(|o| self.shown_in(o, &all)).collect();
        let of = |wanted: Shown| all.iter().zip(&shown).filter(move |(_, s)| **s == wanted || **s == Shown::Both).map(|(o, _)| o.clone());
        let (here, there) = (of(Shown::Conversation).collect(), of(Shown::Thread).collect());
        self.outgoing = here;
        if let Some(t) = self.thread.as_mut() {
            t.outgoing = there;
        }
    }

    /// Where `o`, one of `all`, is shown.
    fn shown_in(&self, o: &Outgoing, all: &[Outgoing]) -> Shown {
        let Some(message) = o.what.message() else {
            return match (&o.thread, &self.thread) {
                (None, _) => Shown::Conversation,
                (Some(root), Some(t)) if *root == t.root.to_string() => Shown::Thread,
                _ => Shown::Nowhere,
            };
        };
        // A change of what hasn't gone yet is shown with it.
        if let Some(sent) = message.strip_prefix(super::LOCAL).and_then(|l| all.iter().find(|x| x.local == l && x.what == OutKind::Send)) {
            return self.shown_in(sent, &[]);
        }
        let here = self.window.iter().any(|m| m.id == message);
        match (here, self.thread_messages().any(|m| m.id == message)) {
            (_, false) => Shown::Conversation,
            (true, true) => Shown::Both,
            (false, true) => Shown::Thread,
        }
    }

    /// What has expired at `now` taken from the open thread; its first message goes, the thread stays.
    pub(in super::super) fn expire_thread(&mut self, now: i64) {
        let Some(t) = self.thread.as_mut() else { return };
        t.head.take_if(|m| m.expired(now));
        t.window.retain(|m| !m.expired(now));
        self.thread_messages_mut().for_each(|m| m.drop_expired_quote(now));
        if let Some(t) = self.thread.as_mut() {
            t.focus.take_if(|f| !t.window.iter().any(|m| m.id == *f));
        }
    }
}

impl Session {
    /// Whether some account's threads are kept apart: those followed then have their place.
    pub fn talk_has_threads(&self) -> bool {
        self.talk_chats.running.keys().any(|a| self.talk_chats.threads_on(a))
    }

    /// Why no command about threads can be run now, for it to say.
    pub(crate) fn talk_threads_unavailable(&self) -> Option<&'static str> {
        let without = || if self.talk_some_can(|c| c.threads) { NOT_YET } else { NOT_THERE };
        self.talk_unavailable().or_else(|| (!self.talk_has_threads()).then(without))
    }

    /// Whether conversation `chat` (a row id) has threads that can be shown.
    pub fn talk_can_threads(&self, chat: &str) -> bool {
        self.talk_threads_refused(chat).is_none()
    }

    /// Why conversation `chat` shows no threads.
    fn talk_threads_refused(&self, chat: &str) -> Option<&'static str> {
        let Ok((account, ..)) = self.talk_aimed(chat) else { return Some("that conversation isn't listed") };
        if !self.talk_caps(&account).is_some_and(|c| c.threads) {
            return Some(NOT_THERE);
        }
        (!self.talk_chats.threads_on(&account)).then_some(NOT_YET)
    }

    /// `place` in the thread the params of a command name: the reply of `thread`, which must be the
    /// one open, or the beginning of the thread `title`, which answers nothing. An answer to a
    /// message the open thread alone shows is in it, named or not.
    pub(crate) fn talk_in_thread(&self, chat: &str, place: talk::Place, thread: Option<i64>, title: Option<&str>) -> Result<talk::Place, CmdError> {
        let answered = place.reply_to.is_some_and(|id| self.talk_chats.in_thread_alone(&id.to_string()));
        if thread.is_none() && title.is_none() && !answered {
            return Ok(place);
        }
        if let Some(why) = self.talk_threads_refused(chat) {
            return Err(CmdError::Disabled(why.into()));
        }
        self.talk_still_open(chat)?;
        if let Some(title) = title {
            if thread.is_some() || place.reply_to.is_some() {
                return Err(CmdError::Params("`title` begins a thread: it goes with neither `thread` nor `replyTo`".into()));
            }
            return Ok(talk::Place { title: Some(thread_title(title).map_err(|why| CmdError::Params(why.into()))?), ..place });
        }
        let open = self.talk_chats.thread.as_ref().map(|t| t.root);
        if open.is_none() || thread.is_some_and(|t| open != Some(t)) {
            return Err(CmdError::Disabled("that thread isn't the one open".into()));
        }
        // What it answers is a message of the thread, or its first.
        if place.reply_to.is_some_and(|id| !self.talk_chats.thread_messages().any(|m| m.id == id.to_string())) {
            return Err(CmdError::Params("`replyTo` names a message of that thread".into()));
        }
        Ok(talk::Place { thread: open, ..place })
    }

    // ---- what the commands ask ----

    /// The threads of `chat` read again; whether they were asked for.
    pub(crate) fn talk_ask_threads(&mut self, chat: &str) -> Result<bool, CmdError> {
        self.talk_still_open(chat)?;
        Err(CmdError::Disabled(self.talk_threads_refused(chat).unwrap_or(NOT_YET).into()))
    }

    /// The threads followed read again, of each account whose server has them, and shown in place of
    /// the conversations, or no longer (`show`); whether they were asked for.
    pub(crate) fn talk_ask_followed(&mut self, _show: Option<bool>) -> Result<bool, CmdError> {
        Err(CmdError::Disabled(self.talk_threads_unavailable().unwrap_or(NOT_YET).into()))
    }

    /// The thread `thread` of the listed conversation `chat` open beside it, at its message `at` when
    /// it is given; the conversation is opened first when it isn't.
    pub(crate) fn talk_open_thread(&mut self, chat: &str, _thread: i64, _at: Option<i64>) -> Result<(), CmdError> {
        self.talk_aimed(chat)?;
        Err(CmdError::Disabled(self.talk_threads_refused(chat).unwrap_or(NOT_YET).into()))
    }

    /// The open thread of `chat` put away.
    pub(crate) fn talk_close_thread(&mut self, chat: &str) -> Result<(), CmdError> {
        self.talk_thread_named(chat, None)?;
        Err(CmdError::Disabled(NOT_YET.into()))
    }

    /// The replies of the open thread `thread` before those shown; whether they were asked for: once
    /// each page.
    pub(crate) fn talk_older_in_thread(&mut self, chat: &str, thread: i64) -> Result<bool, CmdError> {
        self.talk_thread_named(chat, Some(thread))?;
        let (account, room) = self.talk_open_room()?;
        let Some(before) = self.talk_chats.thread.as_mut().and_then(OpenThread::older_page) else { return Ok(false) };
        self.push_job(Job::Talk { job: talk::Job::ThreadOlder { account, room, thread, before } });
        Ok(true)
    }

    /// A thread called `title` begun in `chat` with the message `text` (as Talk writes it; `typed`
    /// what the user wrote): sent as any message is, waiting for the network if it must. Its local id.
    pub(crate) fn talk_start_thread(&mut self, chat: &str, title: &str, _text: &str, _typed: &str) -> Result<String, CmdError> {
        self.talk_still_open(chat)?;
        self.talk_in_thread(chat, talk::Place::default(), None, Some(title))?;
        Err(CmdError::Disabled(NOT_YET.into()))
    }

    /// `thread` of `chat` renamed `title`, for everyone: its author's, or a moderator's, online. The
    /// ask.
    pub(crate) fn talk_rename_thread(&mut self, chat: &str, _thread: i64, title: &str) -> Result<u64, CmdError> {
        self.talk_aimed(chat)?;
        thread_title(title).map_err(|why| CmdError::Params(why.into()))?;
        Err(CmdError::Disabled(self.talk_threads_refused(chat).unwrap_or(NOT_YET).into()))
    }

    /// How `thread` of `chat` tells the user of its replies, online. The ask.
    pub(crate) fn talk_notify_thread(&mut self, chat: &str, _thread: i64, _level: NotifyLevel) -> Result<u64, CmdError> {
        self.talk_aimed(chat)?;
        Err(CmdError::Disabled(self.talk_threads_refused(chat).unwrap_or(NOT_YET).into()))
    }

    /// The thread open in `chat`, which must be `thread` when it is named.
    fn talk_thread_named(&self, chat: &str, thread: Option<i64>) -> Result<&OpenThread, CmdError> {
        self.talk_still_open(chat)?;
        let open = self.talk_chats.thread.as_ref().filter(|t| thread.is_none_or(|n| n == t.root));
        open.ok_or_else(|| CmdError::Disabled("that thread isn't open".into()))
    }

    // ---- what the worker answers ----

    /// [`talk::Event::Threads`]: those of a listed conversation in place of the ones known, and the
    /// last message the open one has.
    pub(in super::super) fn talk_threads_said(&mut self, account: &str, room: &str, threads: Vec<ThreadSummary>, up_to: i64) {
        let row = talk::row_id(account, room);
        let t = &mut self.talk_chats;
        if !t.threads_on(account) || t.room(&row).is_none() {
            return;
        }
        let threads: Vec<ThreadSummary> =
            threads.into_iter().take(THREADS_KEPT.saturating_mul(2)).filter(|x| message_number(&x.root).is_ok()).collect();
        if t.open.as_deref() == Some(row.as_str()) {
            t.threads.up_to = t.threads.up_to.max(up_to);
        }
        let threads = listed_threads(threads, THREADS_KEPT);
        if let Some(open) = t.thread.as_mut().filter(|_| t.open.as_deref() == Some(row.as_str()))
            && let Some(said) = threads.iter().find(|x| x.root == open.root.to_string())
        {
            open.summary.clone_from(said);
        }
        t.threads.rooms.insert(row, threads);
    }

    /// [`talk::Event::Thread`]: what the open thread shows, or the page before it; for another than
    /// the one open, nothing. One that is gone from the server is put away, and the conversation says
    /// so; one that can't be read says why, with what it had.
    pub(in super::super) fn talk_thread_came(&mut self, account: &str, room: &str, thread: i64, page: Result<ThreadPage, String>) {
        let (row, now) = (talk::row_id(account, room), self.talk_chats.server_now(account, self.clock.now));
        let t = &mut self.talk_chats;
        let Some(open) = t.thread.as_mut().filter(|x| t.open.as_deref() == Some(row.as_str()) && x.root == thread) else { return };
        open.loading = false;
        match page {
            Ok(page) => {
                let root = thread.to_string();
                let here = |m: &ChatMessage| m.chat == room && !m.expired(now);
                open.note = None;
                if !page.older {
                    open.window.clear();
                    open.asked_before = None;
                    open.focus = page.at.filter(|at| page.messages.iter().any(|m| m.id == *at));
                    // Past the window's end the newest go, as when the user went back in it.
                    (open.newer_left_out, open.scrolled_back) = (false, page.newer_left);
                    open.head = page.head.filter(|m| m.id == root && here(m));
                }
                if let Some(said) = page.summary.bounded().filter(|s| s.root == root) {
                    open.summary = said;
                }
                open.more_before = page.more_before;
                open.take(room, page.messages.into_iter().filter(|m| m.id != root && here(m)).collect(), page.older);
                open.newer_left_out |= page.newer_left;
            }
            Err(why) if why == THREAD_GONE => {
                t.thread = None;
                t.note = Some(why);
                if let Some(known) = t.threads.rooms.get_mut(&row) {
                    known.retain(|x| x.root != thread.to_string());
                }
                t.followed.list.retain(|(r, x)| *r != row || x.root != thread.to_string());
            }
            Err(why) => open.note = Some(bounded_name(&why)),
        }
        t.remake_outgoing();
    }

    /// [`talk::Event::Followed`]: those of `account` in place of the ones it had said.
    pub(in super::super) fn talk_followed_said(
        &mut self,
        account: &str,
        _threads: Vec<(String, ThreadSummary)>,
        _more: bool,
        _error: Option<String>,
    ) {
        self.talk_chats.followed.waiting.remove(account);
    }

    /// [`talk::Event::ThreadDone`]: how the change waited for went.
    pub(in super::super) fn talk_thread_done(&mut self, account: &str, room: &str, ask: u64, error: Option<String>) {
        let row = talk::row_id(account, room);
        let t = &mut self.talk_chats.threads;
        let Some((_, row, thread)) = t.going.take_if(|(a, r, _)| *a == ask && *r == row) else { return };
        t.refused = error.map(|why| (row, thread, bounded_name(&why)));
    }
}
