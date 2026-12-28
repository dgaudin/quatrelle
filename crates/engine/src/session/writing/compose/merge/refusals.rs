// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Why a mail merge can't be begun, changed or sent, in the engine's words: the window says them
//! in the person's language ([`MERGE_REFUSALS`], which every catalog has).

pub(super) const ANSWER: &str = "a reply or a forward can't be a mail merge";
pub(super) const COPIES: &str = "empty Cc and Bcc: whoever is there would get every message of the mail merge";
pub(super) const SEALED: &str = "a mail merge can't be signed or encrypted: turn Sign and Encrypt off";
pub(super) const FILE_GONE: &str = "take the mail merge's list again: a draft doesn't keep it";
pub(super) const BOTH_LISTS: &str = "empty To: the people of the mail merge are the file's";
pub(super) const NO_ONE: &str = "the mail merge has no one to write to";
pub(super) const TOO_MANY: &str = "a mail merge writes to 1,000 people at most";
pub(super) const TOO_BIG: &str = "the messages of the mail merge come to more than 200 MB together: share the files as links instead";
pub(super) const NONE_CHOSEN: &str = "choose the contacts to write to";
pub(super) const FOLLOW_UPS: &str = "too many messages sent are being followed up already: take the follow-up flag off the mail merge";
pub(super) const INSTEAD_LONG: &str = "what's written in place of the empty fields is too long";
pub(super) const FILE_BIG: &str = "this file is too big for a list of people";
pub(super) const SPREADSHEET: &str = "this is a spreadsheet's own file: save it as CSV there, then take that one";
pub(super) const FILE_EMPTY: &str = "this file has no one in it";
pub(super) const FILE_NO_ADDRESS: &str = "no column of this file has email addresses";
/// Followed by how many it has.
pub(super) const FILE_LONG: &str = "a mail merge writes to 1,000 people at most, and this file has";
pub(super) const CANCELLED: &str = "the mail merge was cancelled";
pub(super) const UNEXPECTED: &str = "an internal error stopped the mail merge: nothing of it was sent";
pub(super) const NOT_ALL_THERE: &str = "some messages of the mail merge aren't in the Outbox: none of them is sent";
/// Followed by why.
pub(super) const NOT_KEPT: &str = "the Outbox couldn't keep it";
/// Said when everyone in To and Cc is to be put in Bcc.
pub(in crate::session) const HIDDEN_ALREADY: &str = "nobody sees anybody else's address in a mail merge";

/// All of them; those followed by something end in `: {error}`.
pub const MERGE_REFUSALS: [&str; 21] = [
    ANSWER,
    COPIES,
    SEALED,
    FILE_GONE,
    BOTH_LISTS,
    NO_ONE,
    TOO_MANY,
    TOO_BIG,
    NONE_CHOSEN,
    FOLLOW_UPS,
    INSTEAD_LONG,
    FILE_BIG,
    SPREADSHEET,
    FILE_EMPTY,
    FILE_NO_ADDRESS,
    "a mail merge writes to 1,000 people at most, and this file has: {error}",
    CANCELLED,
    UNEXPECTED,
    NOT_ALL_THERE,
    "the Outbox couldn't keep it: {error}",
    HIDDEN_ALREADY,
];
