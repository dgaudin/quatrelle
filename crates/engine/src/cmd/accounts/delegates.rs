// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: an Exchange mailbox's delegates (Outlook's Delegate Access) read, and changed only
//! with `confirm`, after the summary. None of them opens a dialog, and none is an agent's
//! ([`Session::agent_command`]).

use super::*;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("delegates.open", "Delegates", "File › Info › Account", |s, v| s.open_delegates(p::req_str(v, "account")?))
            .params(r#"{"account": string} (an Exchange account, connected: who acts for the mailbox's owner; the server's answer comes in after)"#)
            .asks(),
        CommandSpec::new("delegates.save", "Change delegates", "File › Info › Account", |s, v| {
            s.save_delegates(v, p::bool(v, "confirm").unwrap_or(false))
        })
        .params(
            r#"{"delegates": [{"address": string, "sid"?: string (one listed without an address), "name"?: string, "calendar"?, "tasks"?, "inbox"?, "contacts"?, "notes"?, "journal"?: "none"|"reviewer"|"author"|"editor", "copies"?: bool (of the meeting requests: an editor of the calendar alone), "private"?: bool (sees what's private)}] (the whole list: someone left out is taken off, and what isn't said of someone listed stays as it is; someone new edits the calendar and the tasks and receives copies unless said otherwise), "delivery"?: "delegatesAndInform"|"delegatesOnly"|"delegatesAndMe" (where the meeting requests go once someone receives copies), "confirm"?: bool} (the delegates open first; without confirm only the summary of what changes, nothing written; with it, written person by person, then read again)"#,
        )
        .asks(),
        CommandSpec::new("delegates.reread", "Read the delegates again", "File › Info › Account", |s, _| s.reread_delegates()).asks(),
        CommandSpec::new("delegates.close", "Close delegates", "File › Info › Account", |s, _| s.close_delegates()).asks(),
    ]
}
