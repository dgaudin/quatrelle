// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake EWS server's work time: when colleagues work, as `GetUserAvailability` lays it in
//! each one's free/busy view; and the mailbox's own, the work hours document Outlook keeps with
//! the calendar (`GetUserConfiguration`, `CreateUserConfiguration`, `UpdateUserConfiguration`
//! named `WorkHours`), as Exchange keeps it.

use super::*;

/// What the fake keeps of people's work time.
#[derive(Default)]
pub struct WorkTime {
    /// A colleague's `<t:WorkingHours>` element as written in their free/busy view, by address.
    pub working_hours: Vec<(String, String)>,
    /// Each mailbox's work hours document as Outlook wrote it (not base64), by address in lower
    /// case: empty for the account's own.
    pub documents: Vec<(String, String)>,
    /// What an operation on the work hours answers instead: an HTTP status, with no SOAP answer
    /// (a server failing for a while, a proxy's page).
    pub fails: Option<u16>,
}

impl WorkTime {
    /// The `WorkingHours` element of `email`'s free/busy view: none when it isn't set.
    pub(super) fn working_hours_of(&self, email: &str) -> &str {
        self.working_hours.iter().find(|(e, _)| e.eq_ignore_ascii_case(email.trim())).map_or("", |(_, xml)| xml.as_str())
    }

    /// The account's own work hours document, when it has one.
    pub fn own(&self) -> Option<&str> {
        self.documents.iter().find(|(e, _)| e.is_empty()).map(|(_, doc)| doc.as_str())
    }

    /// Set the account's own work hours document (as Outlook writing it).
    pub fn set_own(&mut self, doc: &str) {
        self.documents.retain(|(e, _)| !e.is_empty());
        self.documents.push((String::new(), doc.to_string()));
    }
}

/// Whether an operation is on the configuration named `WorkHours`.
pub(in crate::fakes::fake_ews) fn is_work_hours(op: &El) -> bool {
    op.find("UserConfigurationName").and_then(|n| n.attr("Name")) == Some("WorkHours")
}

/// The mailbox an operation on a configuration names: its address in lower case, empty for the
/// account's own.
fn mailbox_named(op: &El) -> String {
    op.find("EmailAddress").map(|e| e.text.trim().to_ascii_lowercase()).unwrap_or_default()
}

fn refused(code: &str, text: &str) -> String {
    format!("<m:R ResponseClass=\"Error\"><m:MessageText>{text}</m:MessageText><m:ResponseCode>{code}</m:ResponseCode></m:R>")
}

impl Data {
    /// `GetUserConfiguration`'s answer for the work hours: the document in base64, or
    /// `ErrorItemNotFound` when Outlook never wrote one.
    pub(in crate::fakes::fake_ews) fn work_hours_configuration(&self, op: &El) -> String {
        let mailbox = mailbox_named(op);
        match self.work_time.documents.iter().find(|(e, _)| *e == mailbox) {
            Some((_, doc)) => format!(
                "<m:R ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode><m:UserConfiguration>\
                 <t:UserConfigurationName Name=\"WorkHours\"/><t:XmlData>{}</t:XmlData></m:UserConfiguration></m:R>",
                crate::imap::base64(doc.as_bytes())
            ),
            None => refused("ErrorItemNotFound", "The specified object was not found in the store."),
        }
    }

    /// `CreateUserConfiguration` (`create`) or `UpdateUserConfiguration` of the work hours, as
    /// Exchange takes them: a second one made is refused (`ErrorItemSave`), as is one changed
    /// that isn't there (`ErrorItemNotFound`); its `XmlData` must be base64. Any other
    /// configuration is refused.
    pub(super) fn put_work_hours(&mut self, op: &El, create: bool) -> String {
        if !is_work_hours(op) {
            return refused("ErrorInvalidRequest", "Only the work hours are kept here.");
        }
        let mailbox = mailbox_named(op);
        let there = self.work_time.documents.iter().any(|(e, _)| *e == mailbox);
        if create && there {
            return refused("ErrorItemSave", "The user configuration object already exists.");
        }
        if !create && !there {
            return refused("ErrorItemNotFound", "The specified object was not found in the store.");
        }
        let data = op.find("XmlData").map(|x| x.text.trim().to_string()).unwrap_or_default();
        let Some(bytes) = crate::ews::unb64(&data) else { return refused("ErrorInvalidRequest", "XmlData isn't base64.") };
        let doc = String::from_utf8_lossy(&bytes).into_owned();
        self.work_time.documents.retain(|(e, _)| *e != mailbox);
        self.work_time.documents.push((mailbox, doc));
        "<m:R ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode></m:R>".into()
    }
}
