// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The threads of a room in the copy: `threads/<token>.json`, those known ([`ThreadKept`]), each with
//! how far the user has seen it on this computer, which the server doesn't know. They go with their
//! room and with its history. As hostile as the rest of the file: a record under another's name is
//! passed over, a thread that can't be read is left out alone, and what is read is within the model's
//! bounds.

use std::collections::{BTreeMap, HashSet};

use quatrelle_model::pim::talk::{MAX_ROOMS, THREADS_KEPT, valid_token};
use quatrelle_model::pim::teams::{Fresh, ThreadSummary};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Copy, Result, json, refused};

/// The year 9999 ends there, in milliseconds.
const MAX_AT: i64 = 253_402_300_799_000;

/// A thread known of a room.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ThreadKept {
    /// As it is told, but `fresh`, which `last` and `seen` say.
    pub(crate) summary: ThreadSummary,
    /// The number of its last reply; 0: none is known.
    #[serde(default)]
    pub(crate) last: i64,
    /// The user has seen it up to this message.
    #[serde(default)]
    pub(crate) seen: i64,
    /// When its last reply expires, in milliseconds: its line goes then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) expires: Option<i64>,
}

impl ThreadKept {
    /// The thread as it is told.
    pub(crate) fn told(&self) -> ThreadSummary {
        ThreadSummary { fresh: if self.last > self.seen { Fresh::Some } else { Fresh::No }, ..self.summary.clone() }
    }

    /// Within the model's bounds; none without the number of a message for a root.
    fn bounded(self) -> Option<ThreadKept> {
        let mut summary = self.summary.bounded()?;
        summary.root.parse::<i64>().ok().filter(|n| *n > 0 && n.to_string() == summary.root)?;
        (summary.fresh, summary.last_at) = (Fresh::No, summary.last_at.clamp(0, MAX_AT));
        Some(ThreadKept { summary, last: self.last.max(0), seen: self.seen.max(0), expires: self.expires })
    }
}

/// The record of a room's threads.
#[derive(Serialize)]
struct Written<'a> {
    token: &'a str,
    threads: &'a [ThreadKept],
}

#[derive(Deserialize)]
struct Record {
    token: String,
    threads: Vec<Value>,
}

/// The key of a room's threads.
pub(super) fn threads_key(token: &str) -> String {
    format!("threads/{token}.json")
}

impl Copy {
    /// The threads of every room that has some, by its token.
    pub(crate) fn threads(&self) -> BTreeMap<String, Vec<ThreadKept>> {
        let mut names = self.names("threads");
        names.sort();
        let tokens = names.iter().filter_map(|n| n.strip_suffix(".json").filter(|t| valid_token(t)));
        tokens.take(MAX_ROOMS).map(|t| (t.to_string(), self.threads_in(t))).filter(|(_, all)| !all.is_empty()).collect()
    }

    fn threads_in(&self, token: &str) -> Vec<ThreadKept> {
        let Some(record) = self.read(&threads_key(token)).and_then(|b| serde_json::from_slice::<Record>(&b).ok()) else { return Vec::new() };
        if record.token != token {
            return Vec::new();
        }
        let mut seen = HashSet::new();
        let read = record.threads.into_iter().filter_map(|v| serde_json::from_value::<ThreadKept>(v).ok()?.bounded());
        read.filter(|k| seen.insert(k.summary.root.clone())).take(THREADS_KEPT).collect()
    }

    /// `threads` are those known of room `token`; none: its record goes.
    pub(crate) fn put_threads(&self, token: &str, threads: &[ThreadKept]) -> Result<()> {
        if !valid_token(token) {
            return Err(refused(&self.account, "a room without a usable token"));
        }
        if threads.is_empty() {
            return self.remove(&threads_key(token));
        }
        self.write(&[(threads_key(token), json("threads", &Written { token, threads })?)])
    }
}
