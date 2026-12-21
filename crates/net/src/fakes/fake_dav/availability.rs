// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The fake server's scheduling inbox (RFC 6638 §2.2), when it schedules: the work time it keeps
//! (`calendar-availability`, RFC 7953 §7.2.4), given in CDATA as Stalwart gives it; set with a
//! `PROPPATCH`, refused as SOGo refuses it, or failed with a status given; read, or failed with
//! a status given. And an inbox named on another server, or moved to one.

use super::*;

/// The user's scheduling inbox.
pub const INBOX: &str = "/dav/principals/me/inbox/";

/// A status line, its headers and its body.
pub(super) type Reply = (String, Vec<(&'static str, String)>, String);

/// A multistatus, as answered.
fn found(body: String) -> Reply {
    ("207 Multi-Status".into(), Vec::new(), body)
}

impl Data {
    /// What the scheduling inbox answers, and the principal asked where it is; `None` for any
    /// other request (and for every one when the server doesn't schedule).
    pub(super) fn inbox_answer(&mut self, method: &str, path: &str, body: &str) -> Option<Reply> {
        if !self.schedules {
            return None;
        }
        match (method, path) {
            ("PROPFIND", "/dav/principals/me/") if body.contains("schedule-inbox-URL") => {
                let at = self.inbox_elsewhere.clone().unwrap_or_else(|| INBOX.into());
                let inbox = format!("<c:schedule-inbox-URL><d:href>{}</d:href></c:schedule-inbox-URL>", esc(&at));
                Some(found(multistatus(&[response("/dav/principals/me/", &inbox)])))
            }
            ("PROPFIND" | "PROPPATCH", INBOX) if self.inbox_moved.is_some() => {
                Some(("302 Found".into(), vec![("Location", self.inbox_moved.clone().unwrap_or_default())], String::new()))
            }
            ("PROPFIND", INBOX) if self.availability_unread.is_some() => {
                Some((self.availability_unread.unwrap_or_default().into(), Vec::new(), String::new()))
            }
            ("PROPFIND", INBOX) => {
                let kept = self.availability.as_ref().map(|a| format!("<c:calendar-availability><![CDATA[{a}]]></c:calendar-availability>"));
                Some(found(multistatus(&[response(INBOX, &kept.unwrap_or_default())])))
            }
            ("PROPPATCH", INBOX) => Some(self.set_availability(body)),
            _ => None,
        }
    }

    /// A work time set on the inbox: kept and said so, or refused (`refuses_availability`).
    fn set_availability(&mut self, body: &str) -> Reply {
        if let Some(status) = self.refuses_availability {
            return (status.into(), Vec::new(), String::new());
        }
        let doc = crate::ews::parse(body);
        let Some(value) = doc.find("calendar-availability") else { return ("400 Bad Request".into(), Vec::new(), String::new()) };
        self.availability = Some(value.text.clone());
        found(multistatus(&[response(INBOX, "<c:calendar-availability/>")]))
    }
}
