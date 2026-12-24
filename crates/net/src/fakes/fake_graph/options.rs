// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a draft on the fake Graph server is given before it's sent: a delivery receipt
//! (`isDeliveryReceiptRequested`), its sensitivity and its expiry (`singleValueExtendedProperties`),
//! read back with the message when they're named in `$expand`.

use super::*;

/// What messages were given, and what a test scripts.
#[derive(Default)]
pub struct Options {
    /// The messages a receipt was asked for, by id.
    pub receipts: Vec<String>,
    /// (message id, property id, value), in order.
    pub given: Vec<(String, String, String)>,
    /// The receipt is left out of the answer, and not kept: a server that doesn't take it.
    pub receipt_ignored: bool,
    /// Copies in Sent Items can't be moved nor deleted (`403`).
    pub sent_kept: bool,
    /// Set per request: its `$expand` names the sensitivity.
    pub(super) asked: bool,
}

const TAGS: [&str; 2] = ["integer 0x0036", "systemtime 0x0015"];

impl Data {
    /// A `PATCH` of the message `id`: what it's given, kept.
    pub(super) fn options_patch(&mut self, id: &str, input: &Value) {
        let id = plain_id(id).to_string();
        if input["isDeliveryReceiptRequested"] == json!(true) && !self.options.receipt_ignored {
            self.options.receipts.push(id.clone());
        }
        for p in input["singleValueExtendedProperties"].as_array().cloned().unwrap_or_default() {
            if let (Some(tag), Some(value)) = (p["id"].as_str().map(str::to_ascii_lowercase), p["value"].as_str())
                && TAGS.contains(&tag.as_str())
            {
                self.options.given.push((id.clone(), tag, value.to_string()));
            }
        }
    }

    /// Whether message `id` asks for a receipt.
    pub(super) fn wants_receipt(&self, id: &str) -> bool {
        self.options.receipts.iter().any(|r| r == plain_id(id))
    }

    /// The properties of message `id` a request named: what it was given; else, as Exchange fills
    /// them from a source it takes in, what its headers say.
    pub(super) fn options_properties(&self, m: &Msg) -> Vec<Value> {
        if !self.options.asked {
            return Vec::new();
        }
        let given: Vec<Value> = self
            .options
            .given
            .iter()
            .filter(|(id, _, _)| *id == m.id)
            .map(|(_, tag, value)| json!({"id": tag.replace("0x00", "0x"), "value": value}))
            .collect();
        if !given.is_empty() {
            return given;
        }
        let (sensitivity, expires) = quatrelle_mime::written_properties(&m.raw);
        let mut out = vec![json!({"id": "Integer 0x36", "value": sensitivity.number().to_string()})];
        if expires != 0 {
            out.push(json!({"id": "SystemTime 0x15", "value": crate::exchange::delayed::utc(expires)}));
        }
        out
    }

    /// A move or a delete of message `id` refused, when it's a copy in Sent Items that stays.
    pub(super) fn sent_copy_stays(&self, id: &str) -> Option<(u16, Vec<u8>, &'static str)> {
        let sent = self.resolve("sentitems")?;
        let m = self.message(id).filter(|m| self.options.sent_kept && m.folder == sent)?;
        let e = json!({"error": {"code": "ErrorAccessDenied", "message": format!("{} stays", m.id)}});
        Some((403, e.to_string().into_bytes(), "application/json"))
    }
}
