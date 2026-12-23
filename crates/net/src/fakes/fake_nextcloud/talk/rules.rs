// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The settings of the fake Nextcloud's rooms their moderators change: guests, the password,
//! read-only, the waiting room, how long messages last, who writes to everyone, whom it is open to.
//! What a room is set to is in [`ChatRoom`]; each setting is coupled to its feature, but for the
//! guests and the password. The answers and refusals follow what Talk's API says of each: the room
//! as it is now, or a 400 whose `error` is a word.

use super::rooms::error;
use super::*;

/// How the fake takes a change of a room's settings.
#[derive(Clone, Debug, Default)]
pub struct RuleBook {
    /// The next change is answered with this status and this word (`error`), nothing changed.
    pub refuse_next: Option<(u16, &'static str)>,
    /// The settings its administrator imposes, by the last word of their path, and their value.
    pub forced: Vec<(&'static str, i64)>,
    /// The shortest password taken, in characters, and what is said of a shorter one (`message`).
    pub shortest: usize,
    pub too_short: String,
    /// Calls that go wrong, by method and last word of their path: each serves once, in order.
    pub mishaps: Vec<(&'static str, &'static str, Mishap)>,
}

/// What goes wrong with a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mishap {
    /// Nothing is done, and this is the status.
    Status(u16),
    /// Nothing is done, and the connection closes.
    Lost,
    /// It is done, and the connection closes.
    DoneThenLost,
    /// It is done, and the answer has no room.
    Blank,
    /// It is done, and the answer is about another room.
    AnotherRoom,
    /// It is done, and what answers in the server's place is a page.
    Page,
    /// It is done, and the answer is longer than what is read of one.
    Endless,
}

/// The feature a setting needs, by the path after the room's token; none: not a setting.
fn feature_of(method: &str, rest: &[&str]) -> Option<&'static str> {
    match (method, rest) {
        ("POST" | "DELETE", ["public"]) | ("PUT", ["password"]) => Some(""),
        ("PUT", ["read-only"]) => Some("read-only-rooms"),
        ("PUT", ["webinar", "lobby"]) => Some("webinary-lobby"),
        ("POST", ["message-expiration"]) => Some("message-expiration"),
        ("PUT", ["mention-permissions"]) => Some("mention-permissions"),
        ("PUT", ["listable"]) => Some("listable-rooms"),
        _ => None,
    }
}

impl Data {
    /// Whether this write is one of these settings: `rest` is the path after `…/v4/room/`.
    pub(super) fn is_rule_write(method: &str, rest: &str) -> bool {
        match rest.split('/').collect::<Vec<_>>().as_slice() {
            [token, what @ ..] => !token.is_empty() && feature_of(method, what).is_some(),
            [] => false,
        }
    }

    /// A change of a setting of room `token`, `rest` the path after it.
    pub(super) fn rule_call(&mut self, method: &str, token: &str, rest: &[&str], sent: &[(String, String)], _body: &[u8]) -> (u16, Value) {
        let Some(at) = self.chat.rooms.iter().position(|r| r.token == token && !r.gone) else { return ocs(404, json!({})) };
        if feature_of(method, rest).is_none_or(|f| self.lacks(f)) {
            return ocs(404, json!({}));
        }
        if !self.chat.rooms.get(at).is_some_and(ChatRoom::moderated) {
            return ocs(403, json!({}));
        }
        if let Some((status, why)) = self.chat.rules.refuse_next.take() {
            return error(status, why);
        }
        let what = rest.last().copied().unwrap_or_default();
        let mishap = self.chat.rules.mishaps.iter().position(|(m, w, _)| *m == method && *w == what).map(|i| self.chat.rules.mishaps.remove(i).2);
        match mishap {
            Some(Mishap::Status(status)) => return ocs(status, json!({})),
            Some(Mishap::Lost) => return (0, Value::Null),
            _ => {}
        }
        let answer = match self.rule_set(at, method, what, sent) {
            Ok(()) => ocs(200, self.chat.rooms.get(at).map_or(Value::Null, |r| r.json(None, &self.chat.absent()))),
            Err((status, said)) => return ocs(status, said),
        };
        match mishap {
            Some(Mishap::DoneThenLost) => (0, Value::Null),
            Some(Mishap::Blank) => ocs(200, json!([])),
            Some(Mishap::AnotherRoom) => ocs(200, ChatRoom::new("def456", "Another", 2).json(None, &self.chat.absent())),
            Some(Mishap::Page) => (200, Value::String("<html>".into())),
            Some(Mishap::Endless) => (200, Value::String(" ".repeat((1 << 20) + 1))),
            _ => answer,
        }
    }

    /// The setting made, or the refusal: its status and its data.
    fn rule_set(&mut self, at: usize, method: &str, what: &str, sent: &[(String, String)]) -> Result<(), (u16, Value)> {
        let refused = |why: &str| Err((400, json!({ "error": why })));
        let (now, creates) = (self.now_seconds(), !self.lacks("conversation-creation-password"));
        let needed = self.chat.force_passwords;
        let weak = |p: &str| p.chars().count() < self.chat.rules.shortest;
        let badly = |why: &str| Err((400, json!({"error": why, "message": self.chat.rules.too_short})));
        if let Some((_, value)) = self.chat.rules.forced.iter().find(|(w, _)| *w == what) {
            return Err((400, json!({"error": "forced", "forced": value})));
        }
        let Some(room) = self.chat.rooms.get_mut(at) else { return Err((404, json!({}))) };
        let number = |name: &str| field(sent, name).and_then(|n| n.parse::<i64>().ok());
        let group = matches!(room.kind, 2 | 3);
        let breakout = room.object.0 == "room";
        match what {
            "public" if breakout => return refused("breakout-room"),
            "public" if !group => return refused("type"),
            "public" | "listable" if room.attributes & 2 != 0 => return Err((403, json!({"error": "preserved"}))),
            "public" | "listable" if room.attributes & 4 != 0 => return refused("classified"),
            "public" if method == "DELETE" => (room.kind, room.password) = (2, String::new()),
            "public" => {
                // An older Talk reads no password here, and takes the room open without one.
                let password = field(sent, "password").filter(|_| creates).unwrap_or_default();
                if creates && ((needed && password.is_empty()) || (!password.is_empty() && weak(password))) {
                    return badly("password");
                }
                room.kind = 3;
                if !password.is_empty() {
                    room.password = password.into();
                }
            }
            "password" if room.kind != 3 => return refused("type"),
            "password" => match field(sent, "password").unwrap_or_default() {
                "" if !needed => room.password.clear(),
                p if p.is_empty() || weak(p) => return badly("value"),
                p => room.password = p.into(),
            },
            "read-only" if !group => return refused("type"),
            "read-only" => match number("state") {
                Some(n @ 0..=1) => room.read_only = n == 1,
                _ => return refused("value"),
            },
            "lobby" if breakout => return refused("breakout-room"),
            "lobby" if !group => return refused("type"),
            "lobby" => match (number("state"), number("timer")) {
                (Some(1), Some(until)) if until <= now => return refused("value"),
                (Some(1), until) => (room.lobby, room.lobby_until) = (true, until.unwrap_or(0)),
                (Some(0), _) => (room.lobby, room.lobby_until) = (false, 0),
                _ => return refused("value"),
            },
            "message-expiration" if room.kind == 5 => return refused("type"),
            "message-expiration" => match number("seconds") {
                Some(n) if n >= 0 => room.expire_after = n,
                _ => return refused("value"),
            },
            "mention-permissions" if !group => return refused("type"),
            "mention-permissions" => match number("mentionPermissions") {
                Some(n @ 0..=1) => room.mention_permissions = n,
                _ => return refused("value"),
            },
            "listable" if !group => return refused("type"),
            "listable" => match number("scope") {
                Some(n @ 0..=2) => room.listable = n,
                _ => return refused("value"),
            },
            _ => return Err((405, json!({}))),
        }
        Ok(())
    }
}
