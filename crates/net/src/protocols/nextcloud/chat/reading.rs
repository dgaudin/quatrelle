// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Reading the messages of a room: the open room's, what came to the rooms between two listings, and the wait on the room open.

use std::sync::atomic::Ordering;

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::Event;
use quatrelle_model::pim::teams::ChatMessage;

use super::store::{PAGE, id_of};
use super::worker::{CATCH_UP, MAX_POLLS, Msg, Poll, Worker, short};
use super::{Ask, Page};
use crate::worker::connect::fenced;

mod expiring;
mod marks;
mod settling;
mod threads;

pub(super) use marks::Mark;
pub(super) use settling::Unsettled;
pub(super) use threads::Threads;

impl Worker {
    // ---- the messages ----

    /// Messages of a room that came after what the copy has: kept, and told as news. The first of a
    /// room is told only for what came after its copy was caught up (a room new to the copy: its
    /// last message). One that isn't new — the copy has it — is passed over, so a message comes
    /// whichever way is once only.
    pub(super) fn arrived(&mut self, token: &str, page: Page) {
        let Some(rec) = self.rooms.get(token) else { return };
        let (newest, seen) = (rec.newest, rec.seen_activity);
        let kept = self.keep(token, page);
        let told: Vec<ChatMessage> = if newest > 0 {
            kept
        } else if seen > 0 {
            kept.into_iter().filter(|m| m.created > seen.saturating_mul(1000)).collect()
        } else {
            kept.last().cloned().into_iter().collect()
        };
        if !told.is_empty() {
            self.emit(Event::News { account: self.account.clone(), room: token.to_string(), messages: told });
        }
    }

    /// The page's messages put at the copy's tail; those that were new, oldest first. The copy
    /// goes on from the highest id the server gave, the messages not shown (a reaction) included.
    pub(super) fn keep(&mut self, token: &str, mut page: Page) -> Vec<ChatMessage> {
        self.without_thread_lines(token, &mut page);
        let (reached, changed) = (page.reached, page.changed.into_iter().map(|(_, m)| m).collect::<Vec<_>>());
        self.note_unsettled(token, &page.unsettled);
        self.polls_said(token, &page.polls);
        if let Some(common) = page.common_read {
            self.note_common_read(token, common);
        }
        let kept = self.keep_shown(token, self.lasting(page.messages), page.given);
        self.keep_changes(token, &changed);
        if let Some(rec) = self.rooms.get_mut(token).filter(|r| r.newest < reached) {
            rec.newest = reached;
            if let Err(e) = self.copy.put_rooms(std::slice::from_ref(rec)) {
                log::warn!("{}: talk: the copy couldn't be written: {}", self.account, short(&e));
            }
        }
        // Before they are told: a message finds its thread already known.
        self.threads_heard(token, &kept, true);
        kept
    }

    /// The messages that changed elsewhere (a reaction, an edit, a deletion), rewritten in the copy
    /// where it has them, and told as changes. One the copy doesn't have is dropped: a change is
    /// never a line. The copy's messages that quoted a deleted or edited one are told too (their
    /// quote brought up to date). So are those only the open thread shows.
    pub(super) fn keep_changes(&mut self, token: &str, changed: &[ChatMessage]) {
        let Some(rec) = self.rooms.get_mut(token).filter(|_| !changed.is_empty()) else { return };
        let mut told = self.copy.replace(rec, changed).unwrap_or_else(|e| {
            log::warn!("{}: talk: the copy couldn't be written: {}", self.account, short(&e));
            Vec::new()
        });
        told.extend(self.changed_in_thread(token, changed, &told));
        if !told.is_empty() {
            self.emit(Event::Changed { account: self.account.clone(), room: token.to_string(), messages: told });
        }
    }

    fn keep_shown(&mut self, token: &str, messages: Vec<ChatMessage>, given: usize) -> Vec<ChatMessage> {
        let Some(rec) = self.rooms.get_mut(token) else { return Vec::new() };
        let count = given.max(messages.len());
        let mut r = rec.clone();
        r.seen_activity = r.seen_activity.max(messages.iter().map(|m| m.created / 1000).max().unwrap_or(0));
        if r.pages.is_empty() {
            r.more_before = count >= PAGE;
        }
        match self.copy.append(&mut r, messages.clone()) {
            Ok(kept) => {
                *rec = r;
                kept
            }
            Err(e) => {
                log::warn!("{}: talk: the copy couldn't be written: {}", self.account, short(&e));
                let mut fresh: Vec<ChatMessage> = messages.into_iter().filter(|m| id_of(m) > rec.newest).collect();
                fresh.sort_by_key(id_of);
                fresh.dedup_by_key(|m| id_of(m));
                rec.newest = fresh.last().map_or(rec.newest, id_of);
                fresh
            }
        }
    }

    /// The open room's messages, read up to now: from where the copy stops, or its last page.
    pub(super) fn open_room(&mut self) {
        let Some(open) = self.open.as_ref().filter(|o| !o.loaded) else { return };
        let token = open.token.clone();
        let Some(rec) = self.rooms.get(&token) else { return };
        let newest = rec.newest;
        let Some(n) = self.client() else { return };
        let limit = u32::try_from(PAGE).unwrap_or(100);
        let ask = if newest > 0 {
            Ask { future: true, last_known: Some(newest), timeout: 0, limit, status_update: false, ..Ask::default() }
        } else {
            Ask { future: false, limit, status_update: false, ..Ask::default() }
        };
        match n.talk_messages(&token, &ask) {
            Err(NextcloudError::Gone) => self.gone(&token),
            Err(e) => self.trouble(&e),
            Ok(page) => {
                self.succeeded();
                let full_page = page.given >= PAGE;
                if page.lobby {
                    if let Some(o) = self.open.as_mut() {
                        (o.loaded, o.lobby) = (true, true);
                    }
                } else if newest > 0 {
                    self.arrived(&token, page);
                    // A full page: there may be more after it.
                    self.again |= full_page;
                    if let Some(o) = self.open.as_mut() {
                        o.loaded = !full_page;
                    }
                } else {
                    let kept = self.keep(&token, page);
                    if let Some(o) = self.open.as_mut() {
                        // This page is the server's newest: no need to read it again.
                        o.repaired = true;
                    }
                    let more_before = self.rooms.get(&token).is_some_and(|r| r.more_before);
                    self.last_page_told(&token, kept, more_before);
                    if let Some(o) = self.open.as_mut() {
                        o.loaded = true;
                    }
                }
            }
        }
    }

    /// Rooms whose activity is past the copy's, read for what is new: at most [`CATCH_UP`] a turn.
    pub(super) fn catch_up(&mut self) {
        let waited_on = self.poll.is_some().then(|| self.open.as_ref().map(|o| o.token.clone())).flatten();
        let mut due: Vec<(i64, String)> = self
            .rooms
            .values()
            .filter(|r| r.room.last_activity > r.seen_activity || self.dirty.contains(&r.room.token))
            .filter(|r| waited_on.as_deref() != Some(r.room.token.as_str()))
            .map(|r| (r.room.last_activity, r.room.token.clone()))
            .collect();
        due.sort_by(|a, b| b.cmp(a));
        self.again |= due.len() > CATCH_UP;
        for (_, token) in due.into_iter().take(CATCH_UP) {
            if self.blocked() {
                break;
            }
            self.catch_one(&token);
        }
    }

    pub(super) fn catch_one(&mut self, token: &str) {
        let Some(rec) = self.rooms.get(token).cloned() else { return };
        let Some(n) = self.client() else { return };
        let limit = u32::try_from(PAGE).unwrap_or(100);
        let ask = if rec.newest > 0 {
            Ask { future: true, last_known: Some(rec.newest), timeout: 0, limit, ..Ask::default() }
        } else {
            Ask { future: false, limit, ..Ask::default() }
        };
        match n.talk_messages(token, &ask) {
            Err(NextcloudError::Gone) => self.gone(token),
            Err(e) => self.trouble(&e),
            Ok(page) => {
                self.succeeded();
                // More than a page after the copy: the rest is for the next turn.
                let more = rec.newest > 0 && page.given >= PAGE;
                self.arrived(token, page);
                if more {
                    self.again = true;
                } else {
                    self.dirty.remove(token);
                    if let Some(r) = self.rooms.get_mut(token) {
                        r.seen_activity = r.seen_activity.max(rec.room.last_activity);
                        let _ = self.copy.put_rooms(std::slice::from_ref(r));
                    }
                }
            }
        }
    }

    // ---- the wait on the open room ----

    pub(super) fn start_poll(&mut self) {
        let Some(open) = self.open.as_ref().filter(|o| o.loaded && !o.lobby) else { return };
        let now = self.now();
        if self.poll.is_some() || now < self.poll_next || self.polls.load(Ordering::SeqCst) >= MAX_POLLS {
            return;
        }
        let token = open.token.clone();
        let Some(newest) = self.rooms.get(&token).map(|r| r.newest) else { return };
        let Some(n) = self.client() else { return };
        self.poll_gen += 1;
        let generation = self.poll_gen;
        let common = self.mark_asked();
        let ask = Ask {
            future: true,
            last_known: Some(newest),
            common,
            timeout: self.d.timing.wait,
            limit: u32::try_from(PAGE).unwrap_or(100),
            status_update: false,
            ..Ask::default()
        };
        let (tx, polls, room) = (self.tx.clone(), self.polls.clone(), token);
        polls.fetch_add(1, Ordering::SeqCst);
        let spawned = std::thread::Builder::new().name("talk-wait".into()).spawn(move || {
            let result = fenced(|| n.talk_messages(&room, &ask)).unwrap_or_else(|| Err(NextcloudError::Failed("The answer couldn't be read".into())));
            polls.fetch_sub(1, Ordering::SeqCst);
            let _ = tx.send(Msg::Polled { generation, token: room, result });
        });
        match spawned {
            Ok(_) => self.poll = Some(Poll { generation, started: now, for_mark: common.is_some() }),
            Err(e) => {
                self.polls.fetch_sub(1, Ordering::SeqCst);
                log::warn!("{}: talk: no thread for the wait: {e}", self.account);
                self.poll_next = now + self.d.timing.list;
            }
        }
    }

    /// A wait of a room ended.
    pub(super) fn polled(&mut self, generation: u64, token: &str, result: Result<Page, NextcloudError>) {
        let poll = self.poll.take_if(|p| p.generation == generation);
        let started = poll.as_ref().map(|p| p.started);
        let now = self.now();
        match result {
            Ok(page) => {
                self.succeeded();
                self.mark_came(token, poll.as_ref(), &page);
                if page.lobby {
                    if let Some(o) = self.open.as_mut().filter(|o| o.token == token) {
                        o.lobby = true;
                    }
                } else if page.given > 0 {
                    self.arrived(token, page);
                    self.poll_next = now;
                } else if let Some(started) = started {
                    self.poll_next = now.max(started + self.d.timing.poll_gap);
                }
            }
            Err(NextcloudError::Gone) => self.gone(token),
            Err(e) => self.trouble(&e),
        }
    }
}

#[cfg(test)]
mod expiring_tests;
#[cfg(test)]
mod read_marks_tests;
#[cfg(test)]
mod settling_tests;
#[cfg(test)]
mod thread_marks_tests;
#[cfg(test)]
mod threads_tests;
