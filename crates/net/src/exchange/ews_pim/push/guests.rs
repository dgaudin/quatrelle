// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A meeting's guests the server lists that a list written from here keeps (adapted from upstream
//! 9243904a). Exchange names some by an address of its own (`EX`, without "@": a colleague
//! inside the organisation, one gone from it): never read here, they were left out of each list
//! written, and so taken off the meeting on the server. And a guest missing here is taken off
//! only while the server's copy is the one read: changed there since (a guest's answer, Outlook),
//! one missing here may have been put in there, and stays; that's said.

use super::*;

/// Exchange's lists of guests, as an update names them.
const LISTS: [&str; 3] = ["RequiredAttendees", "OptionalAttendees", "Resources"];

/// The fields of those lists.
pub(super) const FIELDS: [&str; 3] = ["calendar:RequiredAttendees", "calendar:Resources", "calendar:OptionalAttendees"];

/// Whether a field is one of those lists.
pub(super) fn is_list(uri: &str) -> bool {
    FIELDS.contains(&uri)
}

/// Guests read of each list, at most (as an appointment is read): those past them, never shown
/// here, stay.
const MAX_GUESTS: usize = 500;

/// Guests of each list kept, at most: Exchange's lists hold far fewer.
const MAX_KEPT: usize = 5000;

/// The server's guests a list written from here keeps, list by list, as the server has them.
#[derive(Default)]
pub(super) struct Kept {
    lists: [String; 3],
    /// Whether a guest missing here stayed, the server's copy changed since it was read.
    pub(super) stayed: bool,
}

impl Kept {
    /// The guests of the server's copy `theirs` a list written from `e` keeps: those named by no
    /// address of the internet's, those past the ones read, and, that copy changed since it was
    /// read (`as_read` false), those `e` hasn't; and, how the meeting was when changed here
    /// known (`was`), those it didn't have: put in there since, never taken off here. The user
    /// (`me`) isn't a guest of their own meeting.
    pub(super) fn of(theirs: &El, e: &CalEvent, was: Option<&CalEvent>, me: &str, as_read: bool) -> Self {
        let has = |x: &CalEvent, email: &str| x.attendees.iter().any(|g| g.email.trim().eq_ignore_ascii_case(email));
        let mut kept = Self::default();
        for (list, out) in LISTS.iter().zip(kept.lists.iter_mut()) {
            for (n, a) in theirs.child(list).into_iter().flat_map(|l| l.children("Attendee")).take(MAX_KEPT).enumerate() {
                let Some(m) = a.find("Mailbox") else { continue };
                let email = text(m, "EmailAddress");
                let email = email.trim();
                let servers_own = !email.contains('@');
                let missing = !email.eq_ignore_ascii_case(me) && !has(e, email);
                let put_in_there = missing && was.is_some_and(|w| !has(w, email));
                let unread = n >= MAX_GUESTS;
                if servers_own || (missing && (unread || !as_read || put_in_there)) {
                    out.push_str(&as_listed(m));
                    kept.stayed |= missing && !servers_own && !unread && !as_read && !put_in_there;
                }
            }
        }
        kept
    }

    /// Those kept of every list, as written back.
    pub(super) fn written(&self) -> String {
        self.lists.concat()
    }

    /// Those kept of the list a field names (`calendar:RequiredAttendees`…); none for another.
    pub(super) fn of_field(&self, uri: &str) -> &str {
        let list = uri.strip_prefix("calendar:").unwrap_or("");
        LISTS.iter().position(|l| *l == list).and_then(|i| self.lists.get(i)).map_or("", String::as_str)
    }

    /// The list a field writes (`x`, `<t:RequiredAttendees>…</t:RequiredAttendees>`) with those
    /// kept of it after the guests it has here.
    pub(super) fn with_kept(&self, uri: &str, x: String) -> String {
        let more = self.of_field(uri);
        let close = format!("</t:{}>", uri.strip_prefix("calendar:").unwrap_or(""));
        match x.strip_suffix(close.as_str()) {
            Some(head) if !more.is_empty() => format!("{head}{more}{close}"),
            _ => x,
        }
    }
}

/// A guest as the server lists them, written back as they were: their name, their address, its
/// kind (`RoutingType`: `EX`) and the kind of mailbox. Written as an address of the internet's,
/// Exchange refused the change.
fn as_listed(m: &El) -> String {
    let part = |name: &str| {
        let v = text(m, name);
        let v = v.trim();
        if v.is_empty() { String::new() } else { format!("<t:{name}>{}</t:{name}>", esc(v)) }
    };
    format!("<t:Attendee><t:Mailbox>{}{}{}{}</t:Mailbox></t:Attendee>", part("Name"), part("EmailAddress"), part("RoutingType"), part("MailboxType"))
}
