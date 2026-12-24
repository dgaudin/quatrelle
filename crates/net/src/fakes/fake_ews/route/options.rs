// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a message sent asks of Exchange beside its source: its sensitivity, its expiry
//! (`PidTagExpiryTime`), a delivery receipt, and where its copy goes. The fields are held to the
//! schema's order, and read back with an item when they're named.

use super::*;

/// A message's fields as EWS's schema orders them (those Quatrelle writes): the item's, then the
/// message's (`MessageType`).
const MESSAGE_ORDER: &[&str] = &[
    "MimeContent",
    "ItemClass",
    "Subject",
    "Sensitivity",
    "Body",
    "Categories",
    "Importance",
    "ExtendedProperty",
    "Flag",
    "IsReadReceiptRequested",
    "IsDeliveryReceiptRequested",
    "From",
    "IsRead",
];

/// What came with one message sent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    /// The disposition, and the folder its copy goes in (its id), if one is named.
    pub disposition: String,
    pub folder: String,
    pub receipt: bool,
    pub sensitivity: String,
    pub expires: String,
}

/// `MessageDisposition` says the message goes.
pub(super) fn sends(op: &El) -> bool {
    matches!(op.attr("MessageDisposition"), Some("SendAndSaveCopy" | "SendOnly"))
}

fn expiry(m: &El) -> Option<&str> {
    m.children("ExtendedProperty")
        .find(|p| p.child("ExtendedFieldURI").and_then(|u| u.attr("PropertyTag")) == Some("0x0015"))
        .and_then(|p| p.text_of("Value"))
}

impl Data {
    /// What `m`, sent with `op`, asks, noted; or the error Exchange refuses it with, whole: a field
    /// out of the schema's order, a copy to a folder it doesn't have.
    pub(super) fn sending_options(&mut self, op: &El, m: &El, folder: &str) -> Result<(), &'static str> {
        let places: Vec<usize> = m.kids.iter().filter_map(|k| MESSAGE_ORDER.iter().position(|n| *n == k.name)).collect();
        if places.windows(2).any(|w| w.first() > w.get(1)) {
            return Err("ErrorSchemaValidation");
        }
        let disposition = op.attr("MessageDisposition").unwrap_or_default().to_string();
        let named = op.child("SavedItemFolderId").is_some_and(|s| s.child("FolderId").is_some());
        if disposition == "SendAndSaveCopy" && named && !self.folders.iter().any(|f| f.id == folder) {
            return Err("ErrorFolderNotFound");
        }
        self.asked.push(Asked {
            disposition,
            folder: folder.to_string(),
            receipt: m.text_of("IsDeliveryReceiptRequested") == Some("true"),
            sensitivity: m.text_of("Sensitivity").unwrap_or_default().to_string(),
            expires: expiry(m).unwrap_or_default().to_string(),
        });
        Ok(())
    }
}

/// An item's answer with its sensitivity and its expiry, as far as `op` names them: Exchange keeps
/// what the source's headers said.
pub(in crate::fakes::fake_ews) fn with_options(x: String, it: &It, op: &El) -> String {
    let (sensitivity, expires) = quatrelle_mime::written_properties(&it.raw);
    let mut more = String::new();
    if fields_named(op).contains(&"item:Sensitivity") {
        more.push_str(&format!("<t:Sensitivity>{}</t:Sensitivity>", sensitivity.exchange()));
    }
    if expires != 0 && xml(op).contains("0x0015") {
        more.push_str(&format!(
            "<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"0x15\" PropertyType=\"SystemTime\"/><t:Value>{}</t:Value></t:ExtendedProperty>",
            crate::exchange::delayed::utc(expires)
        ));
    }
    match x.rfind("</t:Message>") {
        Some(at) if !more.is_empty() => format!("{}{more}{}", x.get(..at).unwrap_or_default(), x.get(at..).unwrap_or_default()),
        _ => x,
    }
}
