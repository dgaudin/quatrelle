// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Who sends a meeting's invitations and answers when its calendar's server could send them
//! itself (CalDAV scheduling, RFC 6638): Quatrelle does, so each guest gets one invitation and the
//! organizer one answer, wherever they are, whatever the server's settings (some mail them, some
//! mail no one outside, some mail everyone).
//!
//! On a server that schedules, Quatrelle's copy of the user's own meeting says
//! `SCHEDULE-AGENT=CLIENT` on the organizer (some servers read only that one) and on every guest
//! (others read those): the server then mails nobody, though it may still put the meeting in
//! the calendars of its own users.
//!
//! A guest's copy Quatrelle puts in the calendar itself, of a meeting the server never had (an
//! invitation from elsewhere), says so too, once answered, and carries a mark of its own
//! ([`GUEST_COPY`]): the server sends no answer for it, Quatrelle does, and the user's other
//! computers know it from the mark. A meeting the server put in the calendar itself (a
//! colleague's on the same server) is answered there, and the server takes the answer to the
//! organizer.
//!
//! None of this is ever written in an invitation, an answer or a file (RFC 6638 §7.1), and none
//! of it is taken from one: a stranger's message doesn't say who sends a meeting's messages.

use super::*;

/// The line that marks a guest's own copy of a meeting, put in the calendar by Quatrelle from
/// the invitation's mail (the server never had the meeting, so answers to it go by mail).
pub const GUEST_COPY: &str = "X-QUATRELLE-GUEST-COPY";

/// `SCHEDULE-AGENT=CLIENT` (any case, quoted or not).
pub(super) fn schedule_agent_client(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim().trim_matches('"').trim().eq_ignore_ascii_case("CLIENT"))
}

/// A `SCHEDULE-STATUS` saying the server delivered the message, or will: a code `1.x` (pending)
/// or `2.x` (delivered) among those listed, each written as RFC 6638 §3.2.9 has it (digits, then
/// one or two dotted groups of digits). Anything else says nothing.
pub(super) fn server_delivered(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim().trim_matches('"').split(',').any(|c| delivered_code(c.trim())))
}

/// One status code that says delivered, or pending.
fn delivered_code(code: &str) -> bool {
    let mut groups = code.split('.');
    let Some(class) = groups.next() else { return false };
    let rest: Vec<&str> = groups.by_ref().take(3).collect();
    let digits = |g: &str| !g.is_empty() && g.bytes().all(|b| b.is_ascii_digit());
    matches!(class, "1" | "2") && (1..=2).contains(&rest.len()) && rest.iter().all(|g| digits(g))
}

/// Whether a line kept as written is the mark of a guest's own copy (its name, any case).
pub(super) fn is_guest_copy_line(raw: &str) -> bool {
    let name = raw.split([':', ';']).next().unwrap_or("");
    name.trim().eq_ignore_ascii_case(GUEST_COPY)
}

/// Whether this is a guest's own copy of a meeting that Quatrelle put in the calendar.
pub fn is_guest_copy(e: &CalEvent) -> bool {
    e.extra.iter().any(|l| is_guest_copy_line(l))
}

/// Mark a guest's own copy of a meeting (once). The mark goes first among the lines kept, so it
/// is never inside one of the components they hold (an alarm cut short).
pub fn mark_guest_copy(e: &mut CalEvent) {
    if !is_guest_copy(e) {
        e.extra.insert(0, format!("{GUEST_COPY}:TRUE"));
    }
}

/// What a message (iTIP) can't say: who sends the meeting's messages, what a server delivered,
/// and that it's a copy of the user's.
pub(super) fn forget(e: &mut CalEvent) {
    e.client_scheduled = false;
    e.server_delivered = false;
    e.extra.retain(|l| !is_guest_copy_line(l));
}
