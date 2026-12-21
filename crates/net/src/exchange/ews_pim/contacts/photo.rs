// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A contact's picture, put on the contact or taken off it as Outlook does: a file attached to
//! the item, `ContactPicture.jpg`, marked as its picture (`IsContactPhoto`, [MS-OXOCNTC]
//! 2.2.1.8). The item itself stays, with its other files and all Quatrelle doesn't read of it.

use quatrelle_model::vcard::{MAX_PHOTO, Photo};

use super::super::push::call_item;
use super::*;

/// Whether the contact has a picture (PidLidHasPicture, [MS-OXOCNTC] 2.2.1.8.1): Outlook looks
/// for the file only when it says so.
const HAS_PICTURE: &str = r#"<t:ExtendedFieldURI DistinguishedPropertySetId="Address" PropertyId="32789" PropertyType="Boolean"/>"#;

/// Contact `id`'s picture made `photo`, or taken away: the new one put on it first, then those
/// it had taken off, so a picture the server refuses leaves the one before. The item's id and
/// change key then. One that isn't a picture, or is too big, is no picture to put: the contact
/// keeps what it had (`None`).
pub(super) fn put(c: &Client, id: &str, photo: Option<&Photo>) -> Result<Option<(String, String)>> {
    let bytes = photo.map(|p| p.bytes(MAX_PHOTO));
    if bytes.as_ref().is_some_and(Option::is_none) {
        log::info!("a contact's picture that can't be read, or is too big: not sent");
        return Ok(None);
    }
    let bytes = bytes.flatten();
    let before = c.contact_pictures(id)?;
    if let Some(data) = &bytes {
        call_item(
            c,
            &format!(
                "<m:CreateAttachment><m:ParentItemId Id=\"{}\"/><m:Attachments><t:FileAttachment><t:Name>ContactPicture.jpg</t:Name>\
                 <t:ContentType>{}</t:ContentType><t:IsContactPhoto>true</t:IsContactPhoto><t:Content>{}</t:Content>\
                 </t:FileAttachment></m:Attachments></m:CreateAttachment>",
                esc(id),
                crate::picture_media(data),
                quatrelle_model::vcard::base64_encode(data)
            ),
        )?;
    }
    for old in before {
        let gone = call_item(
            c,
            &format!("<m:DeleteAttachment><m:AttachmentIds><t:AttachmentId Id=\"{}\"/></m:AttachmentIds></m:DeleteAttachment>", esc(&old)),
        );
        match gone {
            Ok(_) | Err(NetError::Gone(_)) => {}
            Err(e) => return Err(e),
        }
    }
    let m = call_item(
        c,
        &format!(
            "<m:UpdateItem ConflictResolution=\"AlwaysOverwrite\"><m:ItemChanges><t:ItemChange><t:ItemId Id=\"{}\"/><t:Updates>\
             <t:SetItemField>{HAS_PICTURE}<t:Contact><t:ExtendedProperty>{HAS_PICTURE}<t:Value>{}</t:Value></t:ExtendedProperty></t:Contact>\
             </t:SetItemField></t:Updates></t:ItemChange></m:ItemChanges></m:UpdateItem>",
            esc(id),
            bytes.is_some()
        ),
    )?;
    let (new, key) = new_id(&m);
    Ok(Some((if new.is_empty() { id.to_string() } else { new }, key)))
}
