// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is read of the fake's spaces: them, their messages, their members, the people, by pages.

use serde_json::{Value, json};

use super::super::Reply;
use super::{Ask, Chat, Space, gone};

impl Chat {
    /// The answer to a request that reads; `None`: it's another one.
    pub(super) fn read(&mut self, ask: &Ask) -> Option<Reply> {
        if ask.method != "GET" {
            return None;
        }
        Some(match (ask.what, ask.one) {
            ("people", Some("me")) => (200, self.me.clone()).into(),
            // By a name's beginning, or an address: the directory searched.
            ("people", None) if ask.get("id").is_none() => {
                let begins = |p: &Value, name: &str| p["displayName"].as_str().is_some_and(|n| n.to_lowercase().starts_with(&name.to_lowercase()));
                let found = self.people.iter().filter(|p| match (ask.get("displayName"), ask.get("email")) {
                    (Some(name), _) => begins(p, &name),
                    (_, Some(address)) => p["emails"].as_array().is_some_and(|all| all.iter().any(|a| *a == address)),
                    _ => false,
                });
                let rows = found.cloned().collect();
                self.page(ask, rows, ask.number("max").unwrap_or(100))
            }
            ("people", None) => {
                let ids = ask.get("id").unwrap_or_default();
                let found: Vec<Value> = self.people.iter().filter(|p| ids.split(',').any(|i| p["id"] == i)).cloned().collect();
                (200, json!({"items": found, "notFoundIds": null})).into()
            }
            ("rooms", None) => {
                let mut order: Vec<&Space> = self.spaces.iter().collect();
                if ask.get("sortBy").as_deref() == Some("lastactivity") && !self.unsorted {
                    order.sort_by_key(|s| std::cmp::Reverse(s.at));
                }
                let rows = order.iter().map(|s| s.row()).collect();
                self.page(ask, rows, ask.number("max").unwrap_or(100).min(self.rooms_cap))
            }
            ("rooms", Some(one)) => self.spaces.iter().find(|s| s.id == one).map_or_else(gone, |s| (200, s.row()).into()),
            ("memberships", None) => match self.spaces.iter().find(|s| Some(&s.id) == ask.get("roomId").as_ref()) {
                None => gone(),
                Some(s) => self.page(ask, s.members.clone(), ask.number("max").unwrap_or(100)),
            },
            ("messages", None) => match self.spaces.iter().position(|s| Some(&s.id) == ask.get("roomId").as_ref()) {
                None => gone(),
                Some(i) => {
                    let mut rows = self.spaces.get(i).map(|s| s.messages.clone()).unwrap_or_default();
                    // Times are all written alike: they sort as text.
                    if let Some(before) = ask.get("before") {
                        rows.retain(|m| m["created"].as_str().is_some_and(|at| at < before.as_str()));
                    }
                    self.spaces.iter_mut().for_each(|s| s.messages.retain(|m| m["deleted"].is_null()));
                    self.page(ask, rows, ask.number("max").unwrap_or(50).min(self.messages_cap))
                }
            },
            ("messages", Some(one)) => {
                self.spaces.iter().flat_map(|s| &s.messages).find(|m| m["id"] == one).map_or_else(gone, |m| (200, m.clone()).into())
            }
            _ => return None,
        })
    }

    /// A page of `rows` from the request's cursor, with a `Link` to the next one when some are left.
    fn page(&self, ask: &Ask, rows: Vec<Value>, most: usize) -> Reply {
        let at = ask.number("cursor").unwrap_or(0);
        let end = at.saturating_add(most);
        let query: String = ask.query.split('&').filter(|kv| !kv.starts_with("cursor=")).map(|kv| format!("{kv}&")).collect();
        let (base, path) = (ask.base, ask.asked.split('?').next().unwrap_or_default());
        let link = self.link.clone().or_else(|| (end < rows.len()).then(|| format!("<{base}/{path}?{query}cursor={end}>; rel=\"next\"")));
        let mut reply = Reply::from((200, json!({"items": rows.iter().skip(at).take(most).collect::<Vec<_>>()})));
        reply.headers.extend(link.map(|link| ("Link".to_string(), link)));
        reply
    }
}
