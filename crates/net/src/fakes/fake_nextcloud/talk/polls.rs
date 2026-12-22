// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Nextcloud's polls (`…/api/v1/poll/<token>…`), in the rooms of its Talk chat.

use super::*;

/// What the fake keeps of the polls.
#[derive(Clone, Debug, Default)]
pub struct Polls {
    /// The polls, with the token of their room.
    pub all: Vec<(String, FakePoll)>,
}

/// A poll as the fake keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FakePoll {
    pub id: i64,
    /// The account that made it.
    pub author: String,
    pub question: String,
    pub options: Vec<String>,
    /// `resultMode`: 0 public, 1 anonymous.
    pub result_mode: i64,
    /// 0: no limit.
    pub max_votes: u32,
    pub closed: bool,
    /// Who voted, and for which answers (from 0).
    pub votes: Vec<(String, Vec<u32>)>,
}

impl Data {
    /// A call about the polls of room `token`: `rest` is the path after the token, `body` the
    /// request's own (JSON).
    pub(super) fn poll_call(&mut self, method: &str, token: &str, rest: &[&str], _body: &[u8]) -> (u16, Value) {
        if self.lacks("talk-polls") || !self.chat.rooms.iter().any(|r| r.token == token && !r.gone) {
            return ocs(404, json!({}));
        }
        match (method, rest) {
            ("GET" | "POST" | "DELETE", [id]) if !self.chat.polls.all.iter().any(|(t, p)| t == token && p.id.to_string() == *id) => {
                rooms::error(404, "poll")
            }
            _ => ocs(405, json!({})),
        }
    }
}
