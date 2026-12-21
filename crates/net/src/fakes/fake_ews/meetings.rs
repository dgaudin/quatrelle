// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake EWS server: a meeting's invitations or update go to someone. Asked to send them
//! (anything but `SendToNone`), Exchange refuses the change of an appointment with no guest to
//! send to, or with a guest it won't take, and leaves the item as it was. An answer to a
//! meeting can be refused too.

use super::*;

impl Data {
    /// The refusal of an appointment (as it would be once created or changed) sent so, if any.
    pub(super) fn refuses_recipients(&self, item: &El, how: Option<&str>) -> Option<String> {
        if item.name != "CalendarItem" || how.is_none_or(|h| h == "SendToNone") {
            return None;
        }
        let mut found = Vec::new();
        for list in ["RequiredAttendees", "OptionalAttendees", "Resources"] {
            if let Some(l) = item.child(list) {
                l.all("EmailAddress", &mut found);
            }
        }
        // The mailbox itself isn't someone to send to.
        let me = format!("{USER}@");
        let guests: Vec<String> = found.iter().map(|e| e.text.trim().to_ascii_lowercase()).filter(|g| !g.starts_with(&me)).collect();
        let text = if guests.is_empty() {
            "At least one recipient isn't valid., A message can't be sent because it contains no recipients.".to_string()
        } else if guests.iter().any(|g| self.refused_guests.contains(g)) {
            "At least one recipient isn't valid.".to_string()
        } else {
            return None;
        };
        let text = self.recipient_refusal_text.clone().unwrap_or(text);
        // A refused guest whose address starts `odd-` is answered under another code, the words
        // the same: the on-premises server's real code was never seen, only its message.
        let code = if guests.iter().any(|g| g.starts_with("odd-") && self.refused_guests.contains(g)) {
            "ErrorRecipientNotFound"
        } else {
            "ErrorInvalidRecipients"
        };
        Some(format!("<m:R ResponseClass=\"Error\"><m:MessageText>{text}</m:MessageText><m:ResponseCode>{code}</m:ResponseCode></m:R>"))
    }

    /// The refusal of a change that writes a zone (`calendar:StartTimeZone`, `EndTimeZone`) on a
    /// guest's copy of a meeting — one whose `MyResponseType` is the guest's answer, not
    /// "Organizer": the zone is the organizer's, and Exchange refuses the whole change, naming it
    /// (two outside meetings, 04/11). Nothing of the change is kept.
    pub(super) fn refuses_zone(item: &El, updates: &[El]) -> Option<String> {
        let guests_copy = item.name == "CalendarItem" && item.text_of("MyResponseType").is_some_and(|r| r.trim() != "Organizer");
        let zone = updates
            .iter()
            .filter(|u| u.name == "SetItemField")
            .filter_map(|u| u.find("FieldURI").and_then(|f| f.attr("FieldURI")))
            .find(|uri| matches!(*uri, "calendar:StartTimeZone" | "calendar:EndTimeZone"))?;
        guests_copy.then(|| {
            format!(
                "<m:R ResponseClass=\"Error\"><m:MessageText>Set action is invalid for property.</m:MessageText>\
                 <m:ResponseCode>ErrorInvalidPropertySet</m:ResponseCode><m:DescriptiveLinkKey>0</m:DescriptiveLinkKey>\
                 <m:MessageXml><t:FieldURI FieldURI=\"{zone}\"/></m:MessageXml><m:Items/></m:R>"
            )
        })
    }

    /// The refusal of a change setting a field the server keeps for itself on that appointment
    /// ([`Data::unsettable`]), or a rule on a changed occurrence of a series, as grommunio
    /// refuses it; the field named, nothing of the change kept (issue #312).
    pub(super) fn refuses_unsettable(&self, item: &El, updates: &[El]) -> Option<String> {
        let occurrence = matches!(item.text_of("CalendarItemType"), Some("Exception" | "Occurrence"));
        let field = updates
            .iter()
            .filter(|u| u.name == "SetItemField")
            .filter_map(|u| u.find("FieldURI").and_then(|f| f.attr("FieldURI")))
            .find(|uri| self.unsettable.iter().any(|f| f == uri) || (occurrence && *uri == "calendar:Recurrence"))
            // A MAPI property named by its tag, set or taken off, that the server keeps for itself.
            .or_else(|| {
                updates
                    .iter()
                    .filter_map(|u| u.find("ExtendedFieldURI").and_then(|f| f.attr("PropertyTag")))
                    .find(|tag| self.unsettable.iter().any(|f| f.eq_ignore_ascii_case(tag)))
            })?;
        Some(format!(
            "<m:R ResponseClass=\"Error\"><m:MessageText>Set action is invalid for property.</m:MessageText>\
             <m:ResponseCode>ErrorInvalidPropertySet</m:ResponseCode><m:DescriptiveLinkKey>0</m:DescriptiveLinkKey>\
             <m:MessageXml><t:FieldURI FieldURI=\"{field}\"/></m:MessageXml><m:Items/></m:R>"
        ))
    }

    /// The refusal of a sticky note made with its window's size, when that's refused
    /// ([`Data::refuse_note_size`]).
    pub(super) fn refuses_note_size(&self, item: &El) -> Option<String> {
        let size = |p: &El| p.child("ExtendedFieldURI").and_then(|u| u.attr("PropertyId")).is_some_and(|id| id == "35586" || id == "35587");
        (self.refuse_note_size && item.children("ExtendedProperty").any(size)).then(|| {
            "<m:R ResponseClass=\"Error\"><m:MessageText>The extended property attribute combination is invalid.</m:MessageText>\
             <m:ResponseCode>ErrorInvalidExtendedProperty</m:ResponseCode><m:DescriptiveLinkKey>0</m:DescriptiveLinkKey><m:Items/></m:R>"
                .to_string()
        })
    }

    /// The refusal of an answer to a meeting, when answers are refused ([`Data::refuse_answers`]):
    /// the field Exchange names in its `MessageXml`, after the code, as Exchange writes it.
    pub(super) fn refuses_answer(&self) -> Option<String> {
        let (code, text, named) = self.refuse_answers.as_ref()?;
        Some(format!(
            "<m:R ResponseClass=\"Error\"><m:MessageText>{text}</m:MessageText><m:ResponseCode>{code}</m:ResponseCode>\
             <m:DescriptiveLinkKey>0</m:DescriptiveLinkKey><m:MessageXml>{named}</m:MessageXml><m:Items/></m:R>"
        ))
    }
}
