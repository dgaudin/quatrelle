// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is written in the fake's spaces: a message posted, changed, deleted.

use serde_json::{Value, json};

use super::super::Reply;
use super::{Ask, Chat, gone, id, not_yet};
use crate::fakes::fake_graph::rfc3339;

impl Chat {
    /// The answer to a request that writes; `None`: it's another one.
    pub(super) fn written(&mut self, ask: &Ask) -> Option<Reply> {
        Some(match (ask.method, ask.what, ask.one) {
            ("POST", "messages", None) => {
                let body = ask.json();
                // To a person, whose conversation it makes; or with a file, in several parts.
                if body["roomId"].is_null() { not_yet() } else { self.post(&body) }
            }
            ("PUT", "messages", Some(one)) => self.change(one, &ask.json()),
            ("DELETE", "messages", Some(one)) => self.delete(one),
            _ => return None,
        })
    }

    /// Something done in the space at `i`: its answer, or none when it's to be lost.
    fn did(&mut self, i: usize, gesture: &'static str, answer: (u16, Value)) -> Reply {
        self.clock += 1000;
        if let Some(s) = self.spaces.get_mut(i) {
            if self.moves.contains(&gesture) {
                s.at = self.clock;
            }
            self.done.push((gesture, s.id.clone()));
        }
        Reply { lost: self.lost.take_if(|l| *l == gesture).is_some(), ..answer.into() }
    }

    fn holder(&self, message: &str) -> Option<usize> {
        self.spaces.iter().position(|s| s.messages.iter().any(|m| m["id"] == message))
    }

    fn post(&mut self, body: &Value) -> Reply {
        let Some(i) = self.spaces.iter().position(|s| s.id == body["roomId"]) else {
            return gone();
        };
        self.posted += 1;
        let mut m = json!({
            "id": id("MESSAGE", &format!("posted-{}", self.posted)),
            "roomId": body["roomId"], "text": body["text"], "personId": self.me["id"], "created": rfc3339(self.clock)
        });
        let reply = !body["parentId"].is_null();
        if reply {
            m["parentId"] = body["parentId"].clone();
        }
        if let Some(s) = self.spaces.get_mut(i) {
            s.messages.insert(0, m.clone());
            if let Some(theirs) = self.meanwhile.take() {
                s.messages.insert(0, theirs);
            }
        }
        self.did(i, if reply { "reply" } else { "send" }, (200, m))
    }

    fn change(&mut self, message: &str, body: &Value) -> Reply {
        let Some(i) = self.holder(message) else {
            return gone();
        };
        let at = rfc3339(self.clock);
        let mut changed = Value::Null;
        for m in self.spaces.get_mut(i).into_iter().flat_map(|s| &mut s.messages).filter(|m| m["id"] == message) {
            m["text"] = body["text"].clone();
            m["updated"] = json!(at);
            changed = m.clone();
        }
        self.did(i, "edit", (200, changed))
    }

    fn delete(&mut self, message: &str) -> Reply {
        let Some(i) = self.holder(message) else {
            return gone();
        };
        if let Some(s) = self.spaces.get_mut(i) {
            s.messages.iter_mut().filter(|m| m["id"] == message).for_each(|m| m["deleted"] = json!(true));
            s.messages.retain(|m| self.lingers || m["deleted"].is_null());
        }
        self.did(i, "delete", (204, Value::Null))
    }
}
