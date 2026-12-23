// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What Talk says of its threads, read as hostile JSON ([`threads_of`]): those of a room
//! (`…/chat/<token>/threads/recent`), one (`…/threads/<id>`), those the user follows
//! (`…/chat/subscribed-threads`).
//!
//! What is hostile here: everything. A thread is numbered by a whole number above 0 that fits (one
//! that doesn't is no thread, never another's number), its room is a token of Talk's pattern, its
//! first and its last message are its room's and its own, or none.

use std::collections::HashSet;

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::{FOLLOWED_PAGE, THREADS_ASKED, valid_token};
use quatrelle_model::pim::teams::{ChatMessage, MessageKind, NotifyLevel, ThreadSummary};
use serde_json::Value;

use super::super::messages::message_of;
use super::super::store::id_of;
use super::super::{Nextcloud, WITHIN, chat_path, count, millis, ocs_data, text};

/// A thread as Talk says it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadSaid {
    /// Its room's token.
    pub token: String,
    /// Within the model's bounds; `fresh` and `own` are for who knows what was seen, and who the user
    /// is.
    pub summary: ThreadSummary,
    /// Its first message as it is now, and its last one: the server may give neither.
    pub first: Option<ChatMessage>,
    pub last: Option<ChatMessage>,
    /// The number of its last reply, which may be known without the message; 0: it has none.
    pub last_id: i64,
}

/// The threads of an answer (a list, or one alone), in its order: each of a plain room and number,
/// once, at most [`FOLLOWED_PAGE`] of them. A fuzz target.
pub fn threads_of(body: &[u8]) -> Result<Vec<ThreadSaid>, NextcloudError> {
    Ok(given_of(body)?.1)
}

/// [`threads_of`], with how many threads the server gave, those left out as well.
fn given_of(body: &[u8]) -> Result<(usize, Vec<ThreadSaid>), NextcloudError> {
    let given: Vec<Value> = match ocs_data(body)? {
        Value::Array(all) => all,
        one if one.get("thread").is_some() => vec![one],
        // A list whose keys have a hole is written as an object.
        Value::Object(all) => all.into_iter().map(|(_, v)| v).collect(),
        _ => return Err(NextcloudError::Failed("Talk's answer has no threads".into())),
    };
    let mut seen = HashSet::new();
    let list = given.iter().filter_map(thread_of).filter(|t| seen.insert((t.token.clone(), t.summary.root.clone()))).take(FOLLOWED_PAGE).collect();
    Ok((given.len(), list))
}

/// A number above 0 that fits; anything else is none.
fn number(v: Option<&Value>) -> Option<i64> {
    v.and_then(Value::as_i64).filter(|n| *n > 0)
}

fn thread_of(v: &Value) -> Option<ThreadSaid> {
    let t = v.get("thread")?;
    let (id, token) = (number(t.get("id"))?, text(t.get("roomToken")));
    if !valid_token(token) {
        return None;
    }
    let root = id.to_string();
    // A message that says it is another room's, or another thread's, isn't this one's.
    let message = |key: &str| {
        let m = v.get(key).filter(|m| m.is_object() && ["", token].contains(&text(m.get("token"))))?;
        message_of(token, m).filter(|m| m.thread.as_ref().is_none_or(|t| t.root == root))
    };
    let first = message("first").filter(|m| m.id == root);
    let last = message("last").filter(|m| m.id != root && m.kind != MessageKind::System);
    let last_id = last.as_ref().map(id_of).or_else(|| number(t.get("lastMessageId")).filter(|n| *n != id)).unwrap_or(0);
    let from = last.as_ref().or(first.as_ref());
    let last_at = match millis(t.get("lastActivity")) {
        0 => from.map_or(0, |m| m.created),
        at => at,
    };
    let summary = ThreadSummary {
        root,
        title: Some(text(t.get("title")).to_string()),
        replies: count(t.get("numReplies")),
        last_at,
        last_from: from.map(|m| m.sender.clone()).unwrap_or_default(),
        last_line: last.as_ref().map(ChatMessage::plain_or_files).unwrap_or_default(),
        level: level_of(v.pointer("/attendee/notificationLevel")),
        ..ThreadSummary::default()
    }
    .bounded()?;
    Some(ThreadSaid { token: token.into(), summary, first, last, last_id })
}

/// How a thread tells of its replies: Talk's scale of the rooms. What isn't on it is as the room does.
fn level_of(v: Option<&Value>) -> NotifyLevel {
    match v.and_then(Value::as_i64) {
        Some(1) => NotifyLevel::All,
        Some(2) => NotifyLevel::Mentions,
        Some(3) => NotifyLevel::Never,
        _ => NotifyLevel::Default,
    }
}

impl Nextcloud {
    /// The threads of room `token` where something last came, at most [`THREADS_ASKED`]. Any refusal is
    /// the list's alone: it never says that the room is gone.
    pub fn talk_threads(&self, token: &str) -> Result<Vec<ThreadSaid>, NextcloudError> {
        let path = format!("{}/threads/recent", chat_path(token)?);
        let r = self.ocs("GET", &path, &[("limit", &THREADS_ASKED.to_string())], WITHIN)?;
        if r.status != 200 {
            return Err(NextcloudError::Refused { status: r.status, message: r.status.to_string() });
        }
        let mut list = threads_of(&r.body)?;
        list.retain(|t| t.token == token);
        list.truncate(THREADS_ASKED);
        Ok(list)
    }

    /// The thread `thread` of room `token`; one that isn't there is [`NextcloudError::ThreadGone`].
    pub fn talk_thread(&self, token: &str, thread: i64) -> Result<ThreadSaid, NextcloudError> {
        if thread <= 0 {
            return Err(NextcloudError::ThreadGone);
        }
        let r = match self.ocs("GET", &format!("{}/threads/{thread}", chat_path(token)?), &[], WITHIN) {
            Err(NextcloudError::Refused { status: 404, .. }) => return Err(NextcloudError::ThreadGone),
            r => r?,
        };
        if r.status != 200 {
            return Err(NextcloudError::Refused { status: r.status, message: r.status.to_string() });
        }
        let said = threads_of(&r.body)?.into_iter().find(|t| t.token == token && t.summary.root == thread.to_string());
        said.ok_or_else(|| NextcloudError::Failed("Talk's answer isn't about that thread".into()))
    }

    /// The threads the user follows, in every room, from the one at `offset`: how many the server gave,
    /// and those that can be read.
    pub(in super::super) fn talk_followed(&self, offset: usize) -> Result<(usize, Vec<ThreadSaid>), NextcloudError> {
        let fields = [("limit", FOLLOWED_PAGE.to_string()), ("offset", offset.to_string())];
        let fields: Vec<(&str, &str)> = fields.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let r = self.ocs("GET", "apps/spreed/api/v1/chat/subscribed-threads", &fields, WITHIN)?;
        if r.status != 200 {
            return Err(NextcloudError::Refused { status: r.status, message: r.status.to_string() });
        }
        given_of(&r.body)
    }
}
