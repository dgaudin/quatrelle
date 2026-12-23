// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is written in the fake's spaces: a message posted, to a space or to someone (whose conversation
//! it makes if there is none), with a file or not; changed, deleted.

use serde_json::{Value, json};

use super::super::Reply;
use super::{Ask, Chat, Space, gone, id};
use crate::fakes::fake_graph::rfc3339;

impl Chat {
    /// The answer to a request that writes; `None`: it's another one.
    pub(super) fn written(&mut self, ask: &Ask) -> Option<Reply> {
        Some(match (ask.method, ask.what, ask.one) {
            ("POST", "messages", None) => {
                if self.cut > 0 {
                    self.cut -= 1;
                    return Some(Reply { lost: true, ..(500, Value::Null).into() });
                }
                let (body, file) = parts(ask);
                self.post(&body, file.map(|name| format!("{}/contents/{}", ask.base, id("CONTENT", &name))))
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

    /// The space a message goes to; one is made for someone no conversation is with.
    fn goes_to(&mut self, body: &Value) -> Option<usize> {
        if let Some(room) = body["roomId"].as_str() {
            return self.spaces.iter().position(|s| s.id == room);
        }
        let is = |m: &Value| match (body["toPersonId"].as_str(), body["toPersonEmail"].as_str()) {
            (Some(id), _) => m["personId"] == id || m["id"] == id,
            (_, Some(address)) => m["personEmail"] == address || m["emails"][0] == address,
            _ => false,
        };
        if let Some(i) = self.spaces.iter().position(|s| s.kind == "direct" && s.members.iter().any(is)) {
            return Some(i);
        }
        let them = self.people.iter().find(|p| is(p))?.clone();
        let name = format!("direct-{}", self.spaces.len());
        let mut s = Space::new(&name, "direct", them["displayName"].as_str().unwrap_or_default(), self.clock);
        s.members = [&them, &self.me]
            .map(|p| json!({"id": id("MEMBERSHIP", &name), "personId": p["id"], "personDisplayName": p["displayName"], "personEmail": p["emails"][0], "personOrgId": p["orgId"]}))
            .to_vec();
        self.spaces.push(s);
        Some(self.spaces.len() - 1)
    }

    fn post(&mut self, body: &Value, file: Option<String>) -> Reply {
        let Some(i) = self.goes_to(body) else {
            return gone();
        };
        let Some(room) = self.spaces.get(i).map(|s| s.id.clone()) else { return gone() };
        self.posted += 1;
        let mut m = json!({
            "id": id("MESSAGE", &format!("posted-{}", self.posted)),
            "roomId": room, "personId": self.me["id"], "created": rfc3339(self.clock)
        });
        say(&mut m, body);
        if let Some(file) = file {
            m["files"] = json!([file]);
        }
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
            say(m, body);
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

/// The words of a message, by what was sent: plain, or Markdown with whom it mentions.
fn say(m: &mut Value, body: &Value) {
    for form in ["text", "markdown", "mentionedPeople", "mentionedGroups"] {
        if let Some(fields) = m.as_object_mut() {
            fields.remove(form);
        }
    }
    let Some(markdown) = body["markdown"].as_str() else {
        m["text"] = body["text"].clone();
        return;
    };
    m["markdown"] = json!(markdown);
    let named = |one: &str| one.split(['|', '>']).next().map(str::to_string);
    let people: Vec<String> = markdown.split("<@personId:").skip(1).filter_map(named).collect();
    if !people.is_empty() {
        m["mentionedPeople"] = json!(people);
    }
    if markdown.contains("<@all>") {
        m["mentionedGroups"] = json!(["all"]);
    }
}

/// What a request to post says, and the name of its file: JSON, or a form of several parts.
fn parts(ask: &Ask) -> (Value, Option<String>) {
    if !ask.body.starts_with(b"--") {
        return (ask.json(), None);
    }
    let text = String::from_utf8_lossy(ask.body);
    let boundary = text.lines().next().unwrap_or_default().to_string();
    let (mut said, mut file) = (json!({}), None);
    for part in text.split(&boundary) {
        let Some((head, body)) = part.split_once("\r\n\r\n") else { continue };
        let of = |name: &str| head.split_once(&format!("{name}=\"")).and_then(|(_, rest)| rest.split('"').next()).map(str::to_string);
        match (of(" filename"), of(" name")) {
            (Some(name), _) => file = Some(name),
            (None, Some(name)) => said[name] = json!(body.strip_suffix("\r\n").unwrap_or(body)),
            _ => {}
        }
    }
    (said, file)
}
