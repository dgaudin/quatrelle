// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Microsoft Graph: a message sent with Delay Delivery handed to Microsoft 365 with its time
//! ([`crate::exchange::delayed`]), and found again by its Message-ID.
//!
//! Graph takes a MIME message's properties only apart from its source: the message is made a
//! draft from it (`POST /me/messages`), given its time (`PATCH`, `SystemTime 0x3FEF`), read back
//! to see that the server keeps that very time and that it's still a draft, and only then asked
//! to go (`POST /me/messages/{id}/send`); Exchange moves it to the account's Outbox, where it
//! waits for its time. Until the message is asked to go nothing can send it: whatever fails
//! before takes the draft back out (deleted), and the message is only in Quatrelle's Outbox.

use super::*;
use crate::exchange::delayed::{
    self, DEFERRED_SEND_TIME, Found, NOT_ANY_MORE, Recalled, TIME_NOT_KEPT, Word, maybe_taken, message_id, same_id, utc, with_bcc,
};

/// The most messages of one listing looked at for the Message-ID asked.
pub const HELD_LOOKED_AT: usize = 5;

/// `PidTagDeferredSendTime` as Graph names an extended property.
fn property() -> String {
    format!("SystemTime {DEFERRED_SEND_TIME}")
}

/// Send a message that Microsoft 365 is to keep in the account's Outbox until `at` (Unix
/// seconds). Bcc as [`send`](super::send) has it.
///
/// Asked to go once ([`Client::post_once`]): with no answer once that request went out whole, or
/// an answer that isn't a refusal (one that can't be read, a server error other than "busy" or
/// "unavailable"), it may be held already: [`NetError::Unconfirmed`], and its draft is left as it
/// is (taken out, it could take a held message with it). Refused, busy, or never asked, the draft
/// is taken back out.
///
/// `word`: the user's, asked before the draft is made and before it's asked to go
/// ([`NOT_ANY_MORE`]: another since, and nothing went).
pub(crate) fn send_at(c: &Client, raw: &[u8], recipients: &[String], receipt: bool, at: i64, word: &mut dyn Word) -> Result<()> {
    let not_any_more = || Err(NetError::No(NOT_ANY_MORE.into()));
    if !word.still() {
        return not_any_more();
    }
    let draft = c.import(&with_bcc(raw, recipients)?, None, None)?;
    if draft.is_empty() {
        return Err(NetError::Protocol("Graph: the message wasn't made".into()));
    }
    let given = options::asked(raw, receipt).map_or(Ok(()), |asked| asked.given_to(c, &draft));
    if let Err(e) = given.and_then(|()| timed(c, &draft, at)) {
        forget(c, &draft);
        return Err(e);
    }
    if !word.going() {
        forget(c, &draft);
        return not_any_more();
    }
    submit(c, &draft)
}

/// Ask the server, once, to send the draft `draft`. Whatever says it wasn't sent takes the draft back
/// out; an answer lost, or that can't be read, is [`NetError::Unconfirmed`]: it may have gone.
pub(super) fn submit(c: &Client, draft: &str) -> Result<()> {
    match c.post_once(&format!("/me/messages/{}/send", seg(draft)), "application/json", Vec::new()) {
        Ok(_) => Ok(()),
        // No answer once the request went whole, or one that can't be read: it may be held.
        Err(e @ (NetError::Unconfirmed(_) | NetError::Protocol(_))) => Err(maybe_taken(e)),
        // Busy past its waits (HTTP 429), or the service unavailable for now (HTTP 503): nothing
        // was done, and it's handed over again later (looked for on the server first).
        Err(NetError::Closed(why)) if why == "HTTP 429" || why == "HTTP 503" => {
            forget(c, draft);
            Err(NetError::Later(why))
        }
        // Another server error after the request: whether it took the message can't be told.
        Err(NetError::Closed(why)) => Err(NetError::Unconfirmed(why)),
        // The token, the network before the request went whole, a refusal: not sent, and its
        // draft taken back out, so none is left behind in Drafts.
        Err(e) => {
            forget(c, draft);
            Err(e)
        }
    }
}

/// The draft `id` given the time it's to go at, and read back: the server keeps that time, and
/// it's still a draft (nothing asked it to go yet). Anything else refuses it.
fn timed(c: &Client, id: &str, at: i64) -> Result<()> {
    let change = json!({"singleValueExtendedProperties": [{"id": property(), "value": utc(at)}]});
    let bytes = serde_json::to_vec(&change).map_err(|e| NetError::Protocol(e.to_string()))?;
    c.send_raw("PATCH", &format!("/me/messages/{}", seg(id)), "application/json", bytes)?;
    let filter = http::pct(&format!("id eq '{}'", property()));
    let v = c.get(&format!("/me/messages/{}?$select=id,isDraft&$expand=singleValueExtendedProperties($filter={filter})", seg(id)))?;
    if !time_kept(&v, at) {
        log::warn!("graph: the time a message is to be sent at wasn't kept, or it's no longer a draft; it isn't sent");
        return Err(NetError::No(TIME_NOT_KEPT.into()));
    }
    Ok(())
}

/// Whether a message read back (`v`, hostile) is still a draft and keeps the very time `at` as
/// its `PidTagDeferredSendTime`: nothing less lets it be asked to go.
pub fn time_kept(v: &Value, at: i64) -> bool {
    let kept = extended(v, DEFERRED_SEND_TIME).and_then(jmap::utc_date);
    kept == Some(at) && v.get("isDraft").and_then(Value::as_bool) == Some(true)
}

/// Whether a folder's listing (`v`, hostile) has a message, with an id, whose Message-ID is
/// `mid`: the first [`HELD_LOOKED_AT`] only.
pub fn held_listed(v: &Value, mid: &str) -> bool {
    !ids_listed(v, mid).is_empty()
}

/// The ids of those.
fn ids_listed(v: &Value, mid: &str) -> Vec<String> {
    let listed = v.get("value").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let ids = listed.iter().take(HELD_LOOKED_AT).filter_map(|m| {
        let id = m.get("id").and_then(Value::as_str).map(str::trim).filter(|i| !i.is_empty())?;
        m.get("internetMessageId").and_then(Value::as_str).filter(|given| same_id(given, mid))?;
        Some(id.to_string())
    });
    ids.collect()
}

/// The draft made for a message that isn't to go now, taken back out. Left (the server refused
/// it too), it is a draft in Drafts, which never goes by itself.
pub(super) fn forget(c: &Client, id: &str) {
    match c.delete_item(&format!("/me/messages/{}", seg(id))) {
        Ok(_) => {}
        Err(e) if crate::gone(&e) => {}
        Err(e) => log::warn!("graph: the draft made for a message sent later couldn't be taken out of Drafts: {e}"),
    }
}

/// Where the message whose source is `raw` is on the server, by its Message-ID: still waiting in
/// the account's Outbox, or sent and filed in Sent Items; `None` when it's in neither (or it has
/// no Message-ID to look by). A message is taken for found only when the answer gives the
/// Message-ID asked for.
pub fn found_on_server(c: &Client, raw: &[u8]) -> Result<Option<Found>> {
    let Some(mid) = message_id(raw) else { return Ok(None) };
    for (folder, found) in [("outbox", Found::Waiting), ("sentitems", Found::Sent)] {
        if !in_folder(c, folder, &mid)?.is_empty() {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// The messages of the folder Graph names `folder` whose Message-ID is `mid`, by their ids.
pub(super) fn in_folder(c: &Client, folder: &str, mid: &str) -> Result<Vec<String>> {
    let filter = http::pct(&format!("internetMessageId eq '<{}>'", mid.replace('\'', "''")));
    let v = c.get(&format!("/me/mailFolders/{folder}/messages?$filter={filter}&$select=id,internetMessageId&$top={HELD_LOOKED_AT}"))?;
    Ok(ids_listed(&v, mid))
}

/// Whether the message `mid` is in the server's Outbox.
pub(crate) fn waits_there(c: &Client, mid: &str) -> Result<bool> {
    Ok(!in_folder(c, "outbox", mid)?.is_empty())
}

/// The message `mid` (its Message-ID, without brackets), handed to the server to be sent at its
/// time, taken back from its Outbox.
pub(crate) fn recall(c: &Client, mid: &str) -> Result<Recalled> {
    let take_out = |id: &str| match c.delete_item(&format!("/me/messages/{}", seg(id))) {
        Ok(_) => Ok(true),
        Err(e) if crate::gone(&e) => Ok(false),
        Err(e) => Err(e),
    };
    // Taken out of there, it's cancelled: Graph has no other way.
    delayed::recall(|| in_folder(c, "outbox", mid), || Ok(!in_folder(c, "sentitems", mid)?.is_empty()), |_| Ok(None), take_out)
}
