// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The fake's delta queries (`/messages/delta`, issue #460): a round says what changed in a
//! folder since the round its link came from, as Graph does: messages new or changed (each
//! whole), those gone (`@removed`), in pages, ending with the link to ask next. What a round saw
//! is kept, and compared with the folder as it is now: every change shows, however it was made.

use std::collections::HashMap;

use super::*;

/// What a round saw of its folder: its messages as it said them, by id, and what it was asked
/// (its folder, from when on, with which of the extended properties): its link asks the same.
pub(super) struct Seen {
    folder: String,
    since: Option<String>,
    verbs: bool,
    kinds: bool,
    sorts: bool,
    messages: HashMap<String, Value>,
}

impl Data {
    /// `GET …/mailFolders/{id}/messages/delta`: a first round (`$filter=receivedDateTime ge`,
    /// the only one Graph takes), a round from a delta link (`$deltatoken`), or a round's next
    /// page (`$skiptoken`); pages of 50 at most (Graph's own are of 10, and a bigger one is asked
    /// with `odata.maxpagesize`).
    pub(super) fn delta(&mut self, id: &str, path: &str, query: &str, base: &str) -> (u16, Vec<u8>, &'static str) {
        let err = |status: u16, code: &str, message: &str| {
            (status, json!({"error": {"code": code, "message": message}}).to_string().into_bytes(), "application/json")
        };
        let param = |k: &str| query.split('&').find_map(|kv| kv.strip_prefix(&format!("{k}=")).map(str::to_string));
        if self.delta_refused {
            return err(400, "BadRequest", "Unsupported query.");
        }
        if let Some(page) = param("$skiptoken") {
            return self.delta_page(&page, path, base);
        }
        let Some(folder) = self.resolve(id) else {
            return err(404, "ErrorItemNotFound", "Not found.");
        };
        let (since, verbs, kinds, sorts, before) = match param("$deltatoken") {
            Some(token) => {
                if std::mem::take(&mut self.delta_gone) {
                    let status = self.delta_gone_status.unwrap_or(410);
                    return err(status, "SyncStateNotFound", "The sync state generation is not found.");
                }
                let Some(seen) = token.parse::<usize>().ok().and_then(|n| self.delta_seen.get(n)) else {
                    return err(400, "SyncStateInvalid", "The delta token is not valid.");
                };
                if seen.folder != folder {
                    return err(400, "BadRequest", "The delta link is for another folder.");
                }
                self.asked_votes = seen.kinds;
                (seen.since.clone(), seen.verbs, seen.kinds, seen.sorts, Some(seen.messages.clone()))
            }
            None => {
                let since =
                    param("$filter").map(|f| crate::oauth::unpct(&f)).and_then(|f| f.strip_prefix("receivedDateTime ge ").map(str::to_string));
                if param("$orderby").is_some() || param("$search").is_some() {
                    return err(400, "BadRequest", "A delta query in an order, or searched.");
                }
                (since, self.asked_verbs, self.asked_kinds, self.sorting.asked, None)
            }
        };
        // Its link asks the same properties: the pages of a round say them as its first did.
        self.asked_verbs = verbs;
        self.asked_kinds = kinds;
        self.sorting.asked = sorts;
        // Named with the kinds, always.
        self.options.asked = kinds;
        let now: HashMap<String, Value> = self
            .messages
            .iter()
            .filter(|m| m.folder == folder && since.as_ref().is_none_or(|s| m.received.as_str() >= s.as_str()))
            .map(|m| (m.id.clone(), self.message_json(m)))
            .collect();
        let before = before.unwrap_or_default();
        let mut said: Vec<Value> = now.iter().filter(|(id, m)| before.get(*id) != Some(*m)).map(|(_, m)| m.clone()).collect();
        // Newest first, so a test can tell; Graph says them in no order of its own.
        said.sort_by(|a, b| b["receivedDateTime"].as_str().cmp(&a["receivedDateTime"].as_str()));
        let mut gone: Vec<&String> = before.keys().filter(|id| !now.contains_key(*id)).collect();
        gone.sort();
        said.extend(gone.into_iter().map(|id| json!({"id": id, "@removed": {"reason": "deleted"}})));
        // A flood of changes, once, as a rule that emptied the folder would say.
        let flood = std::mem::take(&mut self.delta_flood);
        for i in 0..flood {
            said.push(json!({"id": format!("flood{i}"), "@removed": {"reason": "deleted"}}));
        }
        self.delta_seen.push(Seen { folder, since, verbs, kinds, sorts, messages: now });
        let link = format!("{base}{path}?$deltatoken={}", self.delta_seen.len() - 1);
        self.delta_pages.push((said, link));
        self.delta_page(&format!("{}-0", self.delta_pages.len() - 1), path, base)
    }

    /// The rounds being read are forgotten: their next pages are no longer known.
    pub fn forget_rounds(&mut self) {
        self.delta_pages.clear();
    }

    /// A page of a delta round being read (`$skiptoken`: the round, and how far into it).
    fn delta_page(&mut self, page: &str, path: &str, base: &str) -> (u16, Vec<u8>, &'static str) {
        let err = |status: u16, code: &str, message: &str| {
            (status, json!({"error": {"code": code, "message": message}}).to_string().into_bytes(), "application/json")
        };
        let at = page.split_once('-').and_then(|(round, at)| Some((round.parse::<usize>().ok()?, at.parse::<usize>().ok()?)));
        let Some((said, link)) = at.and_then(|(round, _)| self.delta_pages.get(round)) else {
            return err(400, "BadRequest", "The skip token is not valid.");
        };
        let (round, from) = at.unwrap_or_default();
        if self.delta_stops_at.is_some_and(|n| from >= n) {
            return err(500, "InternalServerError", "Stopped here.");
        }
        let size = self
            .cur_prefer
            .split(',')
            .filter_map(|p| p.trim().strip_prefix("odata.maxpagesize=")?.parse::<usize>().ok())
            .next()
            .unwrap_or(10)
            .clamp(1, 50);
        let mut v = json!({ "value": said.iter().skip(from).take(size).cloned().collect::<Vec<_>>() });
        if from + size < said.len() {
            v["@odata.nextLink"] = json!(format!("{base}{path}?$skiptoken={round}-{}", from + size));
        } else {
            v["@odata.deltaLink"] = json!(link);
        }
        (200, v.to_string().into_bytes(), "application/json")
    }
}
