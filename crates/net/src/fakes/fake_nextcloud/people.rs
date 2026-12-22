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

impl FakeEntry {
    pub fn new(source: &str, id: &str, label: &str) -> FakeEntry {
        FakeEntry { source: source.into(), id: id.into(), label: label.into(), subline: String::new() }
    }

    /// The number `shareTypes[]` asks for this kind by.
    fn share_type(&self) -> &'static str {
        match self.source.as_str() {
            "users" => "0",
            "groups" => "1",
            "emails" => "4",
            "remotes" => "6",
            "circles" => "7",
            _ => "",
        }
    }
}

/// The kind an addition or a conversation's people name (`teams`, `federated_users`…), as the
/// directory writes it.
pub(super) fn in_directory(source: &str) -> &str {
    match source {
        "teams" => "circles",
        "federated_users" => "remotes",
        other => other,
    }
}

impl Data {
    /// A search of the directory, its parameters in `target`. A call for Talk that doesn't name
    /// the conversation is an error of the server's, as it is on a real one. Those of the kinds
    /// asked for (accounts, when none is) are found by their name; those in the conversation named
    /// are left out.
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
        let mut types: Vec<&str> = sent.iter().filter(|(k, _)| k == "shareTypes[]").map(|(_, v)| v.as_str()).collect();
        if types.is_empty() {
            types.push("0");
        }
        let room = self.chat.rooms.iter().find(|r| r.token == get("itemId"));
        let there = |e: &FakeEntry| room.is_some_and(|r| r.members.iter().any(|(kind, id, _)| in_directory(kind) == e.source && *id == e.id));
        let found: Vec<Value> = self
            .directory
            .entries
            .iter()
            .filter(|e| e.label.to_lowercase().contains(&search) && types.contains(&e.share_type()) && !there(e))
            .take(most)
            .enumerate()
            .map(|(i, e)| {
                // A status is an object for who has one, a text else.
                let status = if i % 2 == 0 { json!({"status": "away", "message": null, "icon": null, "clearAt": null}) } else { json!("") };
                json!({"id": e.id, "label": e.label, "source": e.source, "subline": e.subline, "status": status, "icon": "",
                    "shareWithDisplayNameUnique": e.id})
            })
            .collect();
        ocs(200, json!(found))
    }
}
