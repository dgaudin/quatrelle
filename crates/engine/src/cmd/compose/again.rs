// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: a message sent again, or made the start of a new one
//! (`session/writing/reopen/again.rs`). They open a message to write; Send sends it.

use super::*;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("mail.resend", "Send again", "Message window › Actions", |s, v| take_up(s, v, false)).params(
            r#"{"key"?: string (a message; else the one open), "confirmed"?: bool (without it, what is to be known first (someone else wrote it, its encryption is lost) is answered as {"ask": [...]} and nothing opens; the user's to say, refused from an AI agent)} (one's own message opens in a window to write in, with its recipients, Bcc too when its copy has them, its text, pictures, files and options; nothing is sent)"#,
        ),
        CommandSpec::new("mail.editAsNew", "Edit as new message", "Message window › Actions", |s, v| take_up(s, v, true)).params(
            r#"{"key"?: string (a message; else the one open), "confirmed"?: bool (as mail.resend's)} (a new message, from the user, started from any one: its To and Cc, subject, text, pictures and files; out of its conversation; nothing is sent)"#,
        ),
    ]
}

fn take_up(s: &mut Session, v: &Value, as_new: bool) -> CmdResult {
    let key = match v.get("key") {
        Some(_) => Some(parse_key(v).ok_or_else(|| CmdError::Params("`key` is not a message (account:validity:uid:folder)".into()))?),
        None => None,
    };
    s.take_up_again(key, as_new, p::bool(v, "confirmed").unwrap_or(false))
}
