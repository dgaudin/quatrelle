// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The thread open beside its room: first what the copy has of it, then what the server says, shown
//! and never kept. The replies that come next come by the room, as all its messages.
//!
//! What is hostile here: the server's page, which may hold another thread's messages (left out), and
//! its 404, which is the thread's alone. What was shown is held to be said again when it changes, at
//! most [`SHOWN`] messages of it.

use std::collections::{BTreeMap, HashSet};

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::{Event, MAX_KEPT, NOT_YET, THREAD_GONE, THREAD_KEPT_ONLY, ThreadPage};
use quatrelle_model::pim::teams::{ChatMessage, Requote, ThreadMark, ThreadSummary};

use super::super::super::store::{PAGE, id_of};
use super::super::super::worker::{Worker, token_of};
use super::super::super::{Ask, Nextcloud, Page};
use super::{first_of, put};

/// The most messages held of the open thread: twice what its window shows.
const SHOWN: usize = 1_000;
/// The most pages without anything to show gone through for one that has.
const EMPTY_PAGES: usize = 20;

/// The thread on screen.
pub(super) struct Opened {
    pub(super) token: String,
    root: i64,
    /// The messages the server gave of it, which the copy may not have.
    pub(super) shown: BTreeMap<i64, ChatMessage>,
}

impl Opened {
    fn hold<'a>(&mut self, messages: impl IntoIterator<Item = &'a ChatMessage>) {
        self.shown.extend(messages.into_iter().map(|m| (id_of(m), m.clone())));
        // The window drops its newest end when the user goes back in it.
        while self.shown.len() > SHOWN {
            self.shown.pop_last();
        }
    }

    /// Those of `changed` held here that aren't `told` already, and what quotes one of `changed`, as
    /// they are now.
    pub(super) fn changed(&mut self, changed: &[ChatMessage], told: &[ChatMessage]) -> Vec<ChatMessage> {
        let told: BTreeMap<i64, &ChatMessage> = told.iter().map(|m| (id_of(m), m)).collect();
        let changed: Vec<&ChatMessage> = changed.iter().filter(|m| m.chat == self.token).collect();
        let requote = Requote::of(changed.iter().copied());
        let mut out = Vec::new();
        for (id, held) in &mut self.shown {
            if let Some(m) = told.get(id) {
                *held = (*m).clone();
                continue;
            }
            let new = changed.iter().rfind(|m| id_of(m) == *id);
            if let Some(m) = new {
                *held = (*m).clone().in_place_of(held);
            }
            if requote.apply(held) || new.is_some() {
                out.push(held.clone());
            }
        }
        out
    }
}

/// What the server gave of a thread's messages.
pub(in super::super) struct Given {
    /// Its first message, when it is among them.
    pub(in super::super) head: Option<ChatMessage>,
    /// Its replies, oldest first.
    pub(in super::super) messages: Vec<ChatMessage>,
    more_before: bool,
}

impl Worker {
    /// The thread `thread` of `room` shown (none: closed), at its message `at` when it is given.
    pub(in super::super::super) fn open_thread_job(&mut self, room: &str, thread: Option<i64>, at: Option<i64>) {
        self.threads.open = None;
        let Some(thread) = thread else { return };
        let Some(token) = self.thread_room(room, thread) else { return };
        self.threads.open = Some(Opened { token: token.clone(), root: thread, shown: BTreeMap::new() });
        let at = at.filter(|at| *at > 0 && *at != thread);
        let kept = self.thread_kept(&token, thread, at);
        if kept.head.is_some() || !kept.messages.is_empty() {
            self.thread_said(&token, thread, Ok(kept));
        }
        self.thread_asked(&token, thread, |w, n| w.thread_from(n, &token, thread, at));
    }

    /// The replies of `thread` before the message `before`.
    pub(in super::super::super) fn thread_older_job(&mut self, room: &str, thread: i64, before: i64) {
        let Some(token) = self.thread_room(room, thread) else { return };
        if self.offline || self.blocked() {
            let mut kept = self.thread_kept(&token, thread, None);
            let all = self.replies_kept(&token, thread, before);
            kept.messages = all.get(all.len().saturating_sub(PAGE)..).unwrap_or_default().to_vec();
            kept.more_before |= all.len() > PAGE;
            (kept.head, kept.older) = (None, true);
            if !kept.messages.is_empty() {
                self.thread_said(&token, thread, Ok(kept));
            }
            return self.thread_said(&token, thread, Err(THREAD_KEPT_ONLY.into()));
        }
        self.thread_asked(&token, thread, |w, n| {
            let given = w.thread_page(n, &token, thread, Some(before))?;
            Ok(ThreadPage {
                summary: w.thread_summary(&token, thread),
                messages: given.messages,
                older: true,
                more_before: given.more_before,
                ..ThreadPage::default()
            })
        });
    }

    /// The room of a job about its thread `thread`; none, and why is said, when it has none to show.
    fn thread_room(&self, room: &str, thread: i64) -> Option<String> {
        let token = token_of(room).filter(|t| self.rooms.contains_key(t));
        let why = if !self.threads.apart {
            NOT_YET
        } else if token.is_none() || thread <= 0 {
            THREAD_GONE
        } else {
            return token;
        };
        self.thread_said(&token.unwrap_or_else(|| room.to_string()), thread, Err(why.into()));
        None
    }

    fn thread_said(&self, token: &str, thread: i64, page: Result<ThreadPage, String>) {
        self.emit(Event::Thread { account: self.account.clone(), room: token.to_string(), thread, page: page.map(Box::new) });
    }

    /// What `ask` gets of `thread` from the server, said; or why it doesn't. A thread that is gone is
    /// known no more, and its room stays.
    fn thread_asked(&mut self, token: &str, thread: i64, ask: impl FnOnce(&mut Worker, &Nextcloud) -> Result<ThreadPage, NextcloudError>) {
        if self.offline || self.blocked() {
            return self.thread_said(token, thread, Err(THREAD_KEPT_ONLY.into()));
        }
        let Some(n) = self.client() else { return self.thread_said(token, thread, Err(NextcloudError::SignIn.to_string())) };
        match ask(self, &n) {
            Ok(page) => {
                self.succeeded();
                if let Some(open) = self.threads.open.as_mut().filter(|o| o.token == token && o.root == thread) {
                    open.hold(page.head.iter().chain(&page.messages));
                }
                self.thread_said(token, thread, Ok(page));
            }
            Err(NextcloudError::ThreadGone) => {
                self.succeeded();
                self.threads.open.take_if(|o| o.token == token && o.root == thread);
                let root = thread.to_string();
                let known = self.change_threads(token, |threads| threads.retain(|k| k.summary.root != root));
                self.thread_said(token, thread, Err(THREAD_GONE.into()));
                if known {
                    self.tell_threads(token);
                }
            }
            Err(e) => {
                self.trouble_unless_refused(&e);
                let away = matches!(e, NextcloudError::Network(_) | NextcloudError::Busy { .. });
                self.thread_said(token, thread, Err(if away { THREAD_KEPT_ONLY.into() } else { e.to_string() }));
            }
        }
    }

    /// `thread` as the server has it: itself, then its last page, or what is around `at`.
    fn thread_from(&mut self, n: &Nextcloud, token: &str, thread: i64, at: Option<i64>) -> Result<ThreadPage, NextcloudError> {
        let said = n.talk_thread(token, thread)?;
        let (me, read) = (self.me(), self.rooms.get(token).map_or(0, |r| r.room.last_read));
        if self.change_threads(token, |threads| put(threads, &said, &me, read, None)) {
            self.tell_threads(token);
        }
        let first = first_of(&said);
        self.firsts_said(token, first.clone().into_iter().collect());
        let around = match at {
            Some(at) => self.thread_around(n, token, thread, at)?,
            None => None,
        };
        let (given, at) = match around {
            Some(given) => (given, at),
            None => (self.thread_page(n, token, thread, None)?, None),
        };
        let newer_left = at.is_some() && given.messages.last().is_some_and(|m| id_of(m) < said.last_id);
        let unix = self.server_clock.now();
        Ok(ThreadPage {
            summary: self.thread_summary(token, thread),
            head: first.or(given.head).filter(|m| !m.expired(unix)),
            messages: given.messages,
            at: at.map(|at| at.to_string()),
            older: false,
            more_before: given.more_before,
            newer_left,
        })
    }

    /// The replies of `thread` before `before`, or its last ones: a page of them, the first that has
    /// something to show.
    fn thread_page(&mut self, n: &Nextcloud, token: &str, thread: i64, before: Option<i64>) -> Result<Given, NextcloudError> {
        let (mut before, mut left) = (before, EMPTY_PAGES);
        loop {
            let ask = Ask { last_known: before, limit: u32::try_from(PAGE).unwrap_or(100), thread: Some(thread), ..Ask::default() };
            let page = n.talk_messages(token, &ask)?;
            let (full, earlier) = (page.given >= PAGE, page.last_given.filter(|g| *g > 0 && before.is_none_or(|b| *g < b)));
            let mut given = self.of_thread(token, thread, page);
            given.more_before = full && given.head.is_none() && earlier.is_some();
            left -= 1;
            if !given.messages.is_empty() || !given.more_before || left == 0 {
                return Ok(given);
            }
            before = earlier;
        }
    }

    /// The replies of `thread` around `at`; none when the server doesn't have that one in it.
    fn thread_around(&mut self, n: &Nextcloud, token: &str, thread: i64, at: i64) -> Result<Option<Given>, NextcloudError> {
        let page = n.talk_context(token, at, Some(thread))?;
        let mut given = self.of_thread(token, thread, page);
        given.more_before = given.head.is_none();
        Ok(given.messages.iter().any(|m| id_of(m) == at).then_some(given))
    }

    /// The messages of `page` that are of `thread`, as they are shown.
    pub(in super::super) fn of_thread(&mut self, token: &str, thread: i64, page: Page) -> Given {
        self.note_unsettled(token, &page.unsettled);
        let root = thread.to_string();
        let mut all = self.lasting(page.messages);
        all.retain(|m| !page.threads_moved.contains(&id_of(m)) && m.thread.as_ref().is_none_or(|t| t.root == root));
        let mut seen = HashSet::new();
        all.retain(|m| seen.insert(id_of(m)));
        for m in &mut all {
            m.thread.get_or_insert_with(|| ThreadMark { root: root.clone(), ..ThreadMark::default() });
        }
        let head = all.iter().position(|m| m.id == root).map(|i| all.remove(i));
        Given { head, messages: all, more_before: false }
    }

    fn thread_summary(&self, token: &str, thread: i64) -> ThreadSummary {
        let root = thread.to_string();
        let known = self.threads.rooms.get(token).and_then(|all| all.iter().find(|k| k.summary.root == root));
        known.map(|k| k.told()).unwrap_or_else(|| ThreadSummary { root, ..ThreadSummary::default() })
    }

    /// The replies of `thread` in the copy before the message `before`, oldest first.
    fn replies_kept(&self, token: &str, thread: i64, before: i64) -> Vec<ChatMessage> {
        let Some(rec) = self.rooms.get(token) else { return Vec::new() };
        let root = thread.to_string();
        let mut all = self.copy.before(rec, before, MAX_KEPT);
        all.retain(|m| m.in_thread(|r| r == root).is_some());
        all
    }

    /// What the copy has of `thread`: its last replies, or those around `at`.
    fn thread_kept(&self, token: &str, thread: i64, at: Option<i64>) -> ThreadPage {
        let Some(rec) = self.rooms.get(token) else { return ThreadPage::default() };
        let all = self.replies_kept(token, thread, i64::MAX);
        let place = at.and_then(|at| all.iter().position(|m| id_of(m) == at));
        let to = place.map_or(all.len(), |i| i.saturating_add(PAGE / 2).min(all.len()));
        let from = to.saturating_sub(PAGE);
        ThreadPage {
            summary: self.thread_summary(token, thread),
            head: self.copy.before(rec, thread.saturating_add(1), 1).pop().filter(|m| id_of(m) == thread),
            messages: all.get(from..to).unwrap_or_default().to_vec(),
            at: at.filter(|_| place.is_some()).map(|at| at.to_string()),
            older: false,
            // The copy goes back to its oldest message without a hole, and no further.
            more_before: from > 0 || (rec.more_before && rec.oldest() > thread),
            newer_left: to < all.len(),
        }
    }
}
