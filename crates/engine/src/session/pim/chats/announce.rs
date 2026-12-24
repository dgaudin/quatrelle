// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is announced of the new messages the worker reports ([`teams::Event::News`]): the engine
//! decides, the window shows. Each frame the window says whether it has the focus
//! ([`Session::teams_focus`]) and takes what is due ([`Session::take_teams_announcements`]) into
//! desktop notifications; [`Session::teams_next_announcement`] says when to look again.
//!
//! The rules, in order: the open chat looked at (Conversations shown in a window with the focus)
//! is marked read instead, whatever the settings say; then nothing with notifications off, for a
//! hidden chat or one left out of the list (Graph won't serve it, and those aren't shown), or,
//! when only one-to-one chats and mentions are asked for, for the others; each
//! message once. A chat coming on screen (the window focused again, Conversations shown again,
//! the chat opened) is marked read when it has messages unread, once each time, and its news
//! waiting their turn aren't announced: the user has seen them.
//!
//! One chat's announcements (a thread's, apart from its chat's) are at least [`GROUP_SECS`] apart,
//! its news meanwhile given as one ("N new messages"); in all at most [`SHOWN_PER_SPAN`] go per [`GROUP_SECS`], the rest summed
//! up in one at the start of the next span, among its own.
//!
//! What is hostile here: what the worker says of a message came from Graph (a stranger's name and
//! text): the ids are checked, names and text put on one line and cut again, and the work is
//! bounded whatever comes: [`HELD_MAX`] chats held (past it the oldest go, their news summed up),
//! [`SEEN_MAX`] messages remembered, [`QUEUE_MAX`] announcements waiting for the window.

use std::collections::VecDeque;

use quatrelle_model::pim::talk::place_key;
use quatrelle_model::pim::teams::{NEWS_CHARS, News, first_line, one_line};

use super::*;

/// One chat's announcements are at least this many seconds apart; its news meanwhile wait, and
/// go as one.
const GROUP_SECS: i64 = 5;
/// The most announcements given in all per [`GROUP_SECS`]; the rest go as one summary at the
/// start of the next span, counted among its own.
const SHOWN_PER_SPAN: u32 = 4;
/// The most chats held (news waiting, or announced in the last [`GROUP_SECS`]); past it the one
/// held longest goes, its news waiting summed up.
const HELD_MAX: usize = 1_000;
/// The most messages remembered as taken in; past it the oldest are forgotten.
const SEEN_MAX: usize = 2_000;
/// The most announcements waiting for the window; past it the oldest go.
const QUEUE_MAX: usize = 20;

/// What an announcement tells of: a new message (the default, Teams' always), or what Nextcloud's
/// notifications add for Talk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Announced {
    #[default]
    Message,
    /// A message that answers one of the user's.
    Reply,
    /// A call that rang and wasn't answered.
    MissedCall,
    /// An invitation to a room.
    Invitation,
    /// Someone outside the organisation wants to talk with the user for the first time (Teams): said by
    /// who they are, `text` being their address, never by what they wrote.
    Stranger,
    /// Many things waiting since the program was closed, said as one.
    Waiting { count: u32 },
}

/// A new message to announce, or several (a desktop notification).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TeamsAnnouncement {
    /// The chat it's in; empty for the summary of a burst.
    pub chat: String,
    /// Who sent it, as the chat's members name them, on one line; empty for a summary.
    pub sender: String,
    /// The chat's name; none for a one-to-one chat, or a summary.
    pub chat_name: Option<String>,
    /// The sender isn't proven to be of the user's organisation.
    pub external: bool,
    /// The sender is an application, such as a bot.
    pub app: bool,
    /// The sender is a guest of a Talk conversation (no account on the server): the title says
    /// so, after their name.
    pub guest: bool,
    /// It names the user (of several, one does).
    pub mentioned: bool,
    /// Its first line, at most [`NEWS_CHARS`] characters; empty for a summary.
    pub text: String,
    /// How many new messages it stands for: past 1, "N new messages" (of its chat, or, with
    /// `chats`, of the burst).
    pub count: u32,
    /// How many chats: past 1, the summary of a burst.
    pub chats: u32,
    /// What it tells of; a mention stays a message with `mentioned`.
    pub kind: Announced,
    /// The message (or notification) it stands for, to put a later word of the same on it
    /// ([`Announcer::mark`]) and to open its chat at; empty for a summary.
    pub message: String,
    /// The thread it is in, when it answers in one: its id (its first message's) and its title.
    pub thread: Option<(String, String)>,
}

impl TeamsAnnouncement {
    /// One new message, as the worker told of it, its words bounded again.
    pub(super) fn of(n: News) -> TeamsAnnouncement {
        let (kind, text) = match n.stranger {
            true => (Announced::Stranger, n.address.as_str()),
            false => (Announced::Message, n.text.as_str()),
        };
        TeamsAnnouncement {
            sender: one_line(&n.sender),
            chat_name: n.chat_name.map(|c| one_line(&c)).filter(|c| !c.is_empty()),
            external: n.external,
            app: n.app,
            guest: false,
            mentioned: n.mentions_me && !n.stranger,
            text: first_line(text, NEWS_CHARS),
            count: 1,
            chats: 1,
            kind,
            message: n.message,
            chat: n.chat,
            thread: None,
        }
    }

    /// The name of the place it is announced for, whose others it is grouped with: its thread's, else
    /// its chat's.
    fn place(&self) -> String {
        let thread = self.thread.as_ref().and_then(|(root, _)| root.parse().ok());
        thread.map_or_else(|| self.chat.clone(), |root| place_key(&self.chat, root))
    }

    /// A later message of its chat, given with it: counted, and shown in its place unless this one
    /// names the user and the later one doesn't (a mention isn't lost behind what follows it). A stranger's,
    /// said once, isn't lost behind a colleague's.
    fn join(&mut self, later: TeamsAnnouncement) {
        if self.kind == Announced::Stranger {
            return;
        }
        if later.kind == Announced::Stranger {
            *self = later;
            return;
        }
        let count = self.count.saturating_add(later.count);
        if later.mentioned || !self.mentioned {
            *self = later;
        }
        self.count = count;
    }
}

/// A message taken in: by its id, or by its time for a chat whose messages can't be read (its
/// new last message, known from the list only).
#[derive(Clone, PartialEq, Eq, Hash)]
enum Which {
    Message(String),
    At(i64),
}

/// The messages taken in, by chat: at most [`SEEN_MAX`], the oldest forgotten first.
#[derive(Default)]
pub(super) struct Seen {
    order: VecDeque<(String, Which)>,
    set: HashSet<(String, Which)>,
}

impl Seen {
    /// Whether this message is new (then remembered).
    pub(super) fn insert(&mut self, chat: &str, message: &str, at: i64) -> bool {
        let which = if message.is_empty() { Which::At(at) } else { Which::Message(message.to_string()) };
        let key = (chat.to_string(), which);
        if self.set.contains(&key) {
            return false;
        }
        if self.order.len() >= SEEN_MAX
            && let Some(oldest) = self.order.pop_front()
        {
            self.set.remove(&oldest);
        }
        self.set.insert(key.clone());
        self.order.push_back(key);
        true
    }
}

/// One chat's news held: when it was last announced, and those waiting since.
pub(super) struct Held {
    /// When it was last announced (or summed up), in seconds.
    last: Option<i64>,
    /// Its news waiting, as one announcement, with the order the first came in.
    waiting: Option<(u64, TeamsAnnouncement)>,
    /// The order the chat began to be held in: past [`HELD_MAX`], the oldest go.
    since: u64,
}

impl Held {
    /// When its next announcement may go: now if it wasn't announced lately (or the clock was
    /// put back), else [`GROUP_SECS`] after the last.
    fn turn(&self, now: i64) -> i64 {
        match self.last {
            Some(last) if now >= last => last.saturating_add(GROUP_SECS),
            _ => now,
        }
    }

    fn due(&self, now: i64) -> bool {
        now >= self.turn(now)
    }
}

/// What a span couldn't give, summed up for the start of the next.
struct Summary {
    chats: u32,
    count: u32,
    mentioned: bool,
    /// The first chat's announcement: given as it is when it's the only one.
    first: TeamsAnnouncement,
}

impl Summary {
    fn announcement(self) -> TeamsAnnouncement {
        if self.chats <= 1 {
            return self.first;
        }
        TeamsAnnouncement { mentioned: self.mentioned, count: self.count, chats: self.chats, ..TeamsAnnouncement::default() }
    }
}

/// The announcements held, given and remembered.
#[derive(Default)]
pub(crate) struct Announcer {
    pub(super) held: HashMap<String, Held>,
    /// The news taken in, counted: their order.
    taken: u64,
    /// The span running: when it began, and how many it gave.
    span: Option<(i64, u32)>,
    summary: Option<Summary>,
    pub(super) seen: Seen,
    /// Given, for the window to take, oldest first.
    pub(super) queue: VecDeque<TeamsAnnouncement>,
}

impl Announcer {
    /// When the span running ends: [`GROUP_SECS`] after it began (now if the clock was put back).
    fn span_end(&self, now: i64) -> Option<i64> {
        self.span.map(|(start, _)| if now >= start { start.saturating_add(GROUP_SECS) } else { now })
    }

    /// A new message that passed the rules, at `now`: given (or summed up) at once when its chat
    /// may be announced, else waiting with its chat's others.
    pub(super) fn add(&mut self, a: TeamsAnnouncement, now: i64) {
        let order = self.taken;
        self.taken = self.taken.wrapping_add(1);
        let place = a.place();
        if !self.held.contains_key(&place) {
            self.make_room();
            self.held.insert(place.clone(), Held { last: None, waiting: None, since: order });
        }
        let Some(h) = self.held.get_mut(&place) else { return };
        if let Some((_, w)) = &mut h.waiting {
            w.join(a);
        } else if !h.due(now) {
            h.waiting = Some((order, a));
        } else {
            h.last = Some(now);
            self.offer(a, now);
        }
    }

    /// A word of a message from another source (Talk's notifications): when the message was taken
    /// in already, the announcement still held for it is upgraded (its `kind`, a mention kept)
    /// and this says `true`; when it wasn't, it is taken in now and this says `false`.
    pub(super) fn mark(&mut self, chat: &str, message: &str, at: i64, upgrade: Announced, mentioned: bool) -> bool {
        if self.seen.insert(chat, message, at) {
            return false;
        }
        if message.is_empty() {
            return true;
        }
        // One of the two may not say the thread it is in: it is looked for wherever it is held.
        let held = self.held.values_mut().filter_map(|h| h.waiting.as_mut()).map(|(_, a)| a);
        for a in held.chain(self.queue.iter_mut()) {
            if a.chat == chat && a.message == message {
                a.kind = upgrade;
                a.mentioned |= mentioned;
            }
        }
        true
    }

    /// Nothing is shown now (Do not disturb): what was held or given isn't, now or later. The
    /// messages taken in stay remembered.
    pub(super) fn hush(&mut self) {
        self.held.clear();
        self.queue.clear();
        self.summary = None;
    }

    /// `chat` looked at: its news waiting aren't announced. When it was last announced stays (the
    /// next one still waits its turn).
    pub(super) fn forget(&mut self, chat: &str) {
        if let Some(h) = self.held.get_mut(chat) {
            h.waiting = None;
        }
    }

    /// The news waiting of the threads of `chat` aren't announced, but those `kept`.
    pub(super) fn forget_threads(&mut self, chat: &str, kept: impl Fn(&TeamsAnnouncement) -> bool) {
        for h in self.held.values_mut() {
            h.waiting.take_if(|(_, a)| a.chat == chat && a.thread.is_some() && !kept(a));
        }
    }

    /// What is due at `now`: the summary when a span begins, then the chats whose news waited
    /// their turn, in the order they came; the news of the chat `looked_at` aren't. A chat neither
    /// waiting nor announced lately is let go.
    pub(super) fn release(&mut self, now: i64, looked_at: Option<&str>) {
        if let Some(chat) = looked_at {
            self.forget(chat);
        }
        if self.span_end(now).is_some_and(|end| now >= end) {
            self.span = None;
        }
        if self.span.is_none()
            && let Some(summary) = self.summary.take()
        {
            self.offer(summary.announcement(), now);
        }
        let mut due: Vec<(u64, String)> = self
            .held
            .iter()
            .filter(|(_, h)| h.due(now))
            .filter_map(|(chat, h)| h.waiting.as_ref().map(|(order, _)| (*order, chat.clone())))
            .collect();
        due.sort_unstable();
        for (_, chat) in due {
            let Some(h) = self.held.get_mut(&chat) else { continue };
            let Some((_, a)) = h.waiting.take() else { continue };
            h.last = Some(now);
            self.offer(a, now);
        }
        self.held.retain(|_, h| h.waiting.is_some() || !h.due(now));
    }

    /// `a` given at `now` while the span has room (one begins if none runs), else summed up for
    /// the next.
    fn offer(&mut self, a: TeamsAnnouncement, now: i64) {
        let (_, given) = self.span.get_or_insert((now, 0));
        if *given < SHOWN_PER_SPAN {
            *given += 1;
            if self.queue.len() >= QUEUE_MAX {
                self.queue.pop_front();
            }
            self.queue.push_back(a);
        } else {
            self.sum_up(a);
        }
    }

    fn sum_up(&mut self, a: TeamsAnnouncement) {
        match &mut self.summary {
            Some(s) => {
                s.chats = s.chats.saturating_add(1);
                s.count = s.count.saturating_add(a.count);
                s.mentioned |= a.mentioned;
            }
            None => self.summary = Some(Summary { chats: 1, count: a.count, mentioned: a.mentioned, first: a }),
        }
    }

    /// Room for one more chat: at [`HELD_MAX`], the one held longest goes, its news waiting
    /// summed up (none is lost).
    fn make_room(&mut self) {
        while self.held.len() >= HELD_MAX {
            let Some(oldest) = self.held.iter().min_by_key(|(_, h)| h.since).map(|(chat, _)| chat.clone()) else { return };
            if let Some((_, a)) = self.held.remove(&oldest).and_then(|h| h.waiting) {
                self.sum_up(a);
            }
        }
    }

    /// When something held is due: now for what waits for the window, the span's end for the
    /// summary, a chat's turn for its news waiting.
    pub(super) fn next_due(&self, now: i64) -> Option<i64> {
        let queued = (!self.queue.is_empty()).then_some(now);
        let summary = self.summary.as_ref().map(|_| self.span_end(now).unwrap_or(now));
        let chats = self.held.values().filter(|h| h.waiting.is_some()).map(|h| h.turn(now)).min();
        [queued, summary, chats].into_iter().flatten().min()
    }
}
