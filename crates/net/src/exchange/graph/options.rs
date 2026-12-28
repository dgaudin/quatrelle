// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Graph: what a message sent asks for that its MIME source can't be trusted to carry — a
//! delivery receipt (`isDeliveryReceiptRequested`), its sensitivity (`PidTagSensitivity`) and its
//! expiry (`PidTagExpiryTime`), and where its copy goes.
//!
//! `sendMail` takes a MIME source as it is, with none of these fields beside it. So a message that
//! asks for one is made as a draft, given it, then sent once; whatever fails before that takes the
//! draft back out, and nothing went. The copy is the server's to file: `saveToSentItems` goes with
//! a JSON message only, and an organisation can keep every copy whatever it says. So the copy is
//! looked for in Sent Items by its Message-ID once the message has gone, then moved or deleted.
//! That can fail (the message itself has gone all the same, and is never sent again): the copy
//! stays in Sent Items, and that's said.

use super::*;
use quatrelle_model::SentCopy;

/// What a message asks for, as Graph takes it.
pub(super) struct Asked {
    receipt: bool,
    change: Value,
}

/// What `raw` (its sensitivity and expiry, as its headers say them) and `receipt` ask for; `None`
/// for a message like any other, which goes in one request.
pub(super) fn asked(raw: &[u8], receipt: bool) -> Option<Asked> {
    let (sensitivity, expires) = mime::written_properties(raw);
    let mut change = json!({});
    let mut props = Vec::new();
    if !sensitivity.is_normal() {
        props.push(json!({"id": "Integer 0x0036", "value": sensitivity.number().to_string()}));
    }
    if expires != 0 {
        props.push(json!({"id": "SystemTime 0x0015", "value": utc(expires)}));
    }
    if !props.is_empty() {
        change["singleValueExtendedProperties"] = Value::Array(props);
    }
    if receipt {
        change["isDeliveryReceiptRequested"] = json!(true);
    }
    change.as_object().is_some_and(|o| !o.is_empty()).then_some(Asked { receipt, change })
}

/// Said when the server took a message's draft and not the receipt asked for with it.
const RECEIPT_NOT_KEPT: &str = "the server didn't keep the delivery receipt asked for, so the message wasn't sent";

impl Asked {
    /// Given to the draft `id`. The receipt is read back from the answer: a server that leaves it
    /// out isn't asked to send the message as if it had been taken.
    pub(super) fn given_to(&self, c: &Client, id: &str) -> Result<()> {
        let bytes = serde_json::to_vec(&self.change).map_err(|e| NetError::Protocol(e.to_string()))?;
        let kept = c.send_raw("PATCH", &format!("/me/messages/{}", seg(id)), "application/json", bytes)?;
        if self.receipt && kept.get("isDeliveryReceiptRequested").and_then(Value::as_bool) != Some(true) {
            return Err(NetError::Refused(RECEIPT_NOT_KEPT.into()));
        }
        Ok(())
    }
}

/// Send `raw` (its Bcc in it) with what it asks for.
pub(super) fn send(c: &Client, raw: &[u8], asked: &Asked) -> Result<()> {
    let draft = c.import(raw, None, None)?;
    if draft.is_empty() {
        return Err(NetError::Protocol("Graph: the message wasn't made".into()));
    }
    if let Err(e) = asked.given_to(c, &draft) {
        delayed::forget(c, &draft);
        return Err(e);
    }
    delayed::submit(c, &draft).map_err(|e| match e {
        NetError::No(m) | NetError::Bad(m) => NetError::not_sent(m),
        e => e,
    })
}

/// How long to wait before each look for a sent message's copy: the server files it a moment
/// after it takes the message.
#[cfg(not(test))]
const COPY_WAITS: [u64; 4] = [1_000, 2_000, 4_000, 8_000];
#[cfg(test)]
const COPY_WAITS: [u64; 3] = [5, 20, 60];

/// The copy of a message that has gone (`raw`, sent) taken out of Sent Items, or moved to the
/// folder of id `to`. `Ok(false)`: the server hadn't filed it by the last look.
pub(crate) fn settle_copy(c: &Client, raw: &[u8], copy: &SentCopy, to: Option<&str>) -> Result<bool> {
    let Some(mid) = crate::exchange::delayed::message_id(raw) else { return Ok(copy.is_usual()) };
    if copy.is_usual() {
        return Ok(true);
    }
    for wait in COPY_WAITS {
        std::thread::sleep(std::time::Duration::from_millis(wait));
        let copies = delayed::in_folder(c, "sentitems", &mid)?;
        for id in &copies {
            let there = format!("/me/messages/{}", seg(id));
            match (copy, to) {
                (SentCopy::None, _) => c.delete_item(&there).map(drop),
                (_, Some(to)) => {
                    let body = serde_json::to_vec(&json!({ "destinationId": to })).map_err(|e| NetError::Protocol(e.to_string()))?;
                    c.post_item(&format!("{there}/move"), body).map(drop)
                }
                (_, None) => return Err(NetError::Gone("the folder chosen for it".into())),
            }
            // Gone from there meanwhile: as good as done.
            .or_else(|e| if copy.folder().is_none() && crate::gone(&e) { Ok(()) } else { Err(e) })?;
        }
        if !copies.is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}
