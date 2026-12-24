// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Which conversation goes with a meeting: an appointment has the link to join it, and so has the
//! meeting's conversation in Teams. The two are written by different programs (Graph, Exchange, an
//! invitation from someone's Outlook), so they are compared by what they name, not letter by letter.
//!
//! What is hostile here: both links; an invitation's is a stranger's. Only links that are Teams' own
//! ([`teams_meeting_url`]) name a meeting, so a link elsewhere never opens a conversation. The most a
//! forged one of Teams' does is show a conversation the user is already in.

use super::super::teams_meeting_url;
use super::assumed;
use crate::mailto::percent_decode;

/// What a link names its meeting by.
#[derive(Debug, PartialEq, Eq)]
enum Named {
    /// The conversation's thread (`/l/meetup-join/19%3ameeting_…%40thread.v2/…`).
    Thread(String),
    /// The meeting's number (`/meet/2412345678901?p=…`).
    Number(String),
}

/// What `url` names, when it is one of Teams' own meeting links, of a shape known. What follows (the
/// message it was made from, the passcode, who invites) isn't what tells a meeting from another.
fn named(url: &str) -> Option<Named> {
    let url = url.trim();
    if !teams_meeting_url(url) {
        return None;
    }
    // Teams' own: `https://<host>` and what follows.
    let path = url.get(8..)?.split(['?', '#']).next()?.split_once('/')?.1;
    let parts: Vec<&str> = path.split('/').collect();
    let is = |i: usize, name: &str| parts.get(i).is_some_and(|p| p.eq_ignore_ascii_case(name));
    let value = |i: usize| parts.get(i).map(|p| percent_decode(p)).filter(|v| !v.is_empty());
    match () {
        _ if is(0, "l") && is(1, "meetup-join") => value(2).map(Named::Thread),
        _ if is(0, "meet") => value(1).map(Named::Number),
        _ => None,
    }
}

/// Whether two links join the same meeting: both Teams' own, both naming the same thread, or the same
/// number. Of two links of different shapes nothing is known: no.
pub fn same_meeting(a: &str, b: &str) -> bool {
    matches!((named(a), named(b)), (Some(a), Some(b)) if a == b)
}

/// Whether the conversation `chat` (its id), whose meeting is joined by `join_url` when Graph said so,
/// is the one of the meeting `link` joins.
pub fn chat_of_meeting(chat: &str, join_url: Option<&str>, link: &str) -> bool {
    let by_thread = || assumed::THREAD_IS_CHAT && matches!(named(link), Some(Named::Thread(t)) if t == chat);
    join_url.is_some_and(|j| same_meeting(j, link)) || by_thread()
}
