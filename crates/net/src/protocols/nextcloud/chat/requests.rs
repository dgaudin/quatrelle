// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the user asks of the worker that gets an answer of its own: a room made, an invitation answered, a room read, the messages before the ones shown.

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::{Event, TALK_AWAY};
use quatrelle_model::pim::teams::ChatMessage;

use super::gestures::CONTEXT;
use super::messages::merge_changes;
use super::store::{PAGE, id_of};
use super::worker::{Worker, short, token_of};
use super::{Ask, Nextcloud};

mod search;
#[cfg(test)]
mod search_tests;
mod threads;

pub use search::hits_of;
pub use threads::{ThreadSaid, threads_of};

/// The most messages shown around a quoted one, whatever the server sends.
const MAX_AROUND: usize = 100;

impl Worker {
    pub(super) fn create_job(&mut self, ask: u64, name: &str) {
        let account = self.account.clone();
        let made = match self.asking() {
            Err(why) => Err(why),
            Ok(n) => match n.talk_create_public(name) {
                Ok(c) => {
                    self.succeeded();
                    self.list_due = self.now();
                    Ok(c)
                }
                Err(e) => {
                    self.trouble_unless_refused(&e);
                    Err(e.to_string())
                }
            },
        };
        self.emit(Event::Created { account, ask, created: made });
    }

    /// The people to suggest for an @ typed: what the server says, none when it doesn't answer.
    pub(super) fn mentions_job(&mut self, room: &str, ask: u64, search: &str) {
        let account = self.account.clone();
        let list = match (token_of(room), self.asking()) {
            (Some(token), Ok(n)) => match n.talk_mentions(&token, search) {
                Ok(list) => {
                    self.succeeded();
                    list
                }
                Err(e) => {
                    self.trouble_unless_refused(&e);
                    Vec::new()
                }
            },
            _ => Vec::new(),
        };
        self.emit(Event::Mentions { account, ask, list });
    }

    pub(super) fn invitation_job(&mut self, id: i64, accept: bool) {
        let account = self.account.clone();
        let error = match self.asking() {
            Err(why) => Some(why),
            Ok(n) => match n.talk_answer(id, accept) {
                Ok(()) => {
                    self.succeeded();
                    (self.list_due, self.invite_count) = (self.now(), u32::MAX);
                    None
                }
                Err(e) => {
                    self.trouble_unless_refused(&e);
                    Some(e.to_string())
                }
            },
        };
        self.emit(Event::Answered { account, id, error });
    }

    /// The client for something the user asked, now: none while the server is being waited on.
    pub(super) fn asking(&mut self) -> Result<Nextcloud, String> {
        if self.offline || self.blocked() {
            return Err(TALK_AWAY.to_string());
        }
        self.client().ok_or_else(|| NextcloudError::SignIn.to_string())
    }

    /// A refusal of what the user asked is theirs to read; the rest slows the worker down.
    pub(super) fn trouble_unless_refused(&mut self, e: &NextcloudError) {
        if !matches!(
            e,
            NextcloudError::Refused { status: 400..=499, .. }
                | NextcloudError::Failed(_)
                | NextcloudError::Gone
                | NextcloudError::ThreadGone
                | NextcloudError::TooLong
        ) {
            self.trouble(e);
        }
    }

    // ---- the read marker and the history ----

    pub(super) fn reads(&mut self) {
        let pending = std::mem::take(&mut self.pending_read);
        let mut left = pending.into_iter();
        for (token, last) in left.by_ref() {
            // Never under the room's mark: Talk would take it, and the newer messages would be
            // unread again here and on the user's other devices.
            if self.rooms.get(&token).is_some_and(|rec| last < rec.room.last_read) {
                continue;
            }
            let Some(n) = (!self.blocked()).then(|| self.client()).flatten() else {
                self.pending_read.insert(token, last);
                break;
            };
            match n.talk_mark_read(&token, last) {
                Ok(()) => {
                    self.succeeded();
                    self.marked(&token, last);
                }
                Err(NextcloudError::Gone) => self.gone(&token),
                Err(e) => {
                    self.pending_read.insert(token, last);
                    self.trouble(&e);
                    break;
                }
            }
        }
        for (token, last) in left {
            self.pending_read.insert(token, last);
        }
    }

    /// The room is read up to `last`: the list tells so now, the server's next word will confirm.
    pub(super) fn marked(&mut self, token: &str, last: i64) {
        let Some(rec) = self.rooms.get_mut(token) else { return };
        rec.room.last_read = rec.room.last_read.max(last);
        if last >= rec.newest {
            rec.room.unread = 0;
            rec.room.mentioned = false;
        }
        let (room, rec) = (rec.room.clone(), rec.clone());
        if let Err(e) = self.copy.put_rooms(&[rec]) {
            log::warn!("{}: talk: the copy couldn't be written: {}", self.account, short(&e));
        }
        self.emit(Event::Rooms { account: self.account.clone(), rooms: vec![room], invitations: self.invites.clone(), full: false });
    }

    pub(super) fn history(&mut self) {
        let asks = std::mem::take(&mut self.older);
        let mut left = asks.into_iter();
        for (token, before) in left.by_ref() {
            if self.blocked() {
                self.older.push((token, before));
                break;
            }
            self.older_page(&token, before);
        }
        self.older.extend(left);
    }

    /// The page of messages before `before`: from the copy when it has some, else from the server.
    pub(super) fn older_page(&mut self, token: &str, before: i64) {
        let Some(rec) = self.rooms.get(token).cloned() else { return };
        let from_copy = self.copy.before(&rec, before, PAGE);
        if let Some(first) = from_copy.first() {
            let more_before = id_of(first) > rec.oldest() || rec.more_before;
            let (account, messages) = (self.account.clone(), self.listed_of_room(token, from_copy));
            return self.emit(Event::Messages { account, room: token.to_string(), messages, older: true, more_before });
        }
        let Some(n) = self.client() else {
            self.older.push((token.to_string(), before));
            return;
        };
        let limit = u32::try_from(PAGE).unwrap_or(100);
        // A page of messages not shown (reactions) says nothing: the one before it is read, a few times at most.
        let (mut at, mut skipped, mut changes) = (before, 0, std::collections::BTreeMap::new());
        let result = loop {
            let ask = Ask { future: false, last_known: Some(at), limit, ..Ask::default() };
            match n.talk_messages(token, &ask) {
                Ok(mut page) if page.messages.is_empty() && page.given >= PAGE && skipped < 20 => match page.last_given.filter(|g| *g > 0 && *g < at)
                {
                    Some(g) => {
                        (at, skipped) = (g, skipped + 1);
                        merge_changes(&mut changes, std::mem::take(&mut page.changed));
                    }
                    None => break Ok(page),
                },
                other => break other,
            }
        };
        match result {
            Ok(mut page) => {
                self.succeeded();
                self.without_thread_lines(token, &mut page);
                page.messages = self.lasting(page.messages);
                let more_before = page.given >= PAGE;
                if let Some(rec) = self.rooms.get_mut(token).filter(|r| r.pages.is_empty() || before <= r.oldest()) {
                    let mut r = rec.clone();
                    match self.copy.prepend(&mut r, page.messages.clone()) {
                        Ok(_) => {
                            r.more_before = more_before;
                            *rec = r;
                            let _ = self.copy.put_rooms(std::slice::from_ref(rec));
                        }
                        Err(e) => log::warn!("{}: talk: the copy couldn't be written: {}", self.account, short(&e)),
                    }
                }
                let (account, messages) = (self.account.clone(), self.listed_of_room(token, page.messages));
                self.emit(Event::Messages { account, room: token.to_string(), messages, older: true, more_before });
                merge_changes(&mut changes, page.changed);
                let changes: Vec<ChatMessage> = changes.into_values().map(|(_, m)| m).collect();
                self.keep_changes(token, &changes);
            }
            Err(NextcloudError::Gone) => self.gone(token),
            Err(e) => {
                self.older.push((token.to_string(), before));
                self.trouble(&e);
            }
        }
    }

    /// The messages around `message` of room `room`, for a quote that names it: the copy's when it
    /// has the message, else (the server having `chat-get-context`) the server's context of it,
    /// shown and never kept (they would leave a hole between the copy's pages). Otherwise, and
    /// when the server doesn't know the message, not found; never an error for that.
    pub(super) fn open_at_job(&mut self, room: &str, message: i64) {
        let Some(token) = token_of(room) else { return };
        let (account, at) = (self.account.clone(), message.to_string());
        let say = |messages: Vec<ChatMessage>, found: bool| Event::Around {
            account: account.clone(),
            room: token.clone(),
            messages,
            at: at.clone(),
            found,
        };
        let from_copy = match self.rooms.get(&token) {
            Some(rec) if message > 0 => self.copy.around(rec, message, usize::try_from(CONTEXT).unwrap_or(50)),
            _ => Vec::new(),
        };
        if !from_copy.is_empty() {
            return self.emit(say(from_copy, true));
        }
        let Ok(n) = (if message > 0 { self.asking() } else { Err(String::new()) }) else { return self.emit(say(Vec::new(), false)) };
        // Never ahead of what the server says it has.
        let has = match n.capabilities() {
            Ok(caps) => caps.chat_context,
            Err(e) => {
                self.trouble_unless_refused(&e);
                false
            }
        };
        if !has {
            return self.emit(say(Vec::new(), false));
        }
        match n.talk_context(&token, message, None) {
            Ok(mut page) => {
                self.succeeded();
                self.without_thread_lines(&token, &mut page);
                self.keep_changes(&token, &page.changed.iter().map(|(_, m)| m.clone()).collect::<Vec<_>>());
                let mut messages = page.messages;
                messages.truncate(MAX_AROUND);
                let found = messages.iter().any(|m| id_of(m) == message);
                self.emit(say(if found { messages } else { Vec::new() }, found));
            }
            Err(NextcloudError::Gone) => self.gone(&token),
            Err(e) => {
                self.trouble_unless_refused(&e);
                self.emit(say(Vec::new(), false));
            }
        }
    }
}
