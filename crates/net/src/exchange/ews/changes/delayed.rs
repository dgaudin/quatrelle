// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! EWS: a message sent with Delay Delivery made on the server with its time, in its Outbox, for
//! MAPI to submit ([`crate::exchange::mapi`]), and found again by its Message-ID
//! ([`crate::exchange::delayed`]).

use super::*;
use crate::exchange::delayed::{self, DEFERRED_SEND_TIME, Found, Recalled, TIME_NOT_KEPT, message_id, same_id, utc, with_bcc};
use crate::exchange::mapi::abort::{Aborted, abort};
use crate::exchange::mapi::submit::Known;

/// Make a message that the server is to send at `at` (Unix seconds), as Outlook leaves it to
/// Exchange: in the account's Outbox there, unsent, carrying `PidTagDeferredSendTime` and
/// `PidTagDeferredDeliveryTime` (both are set before a submission, [MS-OXOMSG] 2.2.1.6: a server
/// may look at either), by `CreateItem`, `SaveOnly`, then read back to see that the server keeps that very time and
/// that it's still unsent. In the Outbox from the start: a server may send at its time only what
/// is there, and take a message moved elsewhere for a cancelled one. Nothing sends it until it's
/// submitted. Exchange reads the recipients from the source, Bcc as [`send`] has it.
///
/// Its EntryID (`PidTagEntryId`), hostile as all the server says, which MAPI opens it by. `made`
/// is its item id as soon as there's one: whoever asked takes it back out ([`forget`]) when it
/// isn't submitted, whatever went wrong here.
pub(crate) fn make_in_outbox(c: &Client, raw: &[u8], recipients: &[String], receipt: bool, at: i64, made: &mut Option<String>) -> Result<Vec<u8>> {
    let (raw, verbs, from) = c.outgoing(&with_bcc(raw, recipients)?, receipt);
    let when = utc(at);
    // Unsent (`PidTagMessageFlags`): a draft, which nothing sends by itself.
    let props = format!(
        "<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"0x0E07\" PropertyType=\"Integer\"/><t:Value>8</t:Value></t:ExtendedProperty>\
         <t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"{DEFERRED_SEND_TIME}\" PropertyType=\"SystemTime\"/>\
         <t:Value>{when}</t:Value></t:ExtendedProperty>\
         <t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"{DEFERRED_DELIVERY_TIME}\" PropertyType=\"SystemTime\"/>\
         <t:Value>{when}</t:Value></t:ExtendedProperty>"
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

/// `PidTagDeferredDeliveryTime`'s tag ([MS-OXOMSG] 2.2.1.5).
const DEFERRED_DELIVERY_TIME: &str = "0x000F";
/// `PidTagEntryId`'s tag.
const ENTRY_ID: &str = "0x0FFF";
/// `PidTagMessageFlags`' tag, and its flag of a message submitted (`mfSubmitted`, [MS-OXCMSG]
/// 2.2.1.6): the server's to send.
const MESSAGE_FLAGS: &str = "0x0E07";
const SUBMITTED: i64 = 0x04;
/// Its flag of a message not sent (`mfUnsent`), a draft: not the server's to send.
const UNSENT: i64 = 0x08;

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
/// Outbox, so they never go from there: those it doesn't say are drafts are called off first.
/// Whether every one was still there and won't go: one that left meanwhile may have gone. An error
/// to try again after ([`NetError::is_retryable`]): some may be there still.
pub(crate) fn take_back(c: &Client, known: &mut Known, ids: &[String]) -> Result<bool> {
    let unsaid: Vec<Waiting> = looked_at(c, ids)?.into_iter().filter(|w| w.flags.is_none_or(|f| f & UNSENT == 0)).collect();
    let mut all = call_off(c, known, &unsaid, true)?;
    for id in ids {
        all &= delete(c, id)?;
    }
    Ok(all)
}

/// The message `mid` (its Message-ID, without brackets), handed to the server to be sent at its
/// time, taken back from its Outbox: called off ([`call_off`]), then deleted there. `can_wait`:
/// left there while the server can't be asked not to send it, for that to be tried again.
pub(crate) fn recall(c: &Client, known: &mut Known, mid: &str, can_wait: bool) -> Result<Recalled> {
    let waiting = || Ok(in_folder(c, "outbox", mid)?.into_iter().map(|h| h.id).collect());
    let off = |ids: &[String]| match looked_at(c, ids) {
        Ok(there) => call_off(c, known, &there, can_wait).map(Some),
        Err(e) if can_wait && e.is_retryable() => Err(e),
        Err(e) => {
            log::warn!("ews: a message to call off couldn't be looked at: {e}");
            Ok(Some(false))
        }
    };
    delayed::recall(waiting, || Ok(!in_folder(c, "sentitems", mid)?.is_empty()), off, |id| delete(c, id))
}

/// A message of the server's Outbox, looked at before it's taken out of there.
pub(crate) struct Waiting {
    /// Its Message-ID, without its angle brackets; empty when it has none.
    pub(crate) message_id: String,
    /// What the server says of it (`PidTagMessageFlags`), when it says it.
    flags: Option<i64>,
    /// When it's to go (`PidTagDeferredSendTime`), when the server says it.
    pub(crate) at: Option<i64>,
    /// Its EntryID, as EWS gives it.
    entry: Vec<u8>,
}

impl Waiting {
    /// The server says it was submitted.
    pub(crate) fn is_submitted(&self) -> bool {
        self.flags.is_some_and(|f| f & SUBMITTED != 0)
    }
}

/// The most messages looked at in one request.
const LOOKED_AT_ONCE: usize = 50;

/// The messages `ids`, those the server still has.
pub(crate) fn looked_at(c: &Client, ids: &[String]) -> Result<Vec<Waiting>> {
    let mut there = Vec::new();
    for some in ids.chunks(LOOKED_AT_ONCE) {
        let items: String = some.iter().map(|id| format!("<t:ItemId Id=\"{}\"/>", esc(id))).collect();
        let doc = c.call(&format!(
            "<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties><t:FieldURI FieldURI=\"message:InternetMessageId\"/>\
             <t:ExtendedFieldURI PropertyTag=\"{MESSAGE_FLAGS}\" PropertyType=\"Integer\"/>\
             <t:ExtendedFieldURI PropertyTag=\"{DEFERRED_SEND_TIME}\" PropertyType=\"SystemTime\"/>\
             <t:ExtendedFieldURI PropertyTag=\"{ENTRY_ID}\" PropertyType=\"Binary\"/></t:AdditionalProperties></m:ItemShape>\
             <m:ItemIds>{items}</m:ItemIds></m:GetItem>"
        ))?;
        for m in messages(&doc) {
            if m.text_of("ResponseCode").map(str::trim) == Some("ErrorItemNotFound") {
                continue;
            }
            check_message(m)?;
            let Some(it) = m.find("Items").and_then(|i| i.kids.first()) else { continue };
            let entry = extended_text(it, ENTRY_ID).map(str::trim).filter(|v| v.len() <= 128).and_then(unb64);
            let mid = it.text_of("InternetMessageId").unwrap_or_default().trim();
            there.push(Waiting {
                message_id: mid.trim_start_matches('<').trim_end_matches('>').to_string(),
                flags: extended(it, MESSAGE_FLAGS),
                at: extended_text(it, DEFERRED_SEND_TIME).and_then(quatrelle_jmap::utc_date),
                entry: entry.unwrap_or_default(),
            });
        }
    }
    Ok(there)
}

/// Ask the server not to send those messages ([`crate::exchange::mapi::abort`]): whether it said
/// it won't send any of them. `can_wait`: one that can't be asked for now is an error.
pub(crate) fn call_off(c: &Client, known: &mut Known, waiting: &[Waiting], can_wait: bool) -> Result<bool> {
    let entries: Vec<Vec<u8>> = waiting.iter().map(|w| w.entry.clone()).collect();
    Ok(abort(c, known, &entries, can_wait)?.iter().all(|said| *said == Aborted::Off))
}

/// The most messages of the server's Outbox looked at before it's emptied.
const OUTBOX_LOOKED_AT: usize = 200;

/// The messages of the server's Outbox, by their ids: the first [`OUTBOX_LOOKED_AT`].
pub(crate) fn outbox_ids(c: &Client) -> Result<Vec<String>> {
    let m = c.call_one(&format!(
        "<m:FindItem Traversal=\"Shallow\"><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape></m:ItemShape>\
         <m:IndexedPageItemView MaxEntriesReturned=\"{OUTBOX_LOOKED_AT}\" Offset=\"0\" BasePoint=\"Beginning\"/>\
         <m:ParentFolderIds><t:DistinguishedFolderId Id=\"outbox\"/></m:ParentFolderIds></m:FindItem>"
    ))?;
    let items = m.find("Items").map(|i| i.kids.as_slice()).unwrap_or_default();
    let ids = items.iter().take(OUTBOX_LOOKED_AT).filter_map(|it| it.child("ItemId")?.attr("Id"));
    Ok(ids.map(str::trim).filter(|id| !id.is_empty()).map(str::to_string).collect())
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
