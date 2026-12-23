// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the fake Nextcloud's rooms share, by kind: the first of each (`…/share/overview`), then a
//! page of one (`…/share`, its `objectType` another than `pinned`, which is `pins.rs`'s). Coupled to
//! the feature `rich-object-list-media`; the links, to `shared-items-link` (Talk 26).
//!
//! A message's kind is read off what it holds, as Talk sorts them when they are sent. One deleted
//! or expired is in no list.

use super::*;

/// The kinds the first look has, in Talk's order.
const KINDS: [&str; 10] = ["media", "file", "audio", "voice", "recording", "link", "location", "deckcard", "poll", "other"];

/// How the fake lists what is shared.
#[derive(Clone, Debug, Default)]
pub struct SharedLists {
    /// The next list is answered with this status.
    pub refuse_next: Option<u16>,
}

/// The kind a message is listed under; none for one that shares nothing.
fn kind_of(m: &Message) -> Option<&'static str> {
    if m.deleted {
        return None;
    }
    if m.voice {
        return Some("voice");
    }
    let shared = m.parameters.as_object().and_then(|all| all.iter().find(|(key, _)| !key.starts_with("mention") && *key != "actor"));
    let Some((_, object)) = shared else { return m.text.contains("https://").then_some("link") };
    let mime = object["mimetype"].as_str().unwrap_or_default();
    Some(match object["type"].as_str().unwrap_or_default() {
        "file" if mime.starts_with("image/") || mime.starts_with("video/") => "media",
        "file" if mime.starts_with("audio/") => "audio",
        "file" => "file",
        "geo-location" => "location",
        "deck-card" => "deckcard",
        "talk-poll" => "poll",
        _ => "other",
    })
}

impl Data {
    /// `GET …/chat/<token>/share/overview` of the room at `at`: up to `limit` (1 to 20, 7) messages
    /// of each kind, the newest first; a kind with none is an empty list.
    pub(super) fn share_overview(&mut self, at: usize, sent: &[(String, String)]) -> (u16, Value) {
        if let Some(no) = self.no_list(at) {
            return no;
        }
        let limit = field(sent, "limit").and_then(|n| n.parse::<usize>().ok()).unwrap_or(7);
        if !(1..=20).contains(&limit) {
            return ocs(400, json!({}));
        }
        let all: serde_json::Map<String, Value> = KINDS
            .iter()
            .map(|kind| (kind.to_string(), json!(self.shares(at, kind, 0, limit).into_iter().map(|(_, m)| m).collect::<Vec<_>>())))
            .collect();
        ocs(200, Value::Object(all))
    }

    /// `GET …/chat/<token>/share?objectType=…` of the room at `at`: up to `limit` (1 to 200, 100)
    /// messages of the kind before `lastKnownMessageId`, by number, the lowest in
    /// `X-Chat-Last-Given`.
    pub(super) fn share_items(&mut self, at: usize, sent: &[(String, String)]) -> (u16, Value) {
        if let Some(no) = self.no_list(at) {
            return no;
        }
        let number = |name: &str| field(sent, name).and_then(|n| n.parse::<i64>().ok());
        let limit = usize::try_from(number("limit").unwrap_or(100).clamp(1, 200)).unwrap_or(100);
        let found = self.shares(at, field(sent, "objectType").unwrap_or_default(), number("lastKnownMessageId").unwrap_or(0), limit);
        if let Some((lowest, _)) = found.last() {
            self.headers_out.push(("X-Chat-Last-Given".into(), lowest.to_string()));
        }
        // PHP writes an empty object as a list.
        let by_number: serde_json::Map<String, Value> = found.into_iter().map(|(id, m)| (id.to_string(), m)).collect();
        ocs(200, if by_number.is_empty() { json!([]) } else { Value::Object(by_number) })
    }

    /// The messages of a kind before `before` (0: all), the newest first.
    fn shares(&self, at: usize, kind: &str, before: i64, limit: usize) -> Vec<(i64, Value)> {
        let Some(room) = self.chat.rooms.get(at) else { return Vec::new() };
        if kind == "link" && self.lacks("shared-items-link") {
            return Vec::new();
        }
        let now = self.now_seconds();
        let mut found: Vec<&Message> = room
            .messages
            .iter()
            .filter(|m| (before <= 0 || m.id < before) && (m.expires == 0 || m.expires > now) && kind_of(m) == Some(kind))
            .collect();
        found.sort_by_key(|m| std::cmp::Reverse(m.id));
        let off = self.chat.absent();
        found.into_iter().take(limit).map(|m| (m.id, room.said(m, &off))).collect()
    }

    /// Why a list isn't given, if it isn't.
    fn no_list(&mut self, at: usize) -> Option<(u16, Value)> {
        if self.lacks("rich-object-list-media") {
            return Some(ocs(404, json!({})));
        }
        if self.chat.rooms.get(at).is_none_or(|r| r.lobby && !r.moderated()) {
            return Some(ocs(412, json!({})));
        }
        self.chat.shared.refuse_next.take().map(|status| ocs(status, json!({})))
    }
}
