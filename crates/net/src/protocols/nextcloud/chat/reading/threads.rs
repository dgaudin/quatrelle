// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The threads of the rooms, for a server that has them and a window that shows them
//! ([`Job::Start`]'s `threads`: nothing of what follows is done, nor asked, without it): those of a
//! room, told before its messages and kept in the copy (`store/threads.rs`); the one open, its
//! messages shown and never kept (they would leave a hole between the copy's pages,
//! `threads/opened.rs`); those the user follows, in every room.
//!
//! * A thread is known once the server says it is one: in a list, or by a message's sure mark. The
//!   replies of a known thread aren't told as the room's messages ([`Worker::listed_of_room`]); all
//!   the others are. News and changes carry everything: the engine sorts them.
//! * A room's threads are read as it opens (a minute apart at least), and when something says one was
//!   begun or renamed: once every [`THREADS_BETWEEN`] seconds at most, whatever comes. In between, the
//!   messages that come keep them up to date.
//! * How far the user has seen a thread is known here alone. One met for the first time is seen as far
//!   as the room is read; answering in one is having seen it.
//! * The threads followed are read at the start, then as often as the whole list of rooms.
//! * A copy written before the messages said their threads is read again once, as its room is open
//!   ([`RoomRecord::threaded`](super::super::store::RoomRecord)).
//!
//! What is hostile here: the lists and the messages are the server's, read within the bounds of the
//! model. A message leaves the conversation's list only for a thread that is known, and one that is
//! gone (404) is that thread's trouble: its room stays, and its copy.
//!
//! [`Job::Start`]: quatrelle_model::pim::talk::Job::Start

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::Duration;

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::{
    Event, FOLLOWED_MAX, FOLLOWED_PAGE, NOT_YET, THREAD_OFFLINE, THREADS_ASKED, THREADS_BETWEEN, THREADS_KEPT, THREADS_OPENED, is_over,
};
use quatrelle_model::pim::teams::{ChatMessage, MessageKind, Sender, THREAD_NAME, ThreadMark, ThreadSummary, listed_threads, short_line};

use super::super::store::{PAGE, ThreadKept, id_of};
use super::super::worker::{Worker, kind, short, token_of};
use super::super::{Ask, Page, ThreadSaid};
use older::Search;
use opened::Opened;

mod older;
mod opened;

/// The most rooms whose threads are read in a turn.
const A_TURN: usize = 4;

/// What the worker holds of the threads, in memory only but for `rooms`.
#[derive(Default)]
pub(in super::super) struct Threads {
    /// They are kept apart from the rooms' messages.
    pub(in super::super) apart: bool,
    /// Those known, by room: as the copy has them.
    pub(super) rooms: BTreeMap<String, Vec<ThreadKept>>,
    /// When each room's were last asked for.
    asked: BTreeMap<String, Duration>,
    /// The rooms whose threads are to be read, and the soonest they are.
    pub(super) due: BTreeMap<String, Duration>,
    /// The rooms where something was said of a thread while they weren't kept apart.
    missed: BTreeSet<String>,
    /// The one on screen.
    open: Option<Opened>,
    /// When those followed were last asked for, and what was told of them.
    followed_at: Option<Duration>,
    followed: Option<(Vec<(String, ThreadSummary)>, bool)>,
    /// The search for an earlier message that a list shows (`threads/older.rs`).
    search: Option<Search>,
}

/// The thread `root` of `threads`.
fn find<'a>(threads: &'a mut [ThreadKept], root: &str) -> Option<&'a mut ThreadKept> {
    threads.iter_mut().find(|k| k.summary.root == root)
}

/// At most [`THREADS_KEPT`] of them, those followed or new going last; the most recently active first.
fn within(threads: &mut Vec<ThreadKept>) {
    let order: HashMap<String, usize> =
        listed_threads(threads.iter().map(ThreadKept::told).collect(), THREADS_KEPT).into_iter().enumerate().map(|(i, t)| (t.root, i)).collect();
    threads.retain(|k| order.contains_key(&k.summary.root));
    threads.sort_by_key(|k| order.get(&k.summary.root).copied().unwrap_or(usize::MAX));
}

fn is_user(sender: &Sender, me: &str) -> bool {
    matches!(sender, Sender::User { id, .. } if !me.is_empty() && id.eq_ignore_ascii_case(me))
}

/// A thread's last reply is `m`.
fn ends_with(k: &mut ThreadKept, m: &ChatMessage, me: &str) {
    k.last = id_of(m);
    k.expires = m.expires;
    k.summary.last_at = k.summary.last_at.max(m.created);
    k.summary.last_from = m.sender.clone();
    k.summary.last_line = short_line(&m.plain_or_files(), THREAD_NAME);
    if is_user(&m.sender, me) {
        k.seen = k.seen.max(k.last);
    }
}

/// `said` put among `threads`, `followed` when that is known; one met for the first time is seen up to
/// `read`. The server may not say which its last reply is: the one known stays, or what is new in the
/// thread wouldn't be any more.
fn put(threads: &mut Vec<ThreadKept>, said: &ThreadSaid, me: &str, read: i64, followed: Option<bool>) {
    let at = threads.iter().position(|k| k.summary.root == said.summary.root).unwrap_or_else(|| {
        threads.push(ThreadKept { seen: read, ..ThreadKept::default() });
        threads.len() - 1
    });
    let Some(k) = threads.get_mut(at) else { return };
    let own = said.first.as_ref().map_or(k.summary.own, |m| is_user(&m.sender, me));
    k.summary = ThreadSummary { own, followed: followed.unwrap_or(k.summary.followed), ..said.summary.clone() };
    let unsaid = said.last_id == 0 && said.summary.replies > 0;
    (k.last, k.expires) = (if unsaid { k.last } else { said.last_id }, None);
    if let Some(m) = &said.last {
        ends_with(k, m, me);
    }
}

/// The first message of `said`, marked as the first of its thread whatever the server wrote on it.
fn first_of(said: &ThreadSaid) -> Option<ChatMessage> {
    let thread = ThreadMark { root: said.summary.root.clone(), title: said.summary.title.clone(), replies: Some(said.summary.replies) };
    said.first.clone().map(|m| ChatMessage { thread: Some(thread), ..m })
}

impl Worker {
    /// The threads are kept apart from now on (`on`), or no longer: [`Job::Start`] says it each time.
    /// What the copy knows of them stays when they no longer are: a server that says so for a while
    /// doesn't make the user see again what they have seen.
    ///
    /// [`Job::Start`]: quatrelle_model::pim::talk::Job::Start
    pub(in super::super) fn threads_apart(&mut self, on: bool) {
        if self.threads.apart == on {
            return;
        }
        if !on {
            self.threads = Threads::default();
            return;
        }
        let now = self.now();
        let missed = std::mem::take(&mut self.threads.missed);
        let due = missed.into_iter().map(|token| (token, now)).collect();
        self.threads = Threads { apart: true, rooms: self.copy.threads(), due, ..Threads::default() };
        if let Some(token) = self.open.as_ref().map(|o| o.token.clone()) {
            self.threads_opened(&token);
        }
    }

    /// Room `token` was just opened: its threads are told, before its messages, as the copy has them,
    /// then read at the turn that follows when they weren't lately.
    pub(in super::super) fn threads_opened(&mut self, token: &str) {
        if !self.threads.apart {
            return;
        }
        self.tell_threads(token);
        let now = self.now();
        let lately = self.threads.asked.get(token).is_some_and(|at| now < at.saturating_add(Duration::from_secs(THREADS_OPENED)));
        if !lately && self.rooms.contains_key(token) {
            self.threads.due.insert(token.to_string(), now);
        }
    }

    /// The threads known of room `token`, told; nothing for a room that isn't there.
    fn tell_threads(&self, token: &str) {
        let Some(up_to) = self.rooms.get(token).map(|r| r.newest) else { return };
        let threads = self.threads.rooms.get(token).map(|all| all.iter().map(ThreadKept::told).collect()).unwrap_or_default();
        self.emit(Event::Threads { account: self.account.clone(), room: token.to_string(), threads, up_to });
    }

    /// The threads of room `token` changed by `change`, and kept; whether they are others now.
    fn change_threads(&mut self, token: &str, change: impl FnOnce(&mut Vec<ThreadKept>)) -> bool {
        if !self.rooms.contains_key(token) {
            return false;
        }
        let mut now = self.threads.rooms.get(token).cloned().unwrap_or_default();
        change(&mut now);
        within(&mut now);
        if self.threads.rooms.get(token).map_or(now.is_empty(), |before| *before == now) {
            return false;
        }
        if let Err(e) = self.copy.put_threads(token, &now) {
            log::warn!("{}: talk: the copy couldn't be written: {}", self.account, short(&e));
        }
        if now.is_empty() {
            self.threads.rooms.remove(token);
        } else {
            self.threads.rooms.insert(token.to_string(), now);
        }
        true
    }

    /// What `messages` of room `token` the conversation's list shows: not the replies of the threads
    /// known, nor the lines that only say a thread changed.
    pub(in super::super) fn listed_of_room(&self, token: &str, mut messages: Vec<ChatMessage>) -> Vec<ChatMessage> {
        if !self.threads.apart {
            return messages;
        }
        let known: HashSet<&str> = self.threads.rooms.get(token).into_iter().flatten().map(|k| k.summary.root.as_str()).collect();
        let lines = self.rooms.get(token).map(|r| r.thread_lines.as_slice()).unwrap_or_default();
        messages.retain(|m| m.in_thread(|root| known.contains(root)).is_none() && lines.binary_search(&id_of(m)).is_err());
        messages
    }

    /// The page of room `token` without the system messages that only say a thread was begun or
    /// renamed: its threads are then read again ([`Worker::threads_moved`]). As it came when threads
    /// aren't kept apart: those messages are lines like any other, noted for when they are.
    pub(in super::super) fn without_thread_lines(&mut self, token: &str, page: &mut Page) {
        if page.threads_moved.is_empty() {
            return;
        }
        if !self.threads.apart {
            if let Some(rec) = self.rooms.get_mut(token) {
                rec.note_thread_lines(&page.threads_moved);
                self.threads.missed.insert(token.to_string());
            }
            return;
        }
        page.messages.retain(|m| !page.threads_moved.contains(&id_of(m)));
        self.threads_moved(token);
    }

    /// Something said that a thread of room `token` was begun or renamed: they are read again, once
    /// every [`THREADS_BETWEEN`] seconds at most.
    pub(in super::super) fn threads_moved(&mut self, token: &str) {
        if !self.threads.apart {
            return;
        }
        let now = self.now();
        let soonest = self.threads.asked.get(token).map_or(now, |at| now.max(at.saturating_add(Duration::from_secs(THREADS_BETWEEN))));
        self.threads.due.entry(token.to_string()).or_insert(soonest);
    }

    /// Whether `root` is a thread known of room `token`.
    pub(in super::super) fn knows_thread(&self, token: &str, root: i64) -> bool {
        self.threads.rooms.get(token).is_some_and(|all| all.iter().any(|k| k.summary.root == root.to_string()))
    }

    /// `messages` of room `token`, just read from the server: a thread that one of them says for sure
    /// is known from now on, and told. `new`: they came after what the copy had, so the replies among
    /// them are counted, and what they say of a thread is the latest.
    pub(in super::super) fn threads_heard(&mut self, token: &str, messages: &[ChatMessage], new: bool) {
        if !self.threads.apart || messages.iter().all(|m| m.thread.is_none()) {
            return;
        }
        let me = self.me();
        let read = self.rooms.get(token).map_or(0, |r| r.room.last_read);
        let mut said: BTreeMap<&str, (Option<&str>, Option<u32>)> = BTreeMap::new();
        for mark in messages.iter().filter_map(|m| m.thread.as_ref()).filter(|t| t.sure()) {
            let (title, replies) = said.entry(mark.root.as_str()).or_default();
            *title = mark.title.as_deref().or(*title);
            *replies = mark.replies.max(*replies);
        }
        let (mut met, mut renamed) = (HashSet::new(), false);
        let changed = self.change_threads(token, |threads| {
            for (root, (title, replies)) in &said {
                if let Some(k) = find(threads, root) {
                    if new {
                        renamed |= title.is_some_and(|t| k.summary.title.as_deref() != Some(t));
                        k.summary.title = title.map(str::to_string).or(k.summary.title.take());
                        k.summary.replies = replies.unwrap_or(k.summary.replies);
                    }
                } else {
                    let summary = ThreadSummary {
                        root: root.to_string(),
                        title: title.map(str::to_string),
                        replies: replies.unwrap_or(0),
                        ..ThreadSummary::default()
                    };
                    threads.push(ThreadKept { summary, seen: read, ..ThreadKept::default() });
                    met.insert(*root);
                }
            }
            let mut in_order: Vec<&ChatMessage> = messages.iter().filter(|m| m.kind != MessageKind::System).collect();
            in_order.sort_by_key(|m| id_of(m));
            for m in in_order {
                let Some(root) = m.thread.as_ref().map(|t| t.root.as_str()) else { continue };
                let Some(k) = find(threads, root) else { continue };
                if m.id == root {
                    k.summary.own = is_user(&m.sender, &me);
                    if k.last == 0 {
                        k.summary.last_at = k.summary.last_at.max(m.created);
                        k.summary.last_from = m.sender.clone();
                    }
                } else if id_of(m) > k.last {
                    if (new || met.contains(root)) && said.get(root).is_none_or(|(_, replies)| replies.is_none()) {
                        k.summary.replies = k.summary.replies.saturating_add(1);
                    }
                    ends_with(k, m, &me);
                }
            }
        });
        // The list says more of a thread than a mark does.
        if new && (renamed || !met.is_empty()) {
            self.threads_moved(token);
        }
        if changed {
            self.tell_threads(token);
        }
    }

    /// `changed` messages of room `token` are said again as they are now: the line of a thread whose
    /// last reply is one of them follows.
    fn threads_changed(&mut self, token: &str, changed: &[ChatMessage]) {
        if !self.threads.apart || !self.threads.rooms.contains_key(token) {
            return;
        }
        let other = self.change_threads(token, |threads| {
            for m in changed {
                if let Some(k) = threads.iter_mut().find(|k| k.last > 0 && k.last == id_of(m)) {
                    k.summary.last_line = if m.deleted.is_some() { String::new() } else { short_line(&m.plain_or_files(), THREAD_NAME) };
                }
            }
        });
        if other {
            self.tell_threads(token);
        }
    }

    /// `changed` messages of room `token` as the open thread is to show them: those it was shown that
    /// the copy doesn't have (`told`: what the copy had to say), and what quotes them there.
    pub(in super::super) fn changed_in_thread(&mut self, token: &str, changed: &[ChatMessage], told: &[ChatMessage]) -> Vec<ChatMessage> {
        self.threads_changed(token, changed);
        self.threads.open.as_mut().filter(|o| o.token == token).map(|o| o.changed(changed, told)).unwrap_or_default()
    }

    // ---- reading them ----

    /// The threads of `room` (a token or a row's id), read again now, and told in any case.
    pub(in super::super) fn threads_job(&mut self, room: &str) {
        let Some(token) = token_of(room).filter(|t| self.threads.apart && self.rooms.contains_key(t)) else { return };
        if self.offline || self.blocked() || !self.read_threads(&token, true) {
            self.tell_threads(&token);
        }
    }

    /// The threads of room `token` asked of the server, and told when they are others than those known
    /// (or `always`); whether they were read.
    fn read_threads(&mut self, token: &str, always: bool) -> bool {
        let now = self.now();
        self.threads.due.remove(token);
        // Before the answer: one that is refused isn't asked for again and again.
        self.threads.asked.insert(token.to_string(), now);
        let list = match self.client() {
            Some(n) => n.talk_threads(token),
            None => {
                self.threads.due.insert(token.to_string(), now);
                return false;
            }
        };
        match list {
            Ok(list) => {
                self.succeeded();
                self.took_threads(token, &list, always);
                true
            }
            Err(e) => {
                log::info!("{}: talk: a conversation's threads couldn't be read: {}", self.account, kind(&e));
                self.trouble_unless_refused(&e);
                if self.blocked() {
                    self.threads.due.insert(token.to_string(), now);
                }
                false
            }
        }
    }

    /// `list` is what the server says of the threads of room `token`. One it leaves out though
    /// something came in it after what came in another it gives is no longer there; an earlier one may
    /// only be past the end of the list. A list that is full, whose order isn't written anywhere, says
    /// nothing of those it leaves out, nor does one that has none: one of them that is gone is found to
    /// be as it is opened.
    fn took_threads(&mut self, token: &str, list: &[ThreadSaid], always: bool) {
        let (me, read) = (self.me(), self.rooms.get(token).map_or(0, |r| r.room.last_read));
        let whole = !list.is_empty() && list.len() < THREADS_ASKED;
        let oldest = list.iter().map(|t| t.summary.last_at).min().unwrap_or(0);
        let given: HashSet<&str> = list.iter().map(|t| t.summary.root.as_str()).collect();
        let before: HashMap<String, Option<String>> =
            self.threads.rooms.get(token).into_iter().flatten().map(|k| (k.summary.root.clone(), k.summary.title.clone())).collect();
        let changed = self.change_threads(token, |threads| {
            threads.retain(|k| !whole || given.contains(k.summary.root.as_str()) || k.summary.last_at <= oldest);
            for said in list {
                put(threads, said, &me, read, None);
            }
        });
        if changed || always {
            self.tell_threads(token);
        }
        // A thread is begun after its first message, which came as any other: it is now what it is.
        let firsts = list.iter().filter(|t| before.get(&t.summary.root) != Some(&t.summary.title)).filter_map(first_of);
        self.firsts_said(token, firsts.collect());
    }

    /// The first messages of threads of room `token`, as the server now says them, in place of the
    /// copy's where they differ.
    fn firsts_said(&mut self, token: &str, firsts: Vec<ChatMessage>) {
        let Some(rec) = self.rooms.get(token).filter(|r| !r.pages.is_empty()) else { return };
        let held = |m: &ChatMessage| self.copy.before(rec, id_of(m).saturating_add(1), 1).pop().filter(|kept| kept.id == m.id);
        let other: Vec<ChatMessage> = firsts.into_iter().filter(|m| held(m).is_some_and(|kept| kept != *m)).collect();
        self.keep_changes(token, &other);
    }

    /// The threads the user follows, read now.
    pub(in super::super) fn followed_job(&mut self) {
        let why = if !self.threads.apart {
            NOT_YET.to_string()
        } else if self.offline || self.blocked() {
            THREAD_OFFLINE.to_string()
        } else {
            match self.read_followed(true) {
                None => return,
                Some(why) => why,
            }
        };
        self.emit(Event::Followed { account: self.account.clone(), threads: Vec::new(), more: false, error: Some(why) });
    }

    /// The threads followed are to be read again at the turn that follows: how one tells of its replies
    /// was just changed.
    pub(in super::super) fn followed_moved(&mut self) {
        self.threads.followed_at = None;
    }

    /// The threads followed asked of the server, page by page while each has something new, and told
    /// when they are others than those told (or `always`); why they couldn't be read.
    fn read_followed(&mut self, always: bool) -> Option<String> {
        self.threads.followed_at = Some(self.now());
        let (mut list, mut seen, mut given, mut more): (Vec<ThreadSaid>, HashSet<(String, String)>, usize, bool) = Default::default();
        loop {
            let Some(n) = self.client() else { return Some(NextcloudError::SignIn.to_string()) };
            let (count, page) = match n.talk_followed(given) {
                Ok(page) => page,
                Err(e) => {
                    log::info!("{}: talk: the threads followed couldn't be read: {}", self.account, kind(&e));
                    self.trouble_unless_refused(&e);
                    let away = matches!(e, NextcloudError::Network(_) | NextcloudError::Busy { .. });
                    return Some(if away { THREAD_OFFLINE.to_string() } else { e.to_string() });
                }
            };
            self.succeeded();
            given = given.saturating_add(count);
            let before = list.len();
            list.extend(page.into_iter().filter(|t| seen.insert((t.token.clone(), t.summary.root.clone()))));
            if count < FOLLOWED_PAGE || list.len() == before {
                break;
            }
            if given >= FOLLOWED_MAX {
                more = true;
                break;
            }
        }
        list.truncate(FOLLOWED_MAX);
        self.took_followed(&list, more, always);
        None
    }

    /// `list` is every thread the user follows, or, when there are `more`, some of them. Those of a
    /// room that isn't listed are left.
    fn took_followed(&mut self, list: &[ThreadSaid], more: bool, always: bool) {
        let me = self.me();
        let mut by_room: BTreeMap<&str, Vec<&ThreadSaid>> = BTreeMap::new();
        for said in list.iter().filter(|t| self.rooms.contains_key(&t.token)) {
            by_room.entry(said.token.as_str()).or_default().push(said);
        }
        let mut rooms: BTreeSet<String> = self.threads.rooms.keys().cloned().collect();
        rooms.extend(by_room.keys().map(|t| t.to_string()));
        for token in rooms {
            let read = self.rooms.get(&token).map_or(0, |r| r.room.last_read);
            let changed = self.change_threads(&token, |threads| {
                if !more {
                    threads.iter_mut().for_each(|k| k.summary.followed = false);
                }
                for said in by_room.get(token.as_str()).into_iter().flatten() {
                    put(threads, said, &me, read, Some(true));
                }
            });
            if changed {
                self.tell_threads(&token);
            }
        }
        let known = |t: &ThreadSaid| self.threads.rooms.get(&t.token)?.iter().find(|k| k.summary.root == t.summary.root).map(ThreadKept::told);
        let mut threads: Vec<(String, ThreadSummary)> = list.iter().filter_map(|t| Some((t.token.clone(), known(t)?))).collect();
        threads.sort_by_key(|(_, t)| std::cmp::Reverse(t.last_at));
        let told = (threads, more);
        if always || self.threads.followed.as_ref() != Some(&told) {
            let (threads, more) = told.clone();
            self.emit(Event::Followed { account: self.account.clone(), threads, more, error: None });
            self.threads.followed = Some(told);
        }
    }

    /// `thread` of `room` seen up to the message `last`: kept in the copy, then the threads told.
    pub(in super::super) fn thread_seen_job(&mut self, room: &str, thread: i64, last: i64) {
        let Some(token) = token_of(room).filter(|_| self.threads.apart) else { return };
        let newest = self.rooms.get(&token).map_or(0, |r| r.newest);
        let changed = self.change_threads(&token, |threads| {
            if let Some(k) = find(threads, &thread.to_string()) {
                // Not past what there is: what comes later wasn't seen.
                k.seen = k.seen.max(last.min(newest.max(k.last)));
            }
        });
        if changed {
            self.tell_threads(&token);
        }
    }

    // ---- their turn ----

    /// What is to be read of the threads by now, read.
    pub(in super::super) fn threads_turn(&mut self) {
        if !self.threads.apart {
            return;
        }
        let now = self.now();
        let (rooms, on_screen) = (&self.rooms, self.open.as_ref().map(|o| o.token.clone()));
        self.threads.due.retain(|token, _| rooms.contains_key(token));
        let mut due: Vec<String> = self.threads.due.iter().filter(|(_, at)| **at <= now).map(|(token, _)| token.clone()).collect();
        due.sort_by_key(|token| on_screen.as_ref() != Some(token));
        self.again |= due.len() > A_TURN;
        for token in due.into_iter().take(A_TURN) {
            self.read_threads(&token, false);
            if self.blocked() {
                return;
            }
        }
        if self.threads.followed_at.is_none_or(|at| now >= at.saturating_add(self.d.timing.full)) {
            self.read_followed(false);
            if self.blocked() {
                return;
            }
        }
        if let Some(token) = self.unthreaded() {
            self.thread_copy(&token);
        }
    }

    /// When that is next due, if it is.
    pub(in super::super) fn threads_due(&self) -> Option<Duration> {
        if !self.threads.apart || self.offline {
            return None;
        }
        if self.unthreaded().is_some() {
            return Some(self.now());
        }
        let followed = self.threads.followed_at.map(|at| at.saturating_add(self.d.timing.full));
        self.threads.due.values().copied().chain(followed).min()
    }

    /// The room open when its copy was written before its messages said their threads, once these are
    /// known and the copy is up to date.
    fn unthreaded(&self) -> Option<String> {
        let open = self.open.as_ref().filter(|o| o.loaded && !o.lobby)?;
        let rec = self.rooms.get(&open.token).filter(|r| !r.threaded)?;
        let asked = self.threads.asked.contains_key(&open.token) && !self.threads.due.contains_key(&open.token);
        asked.then(|| rec.room.token.clone())
    }

    /// The copy of room `token` begun again from its newest page, whose messages say their threads. A
    /// room without threads is left as it is. Nothing is news again for that, and nothing is taken
    /// away before the page is here.
    fn thread_copy(&mut self, token: &str) {
        let Some(rec) = self.rooms.get_mut(token) else { return };
        if rec.pages.is_empty() || !self.threads.rooms.contains_key(token) {
            rec.threaded = true;
            if let Err(e) = self.copy.put_rooms(std::slice::from_ref(rec)) {
                log::warn!("{}: talk: the copy couldn't be written: {}", self.account, short(&e));
            }
            return;
        }
        let newest = rec.newest;
        let Some(n) = self.client() else { return };
        let ask = Ask { limit: u32::try_from(PAGE).unwrap_or(100), ..Ask::default() };
        let mut page = match n.talk_messages(token, &ask) {
            Ok(page) => page,
            Err(NextcloudError::Gone) => return self.gone(token),
            Err(e) => return self.trouble(&e),
        };
        self.succeeded();
        self.without_thread_lines(token, &mut page);
        page.threads_moved.clear();
        // What came since the last look is news, told as such. More than a page of it: the room is
        // caught up first.
        if page.given >= PAGE && page.last_given.is_none_or(|first| first > newest) {
            if let Some(o) = self.open.as_mut() {
                o.loaded = false;
            }
            self.again = true;
            return;
        }
        self.arrived(token, page.clone());
        let Some(rec) = self.rooms.get_mut(token) else { return };
        if let Err(e) = self.copy.restart(rec) {
            log::warn!("{}: talk: the copy couldn't be written: {}", self.account, short(&e));
            rec.threaded = true;
            return;
        }
        let kept = self.keep(token, page);
        let more_before = self.rooms.get(token).is_some_and(|r| r.more_before);
        // In the place of what was told of it, which said no thread.
        self.page_retold(token, kept, more_before);
    }

    /// Room `token` is gone, or its history cleared: its threads went with it.
    pub(in super::super) fn threads_left(&mut self, token: &str) {
        let t = &mut self.threads;
        t.asked.remove(token);
        t.due.remove(token);
        t.missed.remove(token);
        t.open.take_if(|o| o.token == token);
        t.search.take_if(|s| s.is_in(token));
        let had = t.rooms.remove(token).is_some();
        if had && let Err(e) = self.copy.put_threads(token, &[]) {
            log::warn!("{}: talk: the copy couldn't be written: {}", self.account, short(&e));
        }
        if had && self.threads.apart {
            self.tell_threads(token);
        }
    }

    /// What has expired at `unix` (seconds) taken from the threads: the line of a last reply, the
    /// messages held of the open one.
    pub(in super::super) fn threads_expiring(&mut self, unix: i64) {
        if let Some(open) = self.threads.open.as_mut() {
            open.shown.retain(|_, m| !m.expired(unix));
        }
        let over = |all: &[ThreadKept]| all.iter().any(|k| is_over(k.expires, unix));
        let tokens: Vec<String> = self.threads.rooms.iter().filter(|(_, all)| over(all)).map(|(token, _)| token.clone()).collect();
        for token in tokens {
            let changed = self.change_threads(&token, |threads| {
                for k in threads.iter_mut().filter(|k| is_over(k.expires, unix)) {
                    k.expires = None;
                    k.summary.last_line.clear();
                }
            });
            if changed {
                self.tell_threads(&token);
            }
        }
    }
}
