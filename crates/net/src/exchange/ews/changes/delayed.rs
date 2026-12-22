// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! EWS: a message sent with Delay Delivery made on the server with its time, in its Outbox, for
//! MAPI to submit ([`crate::exchange::mapi`]), and found again by its Message-ID
//! ([`crate::exchange::delayed`]).

use super::*;
use crate::exchange::delayed::{self, DEFERRED_SEND_TIME, Found, Recalled, TIME_NOT_KEPT, message_id, same_id, utc, with_bcc};

/// Make a message that the server is to send at `at` (Unix seconds), as Outlook leaves it to
/// Exchange: in the account's Outbox there, unsent, carrying `PidTagDeferredSendTime`
/// (`CreateItem`, `SaveOnly`), then read back to see that the server keeps that very time and
/// that it's still unsent. In the Outbox from the start: a server may send at its time only what
/// is there, and take a message moved elsewhere for a cancelled one. Nothing sends it until it's
/// submitted. Exchange reads the recipients from the source, Bcc as [`send`] has it.
///
/// Its EntryID (`PidTagEntryId`), hostile as all the server says, which MAPI opens it by. `made`
/// is its item id as soon as there's one: whoever asked takes it back out ([`forget`]) when it
/// isn't submitted, whatever went wrong here.
pub(crate) fn make_in_outbox(c: &Client, raw: &[u8], recipients: &[String], at: i64, made: &mut Option<String>) -> Result<Vec<u8>> {
    let (raw, verbs, from) = c.outgoing(&with_bcc(raw, recipients)?);
    // Unsent (`PidTagMessageFlags`): a draft, which nothing sends by itself.
    let props = format!(
        "<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"0x0E07\" PropertyType=\"Integer\"/><t:Value>8</t:Value></t:ExtendedProperty>\
         <t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"{DEFERRED_SEND_TIME}\" PropertyType=\"SystemTime\"/>\
         <t:Value>{}</t:Value></t:ExtendedProperty>",
        utc(at)
    );
    let answer = c.call_one(&format!(
        "<m:CreateItem MessageDisposition=\"SaveOnly\"><m:SavedItemFolderId><t:DistinguishedFolderId Id=\"outbox\"/></m:SavedItemFolderId>\
         <m:Items><t:Message><t:MimeContent CharacterSet=\"UTF-8\">{}</t:MimeContent>{verbs}{props}{from}</t:Message></m:Items></m:CreateItem>",
        b64(&raw)
    ))?;
    let id = answer.find("ItemId").and_then(|i| i.attr("Id")).map(str::trim).unwrap_or_default();
    if id.is_empty() {
        return Err(NetError::Protocol("Exchange didn't say which message it made".into()));
    }
    timed(c, made.insert(id.to_string()), at)
}

/// The message `id` just made, read back: the server keeps the time `at` it was given, and it's
/// still a draft (nothing sent it). Its EntryID. Anything else refuses it.
fn timed(c: &Client, id: &str, at: i64) -> Result<Vec<u8>> {
    let m = c.call_one(&format!(
        "<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties><t:FieldURI FieldURI=\"item:IsDraft\"/>\
         <t:ExtendedFieldURI PropertyTag=\"{DEFERRED_SEND_TIME}\" PropertyType=\"SystemTime\"/>\
         <t:ExtendedFieldURI PropertyTag=\"{ENTRY_ID}\" PropertyType=\"Binary\"/></t:AdditionalProperties></m:ItemShape>\
         <m:ItemIds><t:ItemId Id=\"{}\"/></m:ItemIds></m:GetItem>",
        esc(id)
    ))?;
    if !time_kept(&m, at) {
        log::warn!("ews: the time a message is to be sent at wasn't kept, or it's no longer a draft; it isn't submitted");
        return Err(NetError::No(TIME_NOT_KEPT.into()));
    }
    let item = m.find("Items").and_then(|i| i.kids.first());
    // Its length is checked by who reads it; a longer text than one makes isn't decoded.
    let entry = item.and_then(|i| extended_text(i, ENTRY_ID)).map(str::trim).filter(|v| v.len() <= 128).and_then(unb64);
    Ok(entry.unwrap_or_default())
}

/// `PidTagEntryId`'s tag.
const ENTRY_ID: &str = "0x0FFF";
/// `PidTagMessageFlags`' tag, and its flag of a message submitted (`mfSubmitted`, [MS-OXCMSG]
/// 2.2.1.6): the server's to send.
const MESSAGE_FLAGS: &str = "0x0E07";
const SUBMITTED: i64 = 0x04;

/// Whether a message read back (`m`, hostile: `GetItem`'s answer) is still a draft and keeps the
/// very time `at` as its `PidTagDeferredSendTime`: nothing less lets it be sent.
pub fn time_kept(m: &El, at: i64) -> bool {
    let mut props = Vec::new();
    m.all("ExtendedProperty", &mut props);
    let kept = props
        .iter()
        .find(|p| p.child("ExtendedFieldURI").and_then(|u| u.attr("PropertyTag")).is_some_and(|t| is_tag(t, DEFERRED_SEND_TIME)))
        .and_then(|p| p.text_of("Value"))
        .and_then(quatrelle_jmap::utc_date);
    let draft = m.find("IsDraft").is_some_and(|d| d.text.trim() == "true");
    kept == Some(at) && draft
}

/// The item made for a message that isn't to go from there, taken out of the server's Outbox for
/// good. Left (the server refused it too, or it can't be reached), nothing sends it by itself:
/// not submitted, it's taken out when the message is next looked for ([`found_on_server`]).
pub(crate) fn forget(c: &Client, id: &str) {
    if let Err(e) = delete(c, id) {
        log::warn!("ews: the message made to be sent later couldn't be taken out of the server's Outbox: {e}");
    }
}

/// Delete an item for good; whether it was still there.
fn delete(c: &Client, id: &str) -> Result<bool> {
    let gone = c.call_one(&format!("<m:DeleteItem DeleteType=\"HardDelete\"><m:ItemIds><t:ItemId Id=\"{}\"/></m:ItemIds></m:DeleteItem>", esc(id)));
    match gone {
        Ok(_) => Ok(true),
        Err(e) if crate::gone(&e) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Take copies of a message that weren't submitted ([`Found::Unsent`]) out of the server's
/// Outbox, so they never go from there. Whether every one was still there: one that left
/// meanwhile may have gone.
pub(crate) fn take_back(c: &Client, ids: &[String]) -> Result<bool> {
    let mut all = true;
    for id in ids {
        all &= delete(c, id)?;
    }
    Ok(all)
}

/// The message `mid` (its Message-ID, without brackets), handed to the server to be sent at its
/// time, taken back from its Outbox.
pub(crate) fn recall(c: &Client, mid: &str) -> Result<Recalled> {
    let waiting = || Ok(in_folder(c, "outbox", mid)?.into_iter().map(|h| h.id).collect());
    delayed::recall(waiting, || Ok(!in_folder(c, "sentitems", mid)?.is_empty()), |id| delete(c, id))
}

/// Whether the message `mid` is in the server's Outbox, submitted or not.
pub(crate) fn waits_there(c: &Client, mid: &str) -> Result<bool> {
    Ok(!in_folder(c, "outbox", mid)?.is_empty())
}

/// Where the message whose source is `raw` is on the server, by its Message-ID: submitted and
/// waiting in the account's Outbox, sent and filed in Sent Items, or left in the Outbox without
/// having been submitted; `None` when it's in neither (or it has no Message-ID to look by). A
/// message is taken for found only when the answer gives the Message-ID asked for, and for
/// waiting only when the server says it was submitted: it's in the Outbox before that already.
pub fn found_on_server(c: &Client, raw: &[u8]) -> Result<Option<Found>> {
    let Some(mid) = message_id(raw) else { return Ok(None) };
    let there = in_folder(c, "outbox", &mid)?;
    if there.iter().any(|h| h.submitted) {
        return Ok(Some(Found::Waiting));
    }
    if !in_folder(c, "sentitems", &mid)?.is_empty() {
        return Ok(Some(Found::Sent));
    }
    Ok((!there.is_empty()).then(|| Found::Unsent(there.into_iter().map(|h| h.id).collect())))
}

/// A message a `FindItem` answer lists with the Message-ID looked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub id: String,
    /// The server says it was submitted.
    pub submitted: bool,
}

/// The most messages of one `FindItem` answer looked at for the Message-ID asked.
pub const HELD_LOOKED_AT: usize = 5;

/// The messages a `FindItem` answer (`m`, hostile) lists, with an id, whose Message-ID is `mid`:
/// among the first [`HELD_LOOKED_AT`] only.
pub fn held_listed(m: &El, mid: &str) -> Vec<Held> {
    let items = m.find("Items").map(|i| i.kids.as_slice()).unwrap_or_default();
    let held = items.iter().take(HELD_LOOKED_AT).filter_map(|it| {
        let id = it.child("ItemId").and_then(|i| i.attr("Id")).map(str::trim).filter(|i| !i.is_empty())?;
        it.text_of("InternetMessageId").filter(|given| same_id(given, mid))?;
        Some(Held { id: id.to_string(), submitted: extended(it, MESSAGE_FLAGS).is_some_and(|f| f & SUBMITTED != 0) })
    });
    held.collect()
}

/// The messages of the folder Exchange names `known` (`outbox`) whose Message-ID is `mid`.
/// Exchange keeps it with its angle brackets; both are asked.
fn in_folder(c: &Client, known: &str, mid: &str) -> Result<Vec<Held>> {
    for want in [format!("<{mid}>"), mid.to_string()] {
        let m = c.call_one(&format!(
            "<m:FindItem Traversal=\"Shallow\"><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>\
             <t:FieldURI FieldURI=\"message:InternetMessageId\"/><t:ExtendedFieldURI PropertyTag=\"{MESSAGE_FLAGS}\" PropertyType=\"Integer\"/>\
             </t:AdditionalProperties></m:ItemShape>\
             <m:IndexedPageItemView MaxEntriesReturned=\"{HELD_LOOKED_AT}\" Offset=\"0\" BasePoint=\"Beginning\"/>\
             <m:Restriction><t:IsEqualTo><t:FieldURI FieldURI=\"message:InternetMessageId\"/>\
             <t:FieldURIOrConstant><t:Constant Value=\"{}\"/></t:FieldURIOrConstant></t:IsEqualTo></m:Restriction>\
             <m:ParentFolderIds><t:DistinguishedFolderId Id=\"{known}\"/></m:ParentFolderIds></m:FindItem>",
            esc(&want)
        ))?;
        let held = held_listed(&m, mid);
        if !held.is_empty() {
            return Ok(held);
        }
    }
    Ok(Vec::new())
}
