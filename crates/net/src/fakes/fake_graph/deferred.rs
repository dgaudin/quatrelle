// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Graph server's Delay Delivery, as Microsoft 365 keeps it: a draft given
//! `PidTagDeferredSendTime` (`PATCH`, `singleValueExtendedProperties`, `SystemTime 0x3FEF`) and
//! then sent (`POST /me/messages/{id}/send`) while that time is still ahead of the server's clock
//! is moved to the Outbox and not sent; once the clock passes its time (looked at as each request
//! comes) it is sent, and moved to Sent Items. One taken out of the Outbox before then (moved,
//! deleted) is never sent. The time is given back when asked for (`$expand`).

use super::*;

/// What the server does with messages sent for later, and what a test scripts on it.
#[derive(Default)]
pub struct Deferred {
    /// The server's clock, in Unix seconds (`None`: this computer's).
    pub clock: Option<i64>,
    /// The time each message was given, by its id (`UTC` as written).
    pub given: Vec<(String, String)>,
    /// Every time given, in order, kept or not.
    pub times: Vec<String>,
    /// Messages held in the Outbox: their id, and when they go.
    pub held: Vec<(String, i64)>,
    /// Messages taken out of the Outbox before their time, by id: never sent.
    pub cancelled: Vec<String>,
    /// The server takes the time (`PATCH` answered 200) but doesn't keep it: a server that
    /// doesn't know the property.
    pub ignored: bool,
    /// A message asked to go is answered with this status instead of 202, this many times: a
    /// server error after it took it, or, 429 and 503, busy with nothing done.
    pub send_status: Option<(u16, usize)>,
    /// Run once, as a message is asked to go: what the user does at that moment.
    pub on_send: Option<Box<dyn FnOnce() + Send>>,
    /// Set per request: its `$expand` names the time (`0x3FEF`).
    pub(super) asked: bool,
}

impl Data {
    /// The server's clock now.
    pub(crate) fn server_now(&self) -> i64 {
        self.deferred.clock.unwrap_or_else(crate::worker::now)
    }

    /// When a message is to go, as it was given (`None`: not given, or not a time).
    pub(super) fn deferred_at(&self, id: &str) -> Option<i64> {
        let id = plain_id(id);
        self.deferred.given.iter().rev().find(|(m, _)| m == id).and_then(|(_, at)| quatrelle_jmap::utc_date(at))
    }

    /// A `PATCH` of a message: the time it's given, kept (unless [`Deferred::ignored`]).
    pub(super) fn deferred_patch(&mut self, method: &str, parts: &[&str], input: &Value) {
        let ["me", "messages", id] = parts else { return };
        if method != "PATCH" || self.message(id).is_none() {
            return;
        }
        let props = input["singleValueExtendedProperties"].as_array().cloned().unwrap_or_default();
        for p in props {
            let named = p["id"].as_str().is_some_and(|i| i.trim().eq_ignore_ascii_case("SystemTime 0x3FEF"));
            let (true, Some(value)) = (named, p["value"].as_str()) else { continue };
            if self.deferred.times.len() < 1000 {
                self.deferred.times.push(value.to_string());
            }
            if !self.deferred.ignored && self.deferred.given.len() < 1000 {
                self.deferred.given.push((plain_id(id).to_string(), value.to_string()));
            }
        }
    }

    /// The draft `id` asked to go, its time still ahead: moved to the Outbox and held there.
    /// `None` when it isn't such a draft (it goes as any other).
    pub(super) fn deferred_send(&mut self, id: &str) -> Option<(u16, Vec<u8>, &'static str)> {
        let at = self.deferred_at(id).filter(|at| *at > self.server_now())?;
        let outbox = self.resolve("outbox")?;
        self.messages.iter().find(|m| m.id == plain_id(id) && m.draft)?;
        let status = match &mut self.deferred.send_status {
            Some((status, n)) if *n > 0 => {
                *n -= 1;
                *status
            }
            _ => 202,
        };
        let body = if status == 202 { Vec::new() } else { json!({"error": {"code": "ErrorInternalServerError"}}).to_string().into_bytes() };
        // Busy (429) or unavailable (503): nothing done. Any other answer, it took it.
        if !matches!(status, 429 | 503)
            && let Some(m) = self.messages.iter_mut().find(|m| m.id == plain_id(id) && m.draft)
        {
            m.folder = outbox;
            m.draft = false;
            self.deferred.held.push((m.id.clone(), at));
        }
        if let Some(act) = self.deferred.on_send.take() {
            act();
        }
        Some((status, body, "application/json"))
    }

    /// The held messages whose time has come, sent: out of the Outbox into Sent Items, counted
    /// in `sent`. One no longer in the Outbox was cancelled.
    pub(super) fn release_due(&mut self) {
        let now = self.server_now();
        let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.deferred.held).into_iter().partition(|(_, at)| *at <= now);
        self.deferred.held = later;
        let outbox = self.folders.iter().find(|f| f.known.as_deref() == Some("outbox") && f.parent == ROOT).map(|f| f.id.clone());
        let sent = self.folders.iter().find(|f| f.known.as_deref() == Some("sentitems") && f.parent == ROOT).map(|f| f.id.clone());
        for (id, _) in due {
            let Some(m) = self.messages.iter_mut().find(|m| m.id == id && Some(&m.folder) == outbox.as_ref()) else {
                self.deferred.cancelled.push(id);
                continue;
            };
            m.folder = sent.clone().unwrap_or_default();
            let raw = m.raw.clone();
            self.sent.push(raw);
        }
    }

    /// The time a message was given, as Graph lists it among its extended properties when asked.
    pub(super) fn deferred_property(&self, id: &str) -> Option<Value> {
        if !self.deferred.asked {
            return None;
        }
        let id = plain_id(id);
        let (_, at) = self.deferred.given.iter().rev().find(|(m, _)| m == id)?;
        Some(json!({"id": "SystemTime 0x3FEF", "value": at}))
    }
}
