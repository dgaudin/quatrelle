// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What was shared in a room, by kind ([`Job::Shared`]): the newest of each
//! (`…/share/overview`), then a page of one (`…/share`). Asked when the user looks, answered in
//! the same turn, never asked again by itself, and nothing of it goes to the copy.
//!
//! What is hostile here: the lists are the server's. An answer is read for a few MiB at most, a
//! kind that isn't known is left out, each message is read as any other of the room ([`message_of`])
//! and one deleted, or that is only a line of the room's life, isn't something shared. Where the
//! next page goes on from is the server's to say, but always further back: one that says the same
//! place twice ends the list. The log says a status, never a name, a token or a kind.
//!
//! [`Job::Shared`]: quatrelle_model::pim::talk::Job::Shared

use std::collections::BTreeMap;

use quatrelle_model::pim::talk::{SHARED_BODY, SHARED_FIRST, SHARED_FIRST_BODY, SHARED_PAGE, SHARED_READ, SharedAnswer, SharedKind};
use quatrelle_model::pim::teams::{ChatMessage, MessageKind};
use serde_json::Value;

use super::super::messages::message_of;
use super::super::{WITHIN, chat_path, int, ocs_data, text};
use super::*;

/// What the log calls both requests.
const WHAT: &str = "talk shares";
/// What a room whose lobby is closed to the user (412) is said to be; the interface's words.
const LOBBY: &str = "Waiting room: only moderators come in";
/// The system message a thing shared may come as.
const OBJECT_SHARED: &str = "object_shared";

/// A list of messages as the server gave it: those kept, how many came, and the lowest number read.
struct Listed {
    messages: Vec<ChatMessage>,
    given: usize,
    lowest: Option<i64>,
}

/// The messages of a list (an object by number, or an array) for room `token`: the `most` newest
/// numbers read, each once, the newest first.
fn listed_messages(v: &Value, token: &str, most: usize) -> Listed {
    let mut all: BTreeMap<i64, &Value> = BTreeMap::new();
    let items: Vec<&Value> = match v {
        Value::Object(o) => o.values().collect(),
        Value::Array(a) => a.iter().collect(),
        _ => Vec::new(),
    };
    let given = items.len();
    for m in items {
        let id = int(m.get("id"));
        if id > 0 {
            all.entry(id).or_insert(m);
        }
    }
    let newest: Vec<(i64, &Value)> = all.into_iter().rev().take(most).collect();
    Listed { given, lowest: newest.last().map(|(id, _)| *id), messages: newest.into_iter().filter_map(|(_, m)| shared_one(token, m)).collect() }
}

/// One thing shared: a message that is still there. An object put in the room is someone's
/// message, however the server names it; any other system message shares nothing.
fn shared_one(token: &str, v: &Value) -> Option<ChatMessage> {
    let mut m = message_of(token, v)?;
    if m.kind == MessageKind::System && text(v.get("systemMessage")) == OBJECT_SHARED {
        m.kind = MessageKind::Message;
    }
    (m.kind == MessageKind::Message && m.deleted.is_none()).then_some(m)
}

/// Where the page after this one goes on from: what the server says (`X-Chat-Last-Given`), never
/// past the lowest number read (more may have come than was read). None when nothing came, when a
/// server that says nothing gave less than a page, or when it isn't further back than `before`.
fn next_of(listed: &Listed, said: Option<i64>, before: Option<i64>) -> Option<i64> {
    let lowest = listed.lowest?;
    let cut = listed.given > SHARED_READ;
    let next = match said {
        Some(said) if !cut => said.min(lowest),
        Some(_) => lowest,
        None if listed.given >= SHARED_PAGE => lowest,
        None => return None,
    };
    (next > 0 && before.is_none_or(|b| next < b)).then_some(next)
}

/// The newest messages of each kind of a `…/share/overview` answer for room `token`, within the
/// bounds of the model. A fuzz target.
pub fn overview_of(body: &[u8], token: &str) -> Result<SharedAnswer, NextcloudError> {
    let data = ocs_data(body)?;
    let kinds = SharedKind::ALL
        .into_iter()
        .filter_map(|kind| Some((kind, listed_messages(data.get(kind.code())?, token, SHARED_FIRST).messages)))
        .filter(|(_, messages)| !messages.is_empty())
        .collect();
    Ok(SharedAnswer { kinds, next: None })
}

/// The messages of a `…/share` answer for room `token` (an object by id, or an array), the newest
/// first, within the bounds of the model. A fuzz target.
pub fn shared_of(body: &[u8], token: &str) -> Result<Vec<ChatMessage>, NextcloudError> {
    Ok(listed_messages(&ocs_data(body)?, token, SHARED_READ).messages)
}

impl Nextcloud {
    /// What was shared in room `token`: the newest of each kind, or a page of `kind`, those before
    /// the message `before`.
    pub fn talk_shared(&self, token: &str, kind: Option<SharedKind>, before: Option<i64>) -> Result<SharedAnswer, NextcloudError> {
        let chat = chat_path(token)?;
        let before = before.filter(|id| *id > 0);
        let (first, page) = (SHARED_FIRST.to_string(), SHARED_PAGE.to_string());
        let known = before.map(|id| id.to_string());
        // As for the pinned: looking at a list never says the user is in front of the room.
        let mut fields = vec![("noStatusUpdate", "1")];
        let asked = match kind {
            None => {
                fields.push(("limit", &first));
                self.ocs_small("GET", &format!("{chat}/share/overview"), &fields, WITHIN, WHAT, SHARED_FIRST_BODY)
            }
            Some(kind) => {
                fields.extend([("objectType", kind.code()), ("limit", page.as_str())]);
                fields.extend(known.as_deref().map(|id| ("lastKnownMessageId", id)));
                self.ocs_small("GET", &format!("{chat}/share"), &fields, WITHIN, WHAT, SHARED_BODY)
            }
        };
        let a = match asked {
            Err(NextcloudError::Refused { status: 404, .. }) => return Err(NextcloudError::Gone),
            a => a?,
        };
        match (a.status, kind) {
            (412, _) => Err(NextcloudError::Failed(LOBBY.into())),
            // Nothing (more) of it.
            (304, _) => Ok(SharedAnswer::default()),
            (_, None) => overview_of(&a.body, token),
            (_, Some(kind)) => {
                let listed = listed_messages(&ocs_data(&a.body)?, token, SHARED_READ);
                let said = a.header("X-Chat-Last-Given").and_then(|v| v.trim().parse::<i64>().ok()).filter(|n| *n > 0);
                let next = next_of(&listed, said, before);
                // Nothing at or after `before` was asked for.
                let messages = listed.messages.into_iter().filter(|m| before.is_none_or(|b| m.id.parse::<i64>().is_ok_and(|id| id < b))).collect();
                Ok(SharedAnswer { kinds: vec![(kind, messages)], next })
            }
        }
    }
}

impl Worker {
    /// What was shared in `room` (a token or a row's id): the newest of each kind, or a page of
    /// `kind`, those before the message `before`.
    pub(in super::super) fn shared_job(&mut self, room: &str, ask: u64, kind: Option<SharedKind>, before: Option<i64>) {
        let account = self.account.clone();
        let Some(token) = token_of(room) else {
            let result = Err("That conversation can't be used".into());
            return self.emit(Event::SharedCame { account, room: room.to_string(), ask, kind, result });
        };
        let result = if self.rooms.contains_key(&token) {
            self.asking().and_then(|n| match n.talk_shared(&token, kind, before) {
                Ok(answer) => {
                    self.succeeded();
                    Ok(answer)
                }
                Err(e) => {
                    self.trouble_unless_refused(&e);
                    Err(e.to_string())
                }
            })
        } else {
            Err(NextcloudError::Gone.to_string())
        };
        self.emit(Event::SharedCame { account, room: token, ask, kind, result });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(given: usize, lowest: Option<i64>) -> Listed {
        Listed { messages: Vec::new(), given, lowest }
    }

    /// Each page is further back than the one before: a server that repeats itself ends the list.
    #[test]
    fn the_next_page_is_always_further_back() {
        assert_eq!(next_of(&listed(3, Some(5)), Some(5), Some(9)), Some(5));
        // The server left out some of what it looked at.
        assert_eq!(next_of(&listed(3, Some(5)), Some(2), Some(9)), Some(2));
        assert_eq!(next_of(&listed(3, Some(5)), Some(5), Some(5)), None, "the same place again");
        assert_eq!(next_of(&listed(3, Some(50)), Some(60), Some(9)), None, "back up the list");
        assert_eq!(next_of(&listed(0, None), Some(4), Some(9)), None, "nothing came");
        // It says a place above what it gave: from the lowest given.
        assert_eq!(next_of(&listed(3, Some(5)), Some(i64::MAX), None), Some(5));
        // It says nothing: a full page may have more before it.
        assert_eq!(next_of(&listed(3, Some(5)), None, None), None);
        assert_eq!(next_of(&listed(SHARED_PAGE, Some(5)), None, None), Some(5));
        // More came than was read: the rest is asked again, not skipped.
        assert_eq!(next_of(&listed(SHARED_READ + 1, Some(50)), Some(5), None), Some(50));
    }
}
