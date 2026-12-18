// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! EWS: a message sent with Delay Delivery handed to Exchange with its time
//! ([`crate::exchange::delayed`]), and found again by its Message-ID.

use super::*;
use crate::exchange::delayed::{DEFERRED_SEND_TIME, Found, TIME_NOT_KEPT, maybe_taken, message_id, same_id, utc, with_bcc};

/// Send a message that Exchange is to keep in the account's Outbox until `at` (Unix seconds),
/// as Outlook leaves Delay Delivery to it: the message is saved in Drafts carrying
/// `PidTagDeferredSendTime` (`CreateItem`, `SaveOnly`, unsent), read back to see that the server
/// keeps that very time and that it's still a draft, and only then sent (`SendItem`, a copy kept
/// in Sent Items, as [`send`] does); Exchange keeps it in the Outbox until then. Until it's sent
/// nothing can send it: whatever fails before takes the draft back out (deleted, for good), and
/// the message is only in Quatrelle's Outbox. Exchange reads the recipients from the source, Bcc
/// as [`send`] has it. The same for every EWS server: one that doesn't keep the time is told
/// apart by what it says it keeps, never by its name.
///
/// Not asked by the worker for now: through EWS a server may keep the time and still send the
/// message at once at `SendItem`, waiting only for a MAPI submission (`docs/sync.md`, Delay
/// Delivery), so an EWS account's message waits in Quatrelle's Outbox. The draft made with its
/// time and read back stay for when it's submitted through MAPI.
///
/// Sent once ([`Client::call_sending`]): with no answer once that request went out whole, or one
/// that can't be read (not a refusal of Exchange's), it may be held already:
/// [`NetError::Unconfirmed`], and the draft is left as it is (taken out, it could take a held
/// message with it). Refused, or never sent, the draft is taken back out.
pub fn send_at(c: &Client, raw: &[u8], recipients: &[String], at: i64) -> Result<()> {
    let (raw, verbs, from) = c.outgoing(&with_bcc(raw, recipients)?);
    // Unsent (`PidTagMessageFlags`): a draft, which nothing sends by itself.
    let props = format!(
        "<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"0x0E07\" PropertyType=\"Integer\"/><t:Value>8</t:Value></t:ExtendedProperty>\
         <t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"{DEFERRED_SEND_TIME}\" PropertyType=\"SystemTime\"/>\
         <t:Value>{}</t:Value></t:ExtendedProperty>",
        utc(at)
    );
    let made = c.call_one(&format!(
        "<m:CreateItem MessageDisposition=\"SaveOnly\"><m:SavedItemFolderId><t:DistinguishedFolderId Id=\"drafts\"/></m:SavedItemFolderId>\
         <m:Items><t:Message><t:MimeContent CharacterSet=\"UTF-8\">{}</t:MimeContent>{verbs}{props}{from}</t:Message></m:Items></m:CreateItem>",
        b64(&raw)
    ))?;
    let draft = made.find("ItemId").and_then(|i| i.attr("Id")).map(str::trim).unwrap_or_default().to_string();
    if draft.is_empty() {
        return Err(NetError::Protocol("Exchange didn't say which message it made".into()));
    }
    let ck = match timed(c, &draft, at) {
        Ok(ck) => ck.map(|ck| format!(" ChangeKey=\"{}\"", esc(&ck))).unwrap_or_default(),
        Err(e) => {
            forget(c, &draft);
            return Err(e);
        }
    };
    let sent = c.call_sending(&format!(
        "<m:SendItem SaveItemToFolder=\"true\"><m:ItemIds><t:ItemId Id=\"{}\"{ck}/></m:ItemIds>\
         <m:SavedItemFolderId><t:DistinguishedFolderId Id=\"sentitems\"/></m:SavedItemFolderId></m:SendItem>",
        esc(&draft)
    ));
    match sent {
        Ok(_) => Ok(()),
        // It may be held already.
        Err(e @ (NetError::Unconfirmed(_) | NetError::Protocol(_))) => Err(maybe_taken(e)),
        // Refused (Exchange's answer says so), or never sent whole: nothing goes.
        Err(e) => {
            forget(c, &draft);
            Err(e)
        }
    }
}

/// The draft `id` read back: Exchange keeps the time `at` it was given, and it's still a draft
/// (nothing sent it yet); its change key, to send that very version. Anything else refuses it.
fn timed(c: &Client, id: &str, at: i64) -> Result<Option<String>> {
    let m = c.call_one(&format!(
        "<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties><t:FieldURI FieldURI=\"item:IsDraft\"/>\
         <t:ExtendedFieldURI PropertyTag=\"{DEFERRED_SEND_TIME}\" PropertyType=\"SystemTime\"/></t:AdditionalProperties></m:ItemShape>\
         <m:ItemIds><t:ItemId Id=\"{}\"/></m:ItemIds></m:GetItem>",
        esc(id)
    ))?;
    if !time_kept(&m, at) {
        log::warn!("ews: the time a message is to be sent at wasn't kept, or it's no longer a draft; it isn't sent");
        return Err(NetError::No(TIME_NOT_KEPT.into()));
    }
    Ok(m.find("ItemId").and_then(|i| i.attr("ChangeKey")).map(str::trim).filter(|c| !c.is_empty() && c.len() <= 512).map(str::to_string))
}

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

/// The draft made for a message that isn't to go now, taken back out for good. Left (the server
/// refused it too), it is a draft in Drafts, which never goes by itself.
fn forget(c: &Client, id: &str) {
    let gone = c.call_one(&format!("<m:DeleteItem DeleteType=\"HardDelete\"><m:ItemIds><t:ItemId Id=\"{}\"/></m:ItemIds></m:DeleteItem>", esc(id)));
    match gone {
        Ok(_) => {}
        Err(e) if crate::gone(&e) => {}
        Err(e) => log::warn!("ews: the draft made for a message sent later couldn't be taken out of Drafts: {e}"),
    }
}

/// Where the message whose source is `raw` is on the server, by its Message-ID: still waiting in
/// the account's Outbox, or sent and filed in Sent Items; `None` when it's in neither (or it has
/// no Message-ID to look by). A message is taken for found only when the answer gives the
/// Message-ID asked for.
pub fn found_on_server(c: &Client, raw: &[u8]) -> Result<Option<Found>> {
    let Some(mid) = message_id(raw) else { return Ok(None) };
    for (folder, found) in [("outbox", Found::Waiting), ("sentitems", Found::Sent)] {
        if in_folder(c, folder, &mid)? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// The most messages of one `FindItem` answer looked at for the Message-ID asked.
pub const HELD_LOOKED_AT: usize = 5;

/// Whether a `FindItem` answer (`m`, hostile) lists a message, with an id, whose Message-ID is
/// `mid`: the first [`HELD_LOOKED_AT`] only.
pub fn held_listed(m: &El, mid: &str) -> bool {
    let items = m.find("Items").map(|i| i.kids.as_slice()).unwrap_or_default();
    items.iter().take(HELD_LOOKED_AT).any(|it| {
        let id = it.child("ItemId").and_then(|i| i.attr("Id")).is_some_and(|i| !i.trim().is_empty());
        id && it.text_of("InternetMessageId").is_some_and(|given| same_id(given, mid))
    })
}

/// Whether the folder Exchange names `known` (`outbox`) holds a message whose Message-ID is
/// `mid`. Exchange keeps it with its angle brackets; both are asked.
fn in_folder(c: &Client, known: &str, mid: &str) -> Result<bool> {
    for want in [format!("<{mid}>"), mid.to_string()] {
        let m = c.call_one(&format!(
            "<m:FindItem Traversal=\"Shallow\"><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>\
             <t:FieldURI FieldURI=\"message:InternetMessageId\"/></t:AdditionalProperties></m:ItemShape>\
             <m:IndexedPageItemView MaxEntriesReturned=\"{HELD_LOOKED_AT}\" Offset=\"0\" BasePoint=\"Beginning\"/>\
             <m:Restriction><t:IsEqualTo><t:FieldURI FieldURI=\"message:InternetMessageId\"/>\
             <t:FieldURIOrConstant><t:Constant Value=\"{}\"/></t:FieldURIOrConstant></t:IsEqualTo></m:Restriction>\
             <m:ParentFolderIds><t:DistinguishedFolderId Id=\"{known}\"/></m:ParentFolderIds></m:FindItem>",
            esc(&want)
        ))?;
        if held_listed(&m, mid) {
            return Ok(true);
        }
    }
    Ok(false)
}
