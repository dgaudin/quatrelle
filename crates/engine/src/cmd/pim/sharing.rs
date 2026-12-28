// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Commands: what's shared between people — another mailbox opened in an Exchange account, other
//! people's calendars opened by their address, calendars subscribed to by their links; a folder's
//! permissions on its Exchange server, read and written (only with `confirm`, after the summary),
//! a calendar or contacts shared with someone. None of these opens a dialog.

use super::*;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("account.openMailbox", "Open another mailbox", "Folder pane › Account", |s, v| {
            s.open_shared_mailbox(p::str(v, "account"), p::req_str(v, "email")?, p::bool(v, "calendar").unwrap_or(true))
        })
        .params(r#"{"email": string (a shared mailbox, or someone's who made you a delegate), "account"?: string (an Exchange or Microsoft 365 account), "calendar"?: bool (its calendar too; default true)}"#)
        .when(|s| if s.accounts.iter().any(|a| a.config.graph.is_some() || a.config.ews.is_some()) { None } else { Some("add an Exchange or Microsoft 365 account first") }),
        CommandSpec::new("account.closeMailbox", "Close another mailbox", "Folder pane › Account", |s, v| {
            s.close_shared_mailbox(p::str(v, "account"), p::req_str(v, "email")?)
        })
        .params(r#"{"email": string, "account"?: string}"#),
        CommandSpec::new("calendar.openShared", "Open shared calendar", "Calendar", |s, v| s.open_shared_calendar(p::str(v, "account"), p::req_str(v, "email")?))
            .params(r#"{"email": string (whose calendar), "account"?: string (an Exchange account; else the first)}"#),
        CommandSpec::new("calendar.closeShared", "Close shared calendar", "Calendar", |s, v| {
            s.close_shared_calendar(p::str(v, "account"), p::req_str(v, "email")?)
        })
        .params(r#"{"email": string, "account"?: string (the one it's open in; else the first that has it)}"#),
        CommandSpec::new("calendar.subscribe", "Subscribe to a calendar", "Calendar", |s, v| {
            s.subscribe_calendar(p::str(v, "account"), p::req_str(v, "url")?, p::str(v, "name"))
        })
        .params(r#"{"url": string (an iCal or webcal:// link), "name"?: string, "account"?: string (else the one on screen)}"#).asks(),
        CommandSpec::new("calendar.unsubscribe", "Remove a subscribed calendar", "Calendar", |s, v| s.unsubscribe_calendar(p::req_str(v, "calendar")?))
            .params(r#"{"calendar": string (its id, or its link)}"#),
        CommandSpec::new("calendar.keepLocal", "Hide the not-synced notice", "Calendar", |s, v| s.keep_calendar_local(p::req_str(v, "account")?))
            .params(r#"{"account": string}"#),
        CommandSpec::new("calendar.refreshSubscribed", "Refresh subscribed calendars", "Calendar", |s, v| {
            s.refresh_web_calendars(p::str(v, "calendar"))
        })
        .params(r#"{"calendar"?: string (one, by its id; else all)}"#),
        CommandSpec::new("folder.permissions", "Folder permissions", "Folder › Properties", |s, v| {
            let folder = Session::permission_folder(p::req_str(v, "kind")?, p::str(v, "id").unwrap_or(""))?;
            s.folder_permissions(p::req_str(v, "account")?, folder)
        })
        .params(r#"{"account": string, "kind": "mail"|"calendar"|"contacts"|"tasks", "id": string (a mail folder's path; a calendar's, address book's or task list's id; empty for the account's own Tasks)} (one of the account's own folders, on an Exchange server, a calendar on Microsoft 365, or a calendar, task list or address book on a CalDAV or CardDAV server: the server's answer comes in after)"#)
        .asks(),
        CommandSpec::new("folder.findPeople", "Find people to share with", "Folder › Properties", |s, v| s.find_sharees(p::req_str(v, "text")?))
            .params(r#"{"text": string (part of a name or address)} (the people and groups of the calendar server, for the folder whose permissions are open, on a server that shares with its own people alone, as Nextcloud: its answer comes in after)"#).asks(),
        CommandSpec::new("folder.setPermissions", "Change folder permissions", "Folder › Properties", |s, v| {
            let entries = s.permission_entries(v)?;
            s.set_folder_permissions(entries, p::bool(v, "confirm").unwrap_or(false))
        })
        .params(r#"{"entries": [{"who": {"kind": "default"|"anonymous"|"user"|"external"|"principal", "address"?: string, "name"?: string, "sid"?: string, "identity"?: string, "href"?: string}, "level"?: "owner"|"publishingEditor"|"editor"|"publishingAuthor"|"author"|"noneditingAuthor"|"reviewer"|"contributor"|"freeBusyTimeAndSubjectAndLocation"|"freeBusyTimeOnly"|"none", "rights"?: {"createItems", "createSubfolders", "folderOwner", "folderContact", "folderVisible": bool, "edit", "delete": "none"|"owned"|"all", "read": "none"|"timeOnly"|"timeAndSubjectAndLocation"|"fullDetails"}}], "confirm"?: bool} (the folder's whole set, in the window open; without confirm only the summary of what changes, nothing written; with it, written then read again)"#).asks(),
        CommandSpec::new("folder.rereadPermissions", "Read the permissions again", "Folder › Properties", |s, _| s.reread_permissions()),
        CommandSpec::new("folder.closePermissions", "Close folder permissions", "Folder › Properties", |s, _| s.close_permissions()),
        CommandSpec::new("calendar.share", "Share calendar", "Calendar › Home › Share", |s, v| {
            let notice = (p::str(v, "subject").unwrap_or(""), p::str(v, "body").unwrap_or(""));
            s.share_folder("calendar", p::req_str(v, "calendar")?, p::req_str(v, "email")?, p::req_str(v, "level")?, notice, p::bool(v, "confirm").unwrap_or(false))
        })
        .params(r#"{"calendar": string, "email": string (their address; on a server that shares with its own people alone, whom folder.findPeople found: their address or href), "level": "freeBusyTimeOnly"|"freeBusyTimeAndSubjectAndLocation"|"reviewer"|"editor", "subject"?: string, "body"?: string, "confirm"?: bool} (its permissions open first; without confirm only the summary; with it, written, read again, then a notice to them opened as a draft: nothing is sent)"#).asks(),
        CommandSpec::new("calendar.invitations", "Calendars shared with me", "Calendar › Home › Open calendar", |s, v| s.share_invitations(p::str(v, "account")))
            .params(r#"{"account"?: string (one whose calendars are on a CalDAV server; else the first)} (those a server holds until they're accepted: its answer comes in after)"#).asks(),
        CommandSpec::new("calendar.answerInvitation", "Answer a calendar shared with me", "Calendar › Home › Open calendar", |s, v| {
            s.answer_share_invitation(p::req_str(v, "id")?, p::bool(v, "accept").ok_or_else(|| CmdError::Params("accept: true or false".into()))?)
        })
        .params(r#"{"id": string (an invitation's, of those calendar.invitations read), "accept": bool} (accepted, the calendar comes with the sync that follows)"#).asks(),
        CommandSpec::new("calendar.closeInvitations", "Close the calendars shared with me", "Calendar › Home › Open calendar", |s, _| s.close_invitations()),
        CommandSpec::new("contacts.share", "Share contacts", "People › Home › Share", |s, v| {
            let notice = (p::str(v, "subject").unwrap_or(""), p::str(v, "body").unwrap_or(""));
            s.share_folder("contacts", p::req_str(v, "book")?, p::req_str(v, "email")?, p::req_str(v, "level")?, notice, p::bool(v, "confirm").unwrap_or(false))
        })
        .params(r#"{"book": string, "email": string, "level": "reviewer"|"editor", "subject"?: string, "body"?: string, "confirm"?: bool} (as calendar.share)"#).asks(),
        CommandSpec::new("contacts.openShared", "Open shared contacts", "People › Home › Share", |s, v| {
            s.open_shared_folder(crate::SharedFolder::Contacts, p::str(v, "account"), p::req_str(v, "email")?)
        })
        .params(r#"{"email": string (whose Contacts), "account"?: string (an Exchange account; else the first)} (read-only, read at the next sync, which starts now)"#),
        CommandSpec::new("contacts.closeShared", "Close shared contacts", "People", |s, v| {
            s.close_shared_folder(crate::SharedFolder::Contacts, p::str(v, "account"), p::req_str(v, "email")?)
        })
        .params(r#"{"email": string, "account"?: string (the one it's open in; else the first that has it)}"#),
        CommandSpec::new("tasks.openShared", "Open shared tasks", "Tasks › Folder", |s, v| {
            s.open_shared_folder(crate::SharedFolder::Tasks, p::str(v, "account"), p::req_str(v, "email")?)
        })
        .params(r#"{"email": string (whose Tasks), "account"?: string (an Exchange account; else the first)} (read-only, kept apart from the account's own tasks)"#),
        CommandSpec::new("tasks.closeShared", "Close shared tasks", "Tasks", |s, v| {
            s.close_shared_folder(crate::SharedFolder::Tasks, p::str(v, "account"), p::req_str(v, "email")?)
        })
        .params(r#"{"email": string, "account"?: string (the one it's open in; else the first that has it)}"#),
    ]
}
