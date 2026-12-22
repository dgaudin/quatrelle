// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Nextcloud's directory (`core/autocomplete/get`): the people, groups and teams a test
//! puts there, looked for as Talk's own window asks.

use super::*;

/// The route of the directory's search.
pub(super) const AUTOCOMPLETE: &str = "/ocs/v2.php/core/autocomplete/get";

/// An entry of the directory, as the server writes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FakeEntry {
    /// `users`, `groups`, `circles`, `emails` or `remotes`.
    pub source: String,
    pub id: String,
    pub label: String,
    pub subline: String,
}

/// What the fake keeps of the directory.
#[derive(Clone, Debug, Default)]
pub struct Directory {
    pub entries: Vec<FakeEntry>,
}

impl Data {
    /// A search of the directory, its parameters in `target`. A call for Talk that doesn't name
    /// the conversation is an error of the server's, as it is on a real one.
    pub(super) fn directory_call(&mut self, method: &str, target: &str) -> (u16, Value) {
        let sent = talk::params(target, b"");
        let get = |name: &str| sent.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str()).unwrap_or_default();
        if method != "GET" {
            return ocs(405, json!({}));
        }
        if get("itemType") == "call" && get("itemId").is_empty() {
            return ocs(500, json!({}));
        }
        let most = get("limit").parse().unwrap_or(10);
        let search = get("search").to_lowercase();
        let found: Vec<Value> = self
            .directory
            .entries
            .iter()
            .filter(|e| e.label.to_lowercase().contains(&search))
            .take(most)
            .map(|e| json!({"id": e.id, "label": e.label, "source": e.source, "subline": e.subline, "status": "", "icon": ""}))
            .collect();
        ocs(200, json!(found))
    }
}
