// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Nextcloud's unified search (`search/providers/<id>/search`): the providers
//! `talk-message` (every conversation) and `talk-message-current` (the one `from=/call/<token>`
//! names). A hit matches when its title or its line holds the `term`, whatever the case; the page
//! is `limit` hits from the `cursor`, which is an offset written as a string (`null` on the last
//! page). With [`Search::provider_missing`] the provider isn't there: a 404. It only reads: the
//! fake notes every request it is sent, and a test says none was a write.

use super::*;

/// The search providers' path.
const PROVIDERS: &str = "/ocs/v2.php/search/providers/";

/// A message the search can find, as Talk's provider writes it (the attributes are strings).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FakeHit {
    pub token: String,
    pub message: i64,
    /// `users`, `guests`, `federated_users`, …
    pub actor_type: String,
    pub actor_id: String,
    pub title: String,
    pub subline: String,
    /// Seconds since 1970.
    pub timestamp: i64,
}

impl FakeHit {
    fn json(&self, base: &str) -> Value {
        json!({
            "thumbnailUrl": "", "title": self.title, "subline": self.subline, "icon": "icon-talk", "rounded": true,
            "resourceUrl": format!("{base}/call/{}#message_{}", self.token, self.message),
            "attributes": {
                "conversation": self.token, "messageId": self.message.to_string(), "actorType": self.actor_type,
                "actorId": self.actor_id, "timestamp": self.timestamp.to_string(),
            },
        })
    }
}

/// What the fake keeps of the search.
#[derive(Clone, Debug, Default)]
pub struct Search {
    /// What it can find, in the order it says it.
    pub hits: Vec<FakeHit>,
    /// The server has no such provider: a 404.
    pub provider_missing: bool,
}

impl Data {
    /// Whether this path is a search provider's.
    pub(super) fn is_search(path: &str) -> bool {
        path.starts_with(PROVIDERS)
    }

    /// A call to a search provider.
    pub(super) fn search_call(&mut self, method: &str, path: &str, target: &str) -> (u16, Value) {
        let rest = path.strip_prefix(PROVIDERS).unwrap_or_default();
        let Some(provider) = rest.strip_suffix("/search") else { return ocs(404, json!({})) };
        if method != "GET" {
            return ocs(405, json!({}));
        }
        if self.search.provider_missing || !matches!(provider, "talk-message" | "talk-message-current") {
            return ocs(404, json!({}));
        }
        let sent = talk::params(target, b"");
        let get = |name: &str| sent.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
        let term = get("term").unwrap_or_default().to_lowercase();
        let only = match (provider, get("from").and_then(|f| f.strip_prefix("/call/"))) {
            ("talk-message-current", Some(token)) => Some(token),
            ("talk-message-current", None) => return ocs(400, json!({"message": "from is needed"})),
            _ => None,
        };
        let found: Vec<&FakeHit> = self
            .search
            .hits
            .iter()
            .filter(|h| only.is_none_or(|t| h.token == t))
            .filter(|h| h.title.to_lowercase().contains(&term) || h.subline.to_lowercase().contains(&term))
            .collect();
        let from = get("cursor").and_then(|c| c.parse::<usize>().ok()).unwrap_or(0);
        let limit = get("limit").and_then(|n| n.parse::<usize>().ok()).unwrap_or(5).max(1);
        let page: Vec<Value> = found.iter().skip(from).take(limit).map(|h| h.json(&self.base)).collect();
        let next = from.saturating_add(limit);
        let cursor = if next < found.len() { Value::String(next.to_string()) } else { Value::Null };
        ocs(200, json!({"name": "Messages", "isPaginated": true, "entries": page, "cursor": cursor}))
    }
}

impl Server {
    /// A message the search can find.
    pub fn add_hit(&self, hit: FakeHit) {
        self.data.lock().unwrap().search.hits.push(hit);
    }

    /// The server has no provider of message search (a 404), or has it again.
    pub fn set_search_missing(&self, on: bool) {
        self.data.lock().unwrap().search.provider_missing = on;
    }
}
