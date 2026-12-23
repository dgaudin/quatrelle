// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The files of the fake's messages.

use serde_json::Value;

use super::super::Reply;
use super::{Ask, Chat, not_yet};

impl Chat {
    /// The answer to a request about a file; `None`: it's another one.
    pub(super) fn contents(&mut self, ask: &Ask) -> Option<Reply> {
        match (ask.method, ask.what, ask.one) {
            ("HEAD", "contents", Some(_)) => Some(Reply { headers: self.file.1.clone(), ..(self.file.0, Value::Null).into() }),
            ("GET", "contents", Some(_)) => Some(not_yet()),
            _ => None,
        }
    }
}
