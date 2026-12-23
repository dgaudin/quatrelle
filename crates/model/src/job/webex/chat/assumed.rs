// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is supposed of Webex, and only here: its documentation says it, or says nothing, and no real
//! account has confirmed it yet. Each says how it will be known: a line of `quatrelle-cli webex check`
//! (`docs/webex.md`, section 7), or a try. A line that proves wrong is put right here, and nowhere
//! else.

use crate::pim::teams::ChatMessage;

/// The messages asked for in a page (`max`), and the spaces: of the listing that is read often, and of
/// the whole one. The check: `messages, N asked for`, `spaces, the 100 most recently active`, `spaces,
/// all`.
pub const PAGE: usize = 50;
pub const LIST: usize = 100;
pub const WHOLE: usize = 1_000;

/// The people asked for by their ids at once (`people?id=`). To be tried.
pub const PEOPLE_AT_ONCE: usize = 85;

/// Whether a space's `lastActivity` moves with each of its messages: the list then says which spaces to
/// read. Whatever this says, a space left behind its own messages is noticed, and every space is read
/// again in turn; `false` has them all read so from the start, and more often. The check:
/// `lastActivity`, and with `--say` whether a message moved it.
pub const ACTIVITY_FOLLOWS: bool = true;

/// How long a listing of Webex's, or a `lastActivity`, may be behind what was just done, in
/// milliseconds: until then what isn't in it isn't gone. To be tried: a message listed as it is sent.
pub const LAG_MS: i64 = 60_000;

/// The longest message, in bytes of what is sent (the Markdown, when it is written so). To be tried: one
/// of 7,439 bytes, one of 7,440.
pub const LONGEST: usize = 7_439;

/// How many times a message can be edited. To be tried: an eleventh edit.
pub const EDITS: u32 = 10;

/// Who a mention of everyone is for, in place of a person's id (`<@all>`). To be tried.
pub const EVERYONE: &str = "all";

/// Where the files of messages are, under the API's address. The check: `files`, their hosts.
pub const CONTENTS: &str = "contents/";

/// How a title or a text begins that Webex's key server left encrypted. The check: `spaces damaged`.
pub const SEALED: &str = "eyJ";

/// The permissions reading a chat takes, and the one writing takes: never full access (`spark:all`).
/// The check: `permissions granted`; whether the meetings stay signed in, its last question.
pub const CHAT_SCOPES: [&str; 5] = ["spark:rooms_read", "spark:messages_read", "spark:memberships_read", "spark:people_read", "spark:kms"];
pub const CHAT_WRITE_SCOPE: &str = "spark:messages_write";

/// A space can be opened in the Webex application by its id (`webexteams://im?space=`). To be tried, on
/// each system, with the id decoded.
pub const SPACE_LINKS: bool = false;

/// The message an answer to `m` is sent as an answer to (`parentId`): the first of its thread, as Webex
/// is supposed to have one level of answers. The check: `replies`.
pub fn reply_parent(m: &ChatMessage) -> &str {
    m.thread.as_ref().map(|t| t.root.as_str()).filter(|root| !root.is_empty()).unwrap_or(&m.id)
}

/// Whether a sign-in's error code says that the organisation doesn't allow the integration. The check:
/// `sign-in: no (the page came back with the error code …)`.
pub fn refused_by_admin(code: &str) -> bool {
    code == "policy_denied"
}
