// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Messages the server worded for the reader at the time. Talk writes a shared file's message when
//! it is read, so one read a moment after the share can say `{actor} …` with no file in it (the
//! file isn't visible to this account yet). Such a message is read again by its context, a few
//! times at most ([`SETTLE_AFTER`]), and replaced in the copy by the version read later. A copy
//! that already holds an older version of a message is repaired when its room opens.
//!
//! What is hostile here: the server's word. At most [`MAX_UNSETTLED`] messages wait for an account
//! (the oldest go), each is read at most three times, and nothing is asked while the worker is
//! offline or waiting out a failure.

use std::collections::HashMap;
use std::time::Duration;

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::teams::ChatMessage;

use super::super::Ask;
use super::super::store::{PAGE, id_of};
use super::super::worker::Worker;

/// When a message is read again, from when it was first seen: about 5 seconds, 30 seconds and 2
/// minutes after.
pub(in super::super) const SETTLE_AFTER: [Duration; 3] = [Duration::from_secs(5), Duration::from_secs(30), Duration::from_secs(120)];
/// The most messages waiting to be read again.
const MAX_UNSETTLED: usize = 20;

/// A message waiting to be read again.
pub(in super::super) struct Unsettled {
    token: String,
    id: i64,
    /// When it was first seen worded.
    seen: Duration,
    /// How many times it was read again.
    tries: usize,
}

impl Unsettled {
    /// Whether it is a message of room `token`.
    pub(in super::super) fn is_in(&self, token: &str) -> bool {
        self.token == token
    }

    /// When it is next read; none when it has been read as often as it goes.
    fn due(&self) -> Option<Duration> {
        SETTLE_AFTER.get(self.tries).map(|after| self.seen + *after)
    }
}

impl Worker {
    /// The messages `ids` of room `token` were worded for the reader: read again later.
    pub(super) fn note_unsettled(&mut self, token: &str, ids: &[i64]) {
        let now = self.now();
        for &id in ids.iter().filter(|id| **id > 0) {
            if !self.unsettled.iter().any(|u| u.id == id && u.token == token) {
                self.unsettled.push(Unsettled { token: token.to_string(), id, seen: now, tries: 0 });
            }
        }
        let extra = self.unsettled.len().saturating_sub(MAX_UNSETTLED);
        self.unsettled.drain(..extra);
    }

    /// When the soonest message waiting is to be read again.
    pub(in super::super) fn settle_due(&self) -> Option<Duration> {
        if self.offline {
            return None;
        }
        self.unsettled.iter().filter_map(Unsettled::due).min()
    }

    /// The messages whose time has come, read again by their context; one that no longer says
    /// `{actor} …` replaces its copy.
    pub(in super::super) fn settling(&mut self) {
        let now = self.now();
        let due: Vec<(String, i64)> = self.unsettled.iter().filter(|u| u.due().is_some_and(|d| now >= d)).map(|u| (u.token.clone(), u.id)).collect();
        for (token, id) in due {
            if self.offline || self.blocked() {
                return;
            }
            let Some(n) = self.client() else { return };
            let answer = n.talk_context(&token, id, None);
            let done = match answer {
                Err(NextcloudError::Gone) => {
                    self.gone(&token);
                    continue;
                }
                Err(e) => {
                    self.trouble(&e);
                    false
                }
                Ok(page) => {
                    self.succeeded();
                    let still = page.unsettled.contains(&id);
                    match page.messages.into_iter().find(|m| id_of(m) == id) {
                        Some(m) if !still => {
                            self.keep_changes(&token, &[m]);
                            true
                        }
                        Some(_) => false,
                        // The message isn't in the room any more.
                        None => true,
                    }
                }
            };
            self.unsettled.retain_mut(|u| {
                if u.id != id || u.token != token {
                    return true;
                }
                u.tries += 1;
                !done && u.due().is_some()
            });
        }
    }

    /// The open room's newest page read once more when it opens, and the messages of the copy it
    /// says otherwise of replaced: a message kept in a state the server has since left (worded
    /// before its file could be seen) is repaired. Nothing is added to the copy.
    pub(in super::super) fn repair_open(&mut self) {
        let Some(open) = self.open.as_ref().filter(|o| o.loaded && !o.lobby && !o.repaired) else { return };
        if self.offline || self.blocked() {
            return;
        }
        let token = open.token.clone();
        let Some(rec) = self.rooms.get(&token).cloned() else { return };
        let Some(n) = self.client() else { return };
        let limit = u32::try_from(PAGE).unwrap_or(100);
        let ask = Ask { future: false, limit, status_update: false, ..Ask::default() };
        match n.talk_messages(&token, &ask) {
            Err(NextcloudError::Gone) => self.gone(&token),
            Err(e) => self.trouble(&e),
            Ok(page) => {
                self.succeeded();
                if let Some(o) = self.open.as_mut().filter(|o| o.token == token) {
                    o.repaired = true;
                }
                let held: HashMap<i64, ChatMessage> = self.copy.before(&rec, i64::MAX, PAGE).into_iter().map(|m| (id_of(&m), m)).collect();
                let differs = |m: &ChatMessage| held.get(&id_of(m)).is_some_and(|kept| kept != m);
                let mut differing: Vec<ChatMessage> = page.messages.into_iter().filter(|m| differs(m)).collect();
                differing.extend(page.changed.into_iter().map(|(_, m)| m).filter(|m| differs(m)));
                if !differing.is_empty() {
                    self.keep_changes(&token, &differing);
                }
                self.note_unsettled(&token, &page.unsettled);
            }
        }
    }
}
