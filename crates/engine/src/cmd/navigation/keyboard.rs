// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: what classic Outlook's keys reach from any module and nothing here did yet (the
//! Inbox, a meeting request, Flag for Follow Up's Custom, Advanced Find), and what only
//! Quatrelle's window does (its panes, the ribbon's letters). A key opens the window's form; run
//! by an agent or the command line, each takes what the form would have asked.

use super::*;
use quatrelle_model::search::Advanced;

/// What the window alone does, said to an agent or the command line.
const IN_THE_WINDOW: &str = "only in Quatrelle's window, with the keyboard";

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("folder.inbox", "Go to the Inbox", "Folder pane", inbox)
            .key("Mod+Shift+I")
            .params(r#"{"account"?: string (default: the account of the folder shown)}"#)
            .when(has_account),
        CommandSpec::new("event.createMeeting", "New meeting", "Calendar › New meeting", |s, v| {
            if s.agent_writes_to("event.createMeeting", v).is_empty() {
                return Err(CmdError::Params("`attendees` is required: a meeting has guests (event.create makes an appointment)".into()));
            }
            s.run("event.create", v)
        })
        .key("Mod+Shift+Q")
        .params(r#"{"attendees": "a@x, Name <b@y>" (invited by mail), … the fields of event.create}"#)
        .asks(),
        CommandSpec::new("mail.flagCustom", "Flag for follow-up, with its dates", "Home › Tags › Follow Up › Custom", |s, v| {
            if !["start", "due", "reminder", "title"].iter().any(|k| v.get(k).is_some()) {
                return Err(CmdError::Params("`start`, `due`, `reminder` or `title` is required (mail.flag flags without)".into()));
            }
            super::super::home::flag(s, v)
        })
        .key("Mod+Shift+G")
        .params(r#"{"start"?: "YYYY-MM-DD"|"none", "due"?: "today"|"tomorrow"|"thisWeek"|"nextWeek"|"none"|"YYYY-MM-DD", "reminder"?: "YYYY-MM-DDTHH:MM"|unix seconds|"none", "title"?: string|"none"}"#)
        .on_selection(has_selection),
        CommandSpec::new("search.advanced", "Advanced search", "Search box", advanced)
            .key("Mod+Shift+F")
            .params(r#"{"words"?: string (anywhere), "from"?: string, "to"?: string (To or Cc), "subject"?: string, "body"?: string, "attachments"?: bool, "unread"?: bool, "flagged"?: bool, "important"?: bool, "other"?: string (terms as search.run's query takes them)}"#),
        CommandSpec::new("view.nextPane", "Next pane", "Keyboard", |_, _| Err(CmdError::Disabled(IN_THE_WINDOW.into()))).key("F6"),
        CommandSpec::new("view.previousPane", "Previous pane", "Keyboard", |_, _| Err(CmdError::Disabled(IN_THE_WINDOW.into()))).key("Shift+F6"),
        CommandSpec::new("view.keyTips", "Show the ribbon's letters", "Keyboard", |_, _| Err(CmdError::Disabled(IN_THE_WINDOW.into()))).key("F10"),
    ]
}

/// The Inbox of the account named, or of the folder shown, in the Mail module.
fn inbox(s: &mut Session, v: &Value) -> CmdResult {
    let account = match p::str(v, "account") {
        Some(id) => s.account(id).ok_or_else(|| CmdError::Params(format!("no account `{id}`")))?,
        None => s.current_account().ok_or_else(|| CmdError::Disabled("add an account first".into()))?,
    };
    let id = account.config.id.clone();
    let folder =
        account.folder(FolderRole::Inbox).map(|f| f.path.clone()).ok_or_else(|| CmdError::Disabled("this account has no Inbox yet".into()))?;
    s.module = crate::Module::Mail;
    s.open_view(View::Folder { account: id.clone(), folder: folder.clone() });
    Ok(json!({"account": id, "folder": folder, "messages": s.list.len()}))
}

/// The advanced search's fields, searched as the search box would.
fn advanced(s: &mut Session, v: &Value) -> CmdResult {
    let text = |k: &str| p::str(v, k).unwrap_or_default().to_string();
    let on = |k: &str| p::bool(v, k).unwrap_or(false);
    let form = Advanced {
        words: text("words"),
        from: text("from"),
        to: text("to"),
        subject: text("subject"),
        body: text("body"),
        attachments: on("attachments"),
        unread: on("unread"),
        flagged: on("flagged"),
        important: on("important"),
        rest: text("other"),
    };
    let query = form.to_query();
    if query.is_empty() {
        return Err(CmdError::Params("one field at least is required".into()));
    }
    s.module = crate::Module::Mail;
    s.run("search.run", &json!({"query": query, "remember": true}))
}
