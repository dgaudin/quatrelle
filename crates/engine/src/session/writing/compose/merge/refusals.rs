// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Why a mail merge can't be begun, changed or sent, in the engine's words: the window says them
//! in the person's language ([`MERGE_REFUSALS`], which every catalog has).

/// Each written once, and all of them in [`MERGE_REFUSALS`].
macro_rules! refusals {
    ($($name:ident = $words:literal;)*) => {
        $(pub(in crate::session) const $name: &str = $words;)*
        pub const MERGE_REFUSALS: &[&str] = &[$($name),*];
    };
}

refusals! {
    // A reply or a forward: its thread is between the people in it.
    ANSWER = "a reply or a forward can't be a mail merge";
    COPIES = "empty Cc and Bcc: whoever is there would get every message of the mail merge";
    SEALED = "a mail merge can't be signed or encrypted: turn Sign and Encrypt off";
    FILE_GONE = "take the mail merge's list again: a draft doesn't keep it";
    BOTH_LISTS = "empty To: the people of the mail merge are the file's";
    NO_ONE = "the mail merge has no one to write to";
    TOO_MANY = "a mail merge writes to 1,000 people at most";
    TOO_BIG = "the messages of the mail merge come to more than 200 MB together: share the files as links instead";
    NONE_CHOSEN = "choose the contacts to write to";
    FOLLOW_UPS = "too many messages sent are being followed up already: take the follow-up flag off the mail merge";
    INSTEAD_LONG = "what's written in place of the empty fields is too long";
    FILE_BIG = "this file is too big for a list of people";
    SPREADSHEET = "this is a spreadsheet's workbook: save it as CSV, then take that file";
    FILE_EMPTY = "this file has no one in it";
    FILE_NO_ADDRESS = "no column of this file has email addresses";
    // How many it has.
    FILE_LONG = "a mail merge writes to 1,000 people at most, and this file has: {error}";
    CANCELLED = "the mail merge was cancelled";
    // Sent, and kept back a few seconds for its Send to be undone.
    CHANGED = "the mail merge's list changed as it waited: press Send to see again what would go";
    UNEXPECTED = "an internal error stopped the mail merge: nothing of it was sent";
    NOT_ALL_THERE = "some messages of the mail merge aren't in the Outbox: none of them is sent";
    NOT_KEPT = "the Outbox couldn't keep it: {error}";
    // Said when everyone in To and Cc is to be put in Bcc.
    HIDDEN_ALREADY = "nobody sees anybody else's address in a mail merge";
}

/// `refusal` with what follows it.
pub(super) fn with(refusal: &str, error: impl std::fmt::Display) -> String {
    refusal.replace("{error}", &error.to_string())
}
