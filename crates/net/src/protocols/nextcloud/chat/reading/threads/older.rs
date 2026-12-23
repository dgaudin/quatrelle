// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Going up in a room whose replies are kept apart: a page may hold nothing but them, and the window,
//! which asks for what comes before its first line, would ask the same page for ever. The pages are
//! gone through until one has a line to show, or the room begins: those of the copy at once, those of
//! the server a few at a time, turn after turn, the place where it stopped remembered.
//!
//! What is hostile here: a server that gives full pages without an end. Each goes further back than
//! the last, and [`SEARCHED`] of them end the search.

use std::collections::BTreeMap;

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::Event;
use quatrelle_model::pim::teams::{ChatMessage, WINDOW_MAX};

use super::super::super::messages::merge_changes;
use super::super::super::store::{PAGE, id_of};
use super::super::super::worker::{Worker, short, token_of};
use super::super::super::{Ask, Page};

/// The most pages of the server gone through in a turn.
const A_TURN: usize = 20;
/// The most of them in a search (the tests don't write forty thousand messages).
const SEARCHED: usize = if cfg!(test) { 40 } else { 400 };

/// A search for a line before the message `before` of a room, where it stands.
#[derive(Default)]
pub(super) struct Search {
    token: String,
    before: i64,
    /// What comes before this message is still to be looked at.
    at: i64,
    /// The pages of the server gone through.
    pages: usize,
    /// The changes they spoke of.
    changes: BTreeMap<i64, (i64, ChatMessage)>,
}

impl Search {
    pub(super) fn is_in(&self, token: &str) -> bool {
        self.token == token
    }
}

impl Worker {
    /// The messages of the last page of room `token`, `raw`, told as the ones it opens with. When all
    /// of them are replies kept apart, the line before them is looked for.
    pub(in super::super::super) fn last_page_told(&mut self, token: &str, raw: Vec<ChatMessage>, more_before: bool) {
        let messages = self.last_page_listed(token, raw, more_before);
        self.emit(Event::Messages { account: self.account.clone(), room: token.to_string(), messages, older: false, more_before });
    }

    /// The same for the room open already, in the place of all that was told of it.
    pub(super) fn page_retold(&mut self, token: &str, raw: Vec<ChatMessage>, more_before: bool) {
        let messages = self.last_page_listed(token, raw, more_before);
        self.emit(Event::Retold { account: self.account.clone(), room: token.to_string(), messages, more_before });
    }

    fn last_page_listed(&mut self, token: &str, raw: Vec<ChatMessage>, more_before: bool) -> Vec<ChatMessage> {
        let first = raw.first().map(id_of);
        let messages = self.listed_of_room(token, raw);
        if let Some(first) = first.filter(|_| messages.is_empty() && more_before) {
            self.older.retain(|(t, _)| t != token);
            self.older.push((token.to_string(), first));
        }
        messages
    }

    /// The open room said again in the place of what its window shows ([`Job::Retell`]): what it shows
    /// was said while the threads known were others. As far back as the message `from` when the copy goes
    /// there, at most [`WINDOW_MAX`] messages: who went up in it is left where they are.
    ///
    /// [`Job::Retell`]: quatrelle_model::pim::talk::Job::Retell
    pub(in super::super::super) fn retell_job(&mut self, room: &str, from: Option<i64>) {
        let Some(token) = token_of(room) else { return };
        if self.open.as_ref().is_none_or(|o| o.token != token) {
            return self.open_job(Some(token));
        }
        let (mut page, mut more_before) = self.last_page_kept(&token);
        if let (Some(rec), Some(from), Some(first)) = (self.rooms.get(&token), from, page.first().map(id_of)) {
            let mut before = self.copy.before(rec, first, WINDOW_MAX.saturating_sub(page.len()));
            before.retain(|m| id_of(m) >= from);
            if let Some(first) = before.first().map(id_of) {
                more_before = rec.more_before || first > rec.oldest();
                before.append(&mut page);
                page = before;
            }
        }
        self.page_retold(&token, page, more_before);
    }

    /// The last page of room `token` as the copy has it, for the room just opened: its raw messages,
    /// and whether there are some before. Kept apart from the threads, the last page with a line to
    /// show, when the copy has one.
    pub(in super::super::super) fn last_page_kept(&self, token: &str) -> (Vec<ChatMessage>, bool) {
        let Some(rec) = self.rooms.get(token) else { return Default::default() };
        let last = self.copy.newest_page(rec);
        if !self.threads.apart {
            return (last, rec.more_before);
        }
        let before = |page: &[ChatMessage]| rec.more_before || page.first().is_some_and(|m| id_of(m) > rec.oldest());
        let mut page = last;
        while let Some(first) = page.first().map(id_of).filter(|_| self.listed_of_room(token, page.clone()).is_empty()) {
            let earlier = self.copy.before(rec, first, PAGE);
            if earlier.is_empty() {
                break;
            }
            page = earlier;
        }
        let more = before(&page);
        (page, more)
    }

    /// The page of messages before `before`: from the copy when it has some, else from the server; the
    /// first one the list shows something of.
    pub(in super::super::super) fn older_page(&mut self, token: &str, before: i64) {
        let Some(rec) = self.rooms.get(token).cloned() else { return };
        let known = self.threads.search.take().filter(|s| s.token == token && s.before == before);
        let mut search = known.unwrap_or_else(|| Search { token: token.to_string(), before, at: before, ..Search::default() });
        loop {
            let from_copy = self.copy.before(&rec, search.at, PAGE);
            let Some(first) = from_copy.first().map(id_of) else { break };
            let more_before = first > rec.oldest() || rec.more_before;
            let messages = self.listed_of_room(token, from_copy);
            if !messages.is_empty() || !more_before {
                return self.older_told(token, messages, more_before);
            }
            search.at = first;
        }
        let Some(n) = self.client() else { return self.search_later(search) };
        let limit = u32::try_from(PAGE).unwrap_or(100);
        for turn in 0.. {
            let at = search.at;
            match n.talk_messages(token, &Ask { future: false, last_known: Some(at), limit, ..Ask::default() }) {
                Ok(mut page) => {
                    self.succeeded();
                    search.pages += 1;
                    let (full, earlier) = (page.given >= PAGE, page.last_given.filter(|g| *g > 0 && *g < at));
                    let bare = page.messages.is_empty();
                    merge_changes(&mut search.changes, std::mem::take(&mut page.changed));
                    let messages = self.keep_older(token, at, page);
                    // A page of messages not shown (reactions, replies) says nothing: the one before it is read.
                    let nothing = if self.threads.apart { messages.is_empty() } else { bare };
                    if let Some(earlier) = earlier.filter(|_| nothing && full) {
                        search.at = earlier;
                        if turn < A_TURN && search.pages < SEARCHED {
                            continue;
                        }
                        if self.threads.apart && search.pages < SEARCHED {
                            // The rest at the turns that follow, while the room is on screen.
                            if self.open.as_ref().is_some_and(|o| o.token == token) {
                                self.again = true;
                                self.search_later(search);
                            }
                            return;
                        }
                    }
                    self.older_told(token, messages, full);
                    let changes: Vec<ChatMessage> = search.changes.into_values().map(|(_, m)| m).collect();
                    return self.keep_changes(token, &changes);
                }
                Err(NextcloudError::Gone) => return self.gone(token),
                Err(e) => {
                    self.search_later(search);
                    return self.trouble(&e);
                }
            }
        }
    }

    /// The search goes on when the pages asked for are next read.
    fn search_later(&mut self, search: Search) {
        self.older.push((search.token.clone(), search.before));
        self.threads.search = Some(search);
    }

    fn older_told(&self, token: &str, messages: Vec<ChatMessage>, more_before: bool) {
        self.emit(Event::Messages { account: self.account.clone(), room: token.to_string(), messages, older: true, more_before });
    }

    /// The server's `page` of the messages of room `token` before `at` put before what the copy has;
    /// those the list shows.
    fn keep_older(&mut self, token: &str, at: i64, mut page: Page) -> Vec<ChatMessage> {
        self.without_thread_lines(token, &mut page);
        page.messages = self.lasting(page.messages);
        self.threads_heard(token, &page.messages, false);
        if let Some(rec) = self.rooms.get_mut(token).filter(|r| r.pages.is_empty() || at <= r.oldest()) {
            let mut r = rec.clone();
            match self.copy.prepend(&mut r, page.messages.clone()) {
                Ok(_) => {
                    r.more_before = page.given >= PAGE;
                    *rec = r;
                    let _ = self.copy.put_rooms(std::slice::from_ref(rec));
                }
                Err(e) => log::warn!("{}: talk: the copy couldn't be written: {}", self.account, short(&e)),
            }
        }
        self.listed_of_room(token, page.messages)
    }
}
