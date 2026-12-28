// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is supposed of Webex, and only here: its documentation says it, or says nothing. Each says how
//! it is known: a line of `quatrelle-cli webex check` (`docs/webex.md`, section 7), or a try. A line that
//! proves wrong is put right here, and nowhere else.
//!
//! **Seen** marks what a real account showed: a free one on 24 December 2026, an organisation's on the
//! 28th; the rest still waits for one.

use crate::pim::teams::ChatMessage;

/// (Seen, and 1,000 messages in one page.) The messages asked for in a page (`max`), and the spaces: of
/// the listing that is read often, and of the whole one. As many as make the fewest requests: a hundred
/// messages fill what was missed, and what is scrolled up to, in half the requests fifty would take. Webex
/// says no more than 1,000 spaces, and nothing of the most messages: given fewer, the rest is asked for.
/// The check: `messages, N asked for`, `spaces, the 100 most recently active`, `spaces, all`.
pub const PAGE: usize = 100;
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

/// Whether a message whose answer was lost, and that a listing read after [`LAG_MS`] doesn't have, is
/// proven not to be there, and is sent again by itself, three times in all. That takes a listing that has
/// the answers to a message too, and is never further behind: `false` until a real account showed both, and
/// its writer is asked. The check, with `--say`: `message sent` and `reply sent`, each `read back`.
pub const ABSENCE_IS_PROOF: bool = false;

/// The longest message, in bytes of what is sent (the Markdown, when it is written so). To be tried: one
/// of 7,439 bytes, one of 7,440.
pub const LONGEST: usize = 7_439;

/// How many times a message can be edited. To be tried: an eleventh edit.
pub const EDITS: u32 = 10;

/// Who a mention of everyone is for, in place of a person's id (`<@all>`). To be tried.
pub const EVERYONE: &str = "all";

/// (Seen, for a person.) Whose mention an element of a message's HTML is, by the value of one of its attributes: a person's
/// the message says it mentions (`people`), or, when it says it mentions `everyone`, [`EVERYONE`]. The
/// element's name isn't supposed. The check: `tags of the html of those that mention someone`.
pub fn mentioned<'a>(value: &str, people: &'a [String], everyone: bool) -> Option<&'a str> {
    if everyone && value == EVERYONE {
        return Some(EVERYONE);
    }
    people.iter().map(String::as_str).find(|id| !id.is_empty() && *id == value)
}

/// (Seen, for a person, with what is typed kept as text.) How a mention is written in Markdown: `<@`, then [`EVERYONE`], or [`PERSON`] and the person's id with,
/// after a `|`, the name shown; then `>`. To be tried, and with it that the characters a person types are
/// text once each has a `\` before it (`\<\@all\>` tells nobody), and that `text` is never Markdown.
pub const PERSON: &str = "personId:";

/// A line break inside a paragraph, in Markdown. To be tried.
pub const BREAK: &str = "  \n";

/// (Seen.) Where the files of messages are, under the API's address. The check: `files`, their hosts.
pub const CONTENTS: &str = "contents/";

/// What Webex answers about a file its antivirus is still at (with a `Retry-After`), one it refused, and
/// one it couldn't look into, which is given all the same when the address says [`UNSCANNED`]: the user
/// takes the risk. To be tried: a file just sent, the harmless one antivirus are tried with, one with a
/// password.
pub const FILE_SCANNING: u16 = 423;
pub const FILE_INFECTED: u16 = 410;
pub const FILE_UNSCANNABLE: u16 = 428;
pub const UNSCANNED: &str = "allow=unscannable";

/// (Seen.) The header that names a file, and the field of a form that holds one, one a message. The check: `a
/// file's head`; and to be tried, a file sent.
pub const FILE_NAMED_BY: &str = "Content-Disposition";
pub const FILE_FIELD: &str = "files";

/// How a title or a text begins that Webex's key server left encrypted. The check: `spaces damaged`.
pub const SEALED: &str = "eyJ";

/// (Seen.) The permissions reading a chat takes, and the one writing takes: never full access (`spark:all`).
/// The check: `permissions granted`; whether the meetings stay signed in, its last question.
pub const CHAT_SCOPES: [&str; 5] = ["spark:rooms_read", "spark:messages_read", "spark:memberships_read", "spark:people_read", "spark:kms"];
pub const CHAT_WRITE_SCOPE: &str = "spark:messages_write";

/// A space can be opened in the Webex application by its id (`webexteams://im?space=`). To be tried, on
/// each system, with the id decoded.
pub const SPACE_LINKS: bool = false;

/// (Seen, for an answer to a first message.) The message an answer to `m` is sent as an answer to
/// (`parentId`): the first of its thread, as Webex
/// is supposed to have one level of answers. The check: `replies`.
pub fn reply_parent(m: &ChatMessage) -> &str {
    m.thread.as_ref().map(|t| t.root.as_str()).filter(|root| !root.is_empty()).unwrap_or(&m.id)
}

/// Whether a sign-in's error code says that the organisation doesn't allow the integration. The check:
/// `sign-in: no (the page came back with the error code …)`.
pub fn refused_by_admin(code: &str) -> bool {
    code == "policy_denied"
}
