// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Commands: Send / Receive, moving around, folders, search, Quick Steps and Search Folders.

use super::compose::{export_pdf, message_headers, save_message, save_messages};
use super::*;
use crate::session::Toward;

mod keyboard;

pub(super) fn commands() -> Vec<CommandSpec> {
    let mut all = keyboard::commands();
    all.extend(vec![
        // Send / Receive
        CommandSpec::new("mail.sync", "Send / Receive all folders", "Send / Receive", |s, _| Ok(json!({"accounts": s.sync_all()})))
            .key("F9")
            .when(can_connect),
        CommandSpec::new("folder.sync", "Update folder", "Send / Receive", sync_folder).key("Shift+F9").when(can_connect),
        CommandSpec::new("account.downloadAll", "Download all", "Send / Receive", |s, v| {
            s.download_all(p::str(v, "account"), p::str(v, "folder"))
        })
        .params(r#"{"account"?: string, "folder"?: string (one folder; else every folder of the account, or of every account): every message not yet on this computer}"#),
        // Download: what's going on, account by account, and what of it stops with nothing lost.
        CommandSpec::new("work.list", "Show progress", "Send / Receive › Download", |s, _| {
            Ok(json!({"work": s.work_lines().iter().map(crate::WorkLine::to_json).collect::<Vec<_>>()}))
        }),
        CommandSpec::new("work.cancelAll", "Cancel all", "Send / Receive › Download", |s, _| s.cancel_all_work())
            .params(r#"{} (stops Download all, the servers' search, imports and folder copies, keeping what's done; never the changes waiting for a server, the Outbox or a draft)"#)
            .when(|s| if s.can_cancel_work() { None } else { Some("nothing going on can be stopped") }),
        CommandSpec::new("edit.undo", "Undo", "Quick access", |s, _| s.undo_last())
            .key("Mod+Z")
            .when(|s| if s.undo.is_empty() { Some("nothing to undo") } else { None })
            // A meeting moved back: its guests hear of it again. Mail goes from one account to
            // another.
            .asks_when(|s, v| !s.agent_writes_to("edit.undo", v).is_empty() || matches!(s.undo.last(), Some(crate::session::Undo::Transfer { .. }))),
        CommandSpec::new("mail.workOffline", "Work offline", "Send / Receive", |s, v| {
            let on = p::bool(v, "on").unwrap_or(!s.prefs.work_offline);
            s.set_work_offline(on);
            Ok(json!({"on": on}))
        })
        .params(r#"{"on"?: bool}"#),
        // Navigation
        CommandSpec::new("folder.open", "Open folder", "Folder pane", open_folder).key("Mod+Y").params(r#"{"account": string, "folder": string}"#),
        CommandSpec::new("folder.unified", "All inboxes", "Folder pane › Favorites", unified).params(r#"{"role"?: "inbox"|"sent"|"drafts"|…}"#),
        CommandSpec::new("mail.showNew", "Show new mail", "Notification area", |s, _| s.show_new_mail()),
        CommandSpec::new("folder.outbox", "Outbox", "Folder pane", |s, _| {
            s.refresh_outbox();
            s.open_view(View::Outbox);
            Ok(json!({"messages": s.list.len()}))
        })
        .key("Mod+Shift+O"),
        CommandSpec::new("outbox.send", "Send now", "Outbox", |s, v| match parse_key(v) {
            Some(k) => s.send_outbox_now(&k),
            None => s.send_outbox(),
        })
        .params(r#"{"key"?: string (one message, even one held back to be sent later or one that may have gone already; else all that are due)}"#)
        .when(|s| if s.outbox.is_empty() { Some("the Outbox is empty") } else { None }).asks(),
        CommandSpec::new("outbox.edit", "Edit queued message", "Outbox", |s, v| {
            let k = parse_key(v).or_else(|| s.reading.as_ref().map(|r| r.key.clone())).ok_or_else(|| CmdError::Params("`key` is required".into()))?;
            s.edit_outbox(&k)
        })
        .params(r#"{"key"?: string}"#),
        // Folder › Actions
        CommandSpec::new("folder.create", "New folder", "Folder › New", |s, v| {
            let account = account_param(s, v)?;
            s.create_folder(&account, p::str(v, "parent").filter(|x| !x.is_empty()), p::req_str(v, "name")?)
        })
        .params(r#"{"name": string, "parent"?: string, "account"?: string}"#)
        .when(has_account),
        CommandSpec::new("folder.rename", "Rename folder", "Folder › Actions", |s, v| {
            let account = account_param(s, v)?;
            s.rename_folder(&account, p::req_str(v, "folder")?, p::req_str(v, "name")?)
        })
        .params(r#"{"folder": string, "name": string, "account"?: string}"#)
        .when(has_account),
        CommandSpec::new("folder.move", "Move folder", "Folder › Actions", |s, v| {
            let account = account_param(s, v)?;
            s.move_folder(&account, p::req_str(v, "folder")?, p::str(v, "parent").filter(|x| !x.is_empty()))
        })
        .params(r#"{"folder": string, "parent"?: string (empty or absent: top level), "account"?: string}"#)
        .when(has_account),
        // On the server, a step at a time; nothing is taken from the folder copied.
        CommandSpec::new("folder.copy", "Copy folder", "Folder › Actions", |s, v| {
            let account = account_param(s, v)?;
            s.copy_folder(&account, p::req_str(v, "folder")?, p::str(v, "parent").filter(|x| !x.is_empty()))
        })
        .params(r#"{"folder": string, "parent"?: string (empty or absent: top level), "account"?: string} (the folder and every folder in it, into another of the same account, on its server: IMAP and Exchange)"#)
        .when(has_account),
        CommandSpec::new("folder.delete", "Delete folder", "Folder › Actions", |s, v| {
            let account = account_param(s, v)?;
            s.delete_folder(&account, p::req_str(v, "folder")?, p::bool(v, "permanent").unwrap_or(false))
        })
        .params(r#"{"folder": string, "permanent"?: bool, "account"?: string}"#)
        .when(has_account).asks(),
        CommandSpec::new("folder.favorite", "Show in Favorites", "Folder › Favorites", |s, v| {
            let account = account_param(s, v)?;
            s.set_favorite(&account, p::req_str(v, "folder")?, p::bool(v, "on"))
        })
        .params(r#"{"folder": string, "on"?: bool, "account"?: string}"#)
        .when(has_account),
        // A shared mailbox's mail left unread when looked at (issue #203). Not an organisation's
        // setting: it names the person's own folders, as Favorites do.
        CommandSpec::new("folder.markReadWhenShown", "Mark as read in the reading pane", "Folder menu", |s, v| {
            let account = account_param(s, v)?;
            s.set_marks_read_when_shown(&account, p::req_str(v, "folder")?, p::bool(v, "on"))
        })
        .params(r#"{"folder": string, "on"?: bool (none: switch; off: its mail and its subfolders' stays unread when shown in the reading pane), "account"?: string}"#)
        .when(has_account),
        CommandSpec::new("folder.countItems", "Show the total number of items", "Folder menu", |s, v| {
            let account = account_param(s, v)?;
            s.set_counts_items(&account, p::req_str(v, "folder")?, p::bool(v, "on"))
        })
        .params(r#"{"folder": string, "on"?: bool (none: switch; off: the folder pane counts its unread mail), "account"?: string}"#)
        .when(has_account),
        // The server keeps these: what other programs show of the mailbox goes by them too.
        CommandSpec::new("folder.unsubscribe", "Unsubscribe from folder", "Folder menu", |s, v| {
            let account = account_param(s, v)?;
            let folder = p::req_str(v, "folder")?.to_string();
            s.set_subscriptions(&account, vec![(folder, false)], None)
        })
        .params(r#"{"folder": string, "account"?: string} (IMAP: no longer shown here; nothing is deleted on the server)"#)
        .when(has_account)
        .asks(),
        CommandSpec::new("folder.subscriptions", "IMAP folders", "Folder menu", |s, v| {
            let account = account_param(s, v)?;
            s.open_subscriptions(&account)
        })
        .params(r#"{"account"?: string} (asks the server for its folders and which are subscribed to)"#)
        .when(has_account),
        CommandSpec::new("folder.closeSubscriptions", "Close IMAP folders", "Folder menu", |s, _| s.close_subscriptions()),
        CommandSpec::new("folder.setSubscriptions", "Change folder subscriptions", "Folder menu › IMAP folders", |s, v| {
            let account = account_param(s, v)?;
            let list = |name: &str, on: bool| -> Result<Vec<(String, bool)>, CmdError> {
                match v.get(name) {
                    None | Some(Value::Null) => Ok(Vec::new()),
                    Some(Value::Array(l)) => l
                        .iter()
                        .map(|p| p.as_str().map(|p| (p.to_string(), on)).ok_or_else(|| CmdError::Params(format!("`{name}` holds folders' paths"))))
                        .collect(),
                    Some(_) => Err(CmdError::Params(format!("`{name}` is a list of folders' paths"))),
                }
            };
            let mut set = list("subscribe", true)?;
            set.extend(list("unsubscribe", false)?);
            s.set_subscriptions(&account, set, p::bool(v, "only"))
        })
        .params(r#"{"subscribe"?: [string], "unsubscribe"?: [string], "only"?: bool (show the subscribed folders alone), "account"?: string}"#)
        .when(has_account)
        .asks(),
        CommandSpec::new("list.open", "Open message", "Message list", open_message).params(r#"{"key": "account:validity:uid:folder"}"#),
        CommandSpec::new("list.select", "Select", "Message list", select).params(r#"{"key": string, "add"?: bool}"#),
        CommandSpec::new("list.selectAll", "Select all", "Message list", select_all).key("Mod+A"),
        // #358: the checkboxes' heading, every message ticked, ticks them all out.
        CommandSpec::new("list.selectNone", "Select none", "Message list", |s, _| {
            s.select_no_message();
            Ok(json!({"selected": s.selection.len()}))
        }),
        CommandSpec::new("list.selectRange", "Select to here", "Message list (Shift+click)", |s, v| {
            let k = key_param(s, v)?;
            s.select_range(&k, p::bool(v, "add").unwrap_or(false))
        })
        .params(r#"{"key": string (from the anchor to it), "add"?: bool (keep the rest selected: Ctrl+Shift+click)}"#),
        // `by`: a key held down repeats faster than a frame; the window sends the presses queued
        // in one as a single step, so only the message landed on is read (and marked read).
        CommandSpec::new("list.next", "Next message", "Message list", |s, v| s.move_focus(Toward::Steps(by(v)))).key("Down / J").params(BY),
        CommandSpec::new("list.prev", "Previous message", "Message list", |s, v| s.move_focus(Toward::Steps(-by(v)))).key("Up / K").params(BY),
        // For keys of the user's own (issue #414).
        CommandSpec::new("list.nextUnread", "Next unread message", "Message list", |s, v| s.step_unread(false, p::bool(v, "folders").unwrap_or(false))).params(UNREAD),
        CommandSpec::new("list.prevUnread", "Previous unread message", "Message list", |s, v| s.step_unread(true, p::bool(v, "folders").unwrap_or(false))).params(UNREAD),
        CommandSpec::new("folderPane.next", "Next folder", "Folder pane", |s, _| s.step_folder(false)),
        CommandSpec::new("folderPane.prev", "Previous folder", "Folder pane", |s, _| s.step_folder(true)),
        CommandSpec::new("folderPane.toggle", "Collapse or expand the folder open", "Folder pane", |s, _| match s.fold_of_open_folder() {
            Some(key) => s.run("view.collapse", &json!({ "key": key })),
            None => Ok(json!({"key": null})),
        }),
        CommandSpec::new("reading.scrollDown", "Scroll the message down", "Reading pane", |s, v| s.scroll_reading(true, v)).params(SCROLL),
        CommandSpec::new("reading.scrollUp", "Scroll the message up", "Reading pane", |s, v| s.scroll_reading(false, v)).params(SCROLL),
        // The window shows them in a list, with the user's own.
        CommandSpec::new("help.keys", "Keyboard shortcuts", "File › Options › General", |_, _| {
            let reg = registry();
            let keys = reg.all().iter().filter(|c| !c.shortcut.is_empty());
            Ok(json!({"keys": keys.map(|c| json!({"keys": c.shortcut, "command": c.id, "label": c.label})).collect::<Vec<_>>()}))
        }),
        CommandSpec::new("list.first", "First message", "Message list", |s, _| s.move_focus(Toward::First)).key("Home"),
        CommandSpec::new("list.last", "Last message", "Message list", |s, _| s.move_focus(Toward::Last)).key("End"),
        CommandSpec::new("list.pageDown", "A page down", "Message list", |s, v| s.move_focus(Toward::By(page(v)))).key("PageDown").params(PAGE),
        CommandSpec::new("list.pageUp", "A page up", "Message list", |s, v| s.move_focus(Toward::By(-page(v)))).key("PageUp").params(PAGE),
        // Shift with them: selected from the anchor to where the focus goes (issue #26).
        CommandSpec::new("list.extendNext", "Select the next message too", "Message list", |s, v| s.extend_selection(Toward::Steps(by(v))))
            .key("Shift+Down")
            .params(BY),
        CommandSpec::new("list.extendPrev", "Select the previous message too", "Message list", |s, v| s.extend_selection(Toward::Steps(-by(v))))
            .key("Shift+Up")
            .params(BY),
        CommandSpec::new("list.extendFirst", "Select to the first message", "Message list", |s, _| s.extend_selection(Toward::First)).key("Shift+Home"),
        CommandSpec::new("list.extendLast", "Select to the last message", "Message list", |s, _| s.extend_selection(Toward::Last)).key("Shift+End"),
        CommandSpec::new("list.extendPageDown", "Select a page down", "Message list", |s, v| s.extend_selection(Toward::By(page(v))))
            .key("Shift+PageDown")
            .params(PAGE),
        CommandSpec::new("list.extendPageUp", "Select a page up", "Message list", |s, v| s.extend_selection(Toward::By(-page(v))))
            .key("Shift+PageUp")
            .params(PAGE),
        CommandSpec::new("list.filter", "Filter", "Message list", filter)
            .params(r#"{"value": "all"|"unread"|"flagged"|"mentioned"|"attachments"|"categorized"|"important"|"toMe"}"#),
        CommandSpec::new("list.messages", "List messages", "Message list", list_messages).params(r#"{"limit"?: number}"#),
        CommandSpec::new("message.read", "Read message", "Reading pane", read_message).params(r#"{"key"?: string}"#),
        // A new-mail notification clicked (issue #273): the message where it is.
        CommandSpec::new("message.reveal", "Show the message in its folder", "A notification", |s, v| {
            let k = parse_key(v).ok_or_else(|| CmdError::Params("`key` is required (account:validity:uid:folder)".into()))?;
            if super::view::told(v)?.is_some_and(|told| s.told_is_another(&told)) {
                return Err(CmdError::Failed("that message isn't there any more".into()));
            }
            s.reveal_message(&k)
        })
        .params(r#"{"key": "account:validity:uid:folder", "messageId"?: string, "date"?: Unix seconds (which message it was: another under that key isn't shown)} (its folder opened, the Focused or Other tab that has it, a filter hiding it lifted)"#),

        CommandSpec::new("message.popOut", "Open in new window", "Message list › Open", |s, v| {
            let k = match parse_key(v) {
                Some(_) => key_param(s, v)?,
                None => s
                    .focus
                    .clone()
                    .or_else(|| s.selection.first().cloned())
                    .or_else(|| s.reading.as_ref().map(|r| r.key.clone()))
                    .ok_or_else(|| CmdError::Disabled("select a message first".into()))?,
            };
            s.pop_out(&k)
        })
        .params(r#"{"key"?: string}"#),
        // Enter in the list opens what's selected, as a double-click does (issue #92): a draft to
        // go on writing, other mail in a window of its own.
        CommandSpec::new("list.openItem", "Open", "Message list › Open", |s, _| {
            let k = s
                .focus
                .clone()
                .or_else(|| s.selection.first().cloned())
                .ok_or_else(|| CmdError::Disabled("select a message first".into()))?;
            let draft = s.view_role() == Some(FolderRole::Drafts) || s.summary(&k).is_some_and(|m| m.flags.draft);
            if draft { s.edit_draft(&k) } else { s.pop_out(&k) }
        })
        .key("Enter"),
        CommandSpec::new("message.closeWindow", "Close the message window", "Message window", |s, v| {
            let k = parse_key(v).ok_or_else(|| CmdError::Params("`key` is required".into()))?;
            s.close_window(&k);
            Ok(json!({"windows": s.windows.len()}))
        })
        .params(r#"{"key": string}"#),
        // Issue #391: a message window goes on to the next message in the list, or back, as
        // Outlook's arrows do.
        CommandSpec::new("message.windowNext", "Next message", "Message window", |s, v| step_window(s, v, 1))
            .key("Ctrl+.")
            .params(r#"{"key": string (the window's message)}"#),
        CommandSpec::new("message.windowPrevious", "Previous message", "Message window", |s, v| step_window(s, v, -1))
            .key("Ctrl+,")
            .params(r#"{"key": string (the window's message)}"#),
        CommandSpec::new("message.source", "View message source", "View › Message (and a message's right-click menu)", message_source)
            .params(r#"{"key"?: string (default: the message read, else the one with the focus), "headers"?: bool (the text: its header only)}"#),
        CommandSpec::new("message.closeSource", "Close the message source", "Message source window", |s, v| {
            let k = parse_key(v).ok_or_else(|| CmdError::Params("`key` is required".into()))?;
            s.close_source(&k);
            Ok(json!({"sources": s.sources.len()}))
        })
        .params(r#"{"key": string}"#),
        CommandSpec::new("message.saveAs", "Save as", "File › Save As", save_message).params(r#"{"path": string (named `.msg`: an Outlook message file), "format"?: "eml"|"msg"}"#).when(has_reading).asks(),
        CommandSpec::new("message.exportPdf", "Save as PDF", "File › Save As", export_pdf)
            .params(r#"{"path": string, "handed"?: bool (handed to a viewer, not saved: written read-only, marked as from the internet; beside the last one when the viewer still has it, answered in `saved`)}"#)
            .when(has_reading).asks(),
        CommandSpec::new("message.headers", "Message headers", "File › Info", message_headers).when(has_reading),
        CommandSpec::new("messages.saveAs", "Save as", "Message list", save_messages).params(r#"{"keys"?: [string], "path"?: string (named `.msg`: an Outlook message file), "dir"?: string, "format"?: "eml"|"msg"}"#).asks(),
        CommandSpec::new("message.showPictures", "Show pictures", "Reading pane", |s, v| s.show_pictures(p::bool(v, "always").unwrap_or(false)))
            .params(r#"{"always"?: bool}"#)
            .when(has_reading).asks(),
        CommandSpec::new("message.blockPictures", "Don't show pictures from this sender", "Reading pane", |s, _| s.block_pictures())
            .when(has_reading),
        // A network share's server whose links open without asking (`trust: false` asks again).
        CommandSpec::new("link.trustShareServer", "Open this server's shares without asking", "Reading pane", |s, v| {
            let server = p::req_str(v, "server")?.trim().to_ascii_lowercase();
            if server.is_empty() || server.len() > 255 || !server.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_')) {
                return Err(CmdError::Params(format!("`{server}` isn't a server's name")));
            }
            let trust = p::bool(v, "trust").unwrap_or(true);
            if trust {
                s.prefs.trusted_share_servers.insert(server.clone());
            } else {
                s.prefs.trusted_share_servers.remove(&server);
            }
            Ok(json!({ "server": server, "trusted": trust }))
        })
        .params(r#"{"server": string, "trust"?: bool (default true)}"#).asks(),
        CommandSpec::new("view.spelling", "Check the spelling as you type", "View › Messages", |s, v| {
            s.prefs.spell_check = p::bool(v, "on").unwrap_or(!s.prefs.spell_check);
            Ok(json!({"on": s.prefs.spell_check}))
        })
        .params(r#"{"on"?: bool}"#),
        CommandSpec::new("view.signatureDashes", "Put a “-- ” line before the signature", "File › Options", |s, v| {
            s.prefs.signature_dashes = p::bool(v, "on").unwrap_or(!s.prefs.signature_dashes);
            Ok(json!({"on": s.prefs.signature_dashes}))
        })
        .params(r#"{"on"?: bool}"#),
        CommandSpec::new("view.tidyAnsweredInvites", "Move meeting invitations to Deleted Items once answered", "File › Options", |s, v| {
            s.prefs.tidy_answered_invites = p::bool(v, "on").unwrap_or(!s.prefs.tidy_answered_invites);
            Ok(json!({"on": s.prefs.tidy_answered_invites}))
        })
        .params(r#"{"on"?: bool}"#),
        CommandSpec::new("calendar.processMeetings", "Put invitations in the calendar and record answers as they arrive", "File › Options › Calendar", |s, v| {
            s.process_meetings(p::bool(v, "on").unwrap_or(!s.prefs.process_meetings));
            Ok(json!({"on": s.prefs.process_meetings}))
        })
        .params(r#"{"on"?: bool}"#),
        CommandSpec::new("view.html", "Show HTML formatted", "View › Messages", |s, v| {
            s.prefs.show_html = p::bool(v, "on").unwrap_or(!s.prefs.show_html);
            Ok(json!({"on": s.prefs.show_html}))
        })
        .params(r#"{"on"?: bool}"#),
        // Search
        CommandSpec::new("search.run", "Search", "Search box", search).key("Mod+E").params(
            r#"{"query": string, "scope"?: "current"|"subfolders"|"mailbox"|"all" (kept for the next searches; default: the last one), "index"?: number (messages added to the index this call; the window adds a slice at a time so a big mailbox doesn't freeze it; 0 or absent: no limit), "remember"?: bool (among the recent searches)}"#,
        ),
        CommandSpec::new("search.more", "Search on", "Search box (a big mailbox's search, a slice a frame)", |s, v| {
            let budget = p::u64(v, "index").and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
            let n = s.search_more(budget);
            Ok(json!({"results": n, "pending": s.search_pending}))
        })
        .params(r#"{"index"?: number (messages added to the index this call, in the search's own scope and Search Folder; 0 or absent: no limit)}"#),
        CommandSpec::new("search.remember", "Remember a search", "Search box (left with a search in it)", |s, v| {
            s.remember_search(p::req_str(v, "query")?);
            Ok(json!({"recent": s.recent_searches().len()}))
        })
        .params(r#"{"query": string}"#),
        CommandSpec::new("search.forgetRecent", "Clear recent searches", "Search box › recent searches", |s, _| {
            s.forget_recent_searches();
            Ok(json!({}))
        })
        .when(|s| s.recent_searches().is_empty().then_some("no recent searches")),
        CommandSpec::new("search.files", "Search inside attachments", "File › Options › Search", |s, v| {
            if let Some(on) = p::bool(v, "on") {
                s.set_search_in_files(on);
            }
            let (read, folders) = s.measure_files();
            let (step, messages) = s.files_progress();
            Ok(json!({
                "on": s.prefs.search_in_files,
                "bytes": s.files_kept_size(),
                "foldersRead": read,
                "folders": folders,
                "reading": (s.prefs.search_in_files && s.files_lane()).then(|| step.code()),
                "messagesRead": messages.map(|(read, _)| read),
                "messages": messages.map(|(_, of)| of),
            }))
        })
        .params(
            r#"{"on"?: bool} (off by default. On, the files attached to the mail kept here are read while nobody is at the window, those in Junk Email never, and nothing is downloaded for it; off, what was read of them is removed; without `on`, the current value; `bytes`: what it takes on the disk, null until it's measured; `reading`: `waiting` for nobody to be at the window, `reading`, `done`, or `stopped` on a file for this run; `messagesRead` of `messages`: those with files attached and kept here, null until they're counted)"#,
        )
        .asks_when(|_, v| p::bool(v, "on").is_some()),
        // Home › Quick Steps
        CommandSpec::new("quickStep.list", "Quick Steps", "Home › Quick Steps", |s, _| Ok(json!(s.prefs.quick_steps))),
        CommandSpec::new("quickStep.create", "New Quick Step", "Home › Quick Steps", |s, v| {
            let actions = quick_actions(v)?.unwrap_or_default();
            let (complete, write) = quick_write(v)?;
            s.create_quick_step(p::req_str(v, "name")?, actions, complete.unwrap_or(false), write.flatten())
        })
        .params(QUICK_STEP_PARAMS),
        CommandSpec::new("quickStep.edit", "Edit Quick Step", "Home › Quick Steps", |s, v| {
            let actions = quick_actions(v)?;
            let (complete, write) = quick_write(v)?;
            s.edit_quick_step(p::req_str(v, "name")?, p::str(v, "newName"), actions, complete, write)
        })
        .params(r#"{"name": string, "newName"?: string, "actions"?: […], "complete"?: bool, "write"?: … (as quickStep.create; null: no writing)}"#),
        CommandSpec::new("quickStep.seed", "Add the ready-made Quick Steps", "Home › Quick Steps", |s, v| {
            let names = match v.get("names") {
                Some(Value::Array(a)) if a.len() == 4 => a.iter().map(|n| n.as_str().map(str::to_string)).collect::<Option<Vec<_>>>(),
                _ => None,
            };
            s.seed_quick_steps(&names.ok_or_else(|| CmdError::Params("`names` is 4 strings".into()))?)
        })
        .params(r#"{"names": [string; 4] (Forward to…, Write to…, Handled, Reply then delete: in the interface's language)}"#),
        CommandSpec::new("quickStep.delete", "Delete Quick Step", "Home › Quick Steps", |s, v| s.delete_quick_step(p::req_str(v, "name")?))
            .params(r#"{"name": string}"#),
        CommandSpec::new("quickStep.run", "Do a Quick Step", "Home › Quick Steps", |s, v| {
            let index = p::u64(v, "index").and_then(|i| usize::try_from(i).ok());
            s.run_quick_step(p::str(v, "name"), index)
        })
        .params(r#"{"name"?: string, "index"?: number (from 0)}"#)
        .on_selection(has_selection).asks(),
        CommandSpec::new("quickStep.1", "Quick Step 1", "Home › Quick Steps", |s, _| s.run_quick_step(None, Some(0)))
            .key("Mod+Shift+1")
            .when(step_enabled::<0>).asks(),
        CommandSpec::new("quickStep.2", "Quick Step 2", "Home › Quick Steps", |s, _| s.run_quick_step(None, Some(1)))
            .key("Mod+Shift+2")
            .when(step_enabled::<1>).asks(),
        CommandSpec::new("quickStep.3", "Quick Step 3", "Home › Quick Steps", |s, _| s.run_quick_step(None, Some(2)))
            .key("Mod+Shift+3")
            .when(step_enabled::<2>).asks(),
        CommandSpec::new("quickStep.4", "Quick Step 4", "Home › Quick Steps", |s, _| s.run_quick_step(None, Some(3)))
            .key("Mod+Shift+4")
            .when(step_enabled::<3>).asks(),
        CommandSpec::new("quickStep.5", "Quick Step 5", "Home › Quick Steps", |s, _| s.run_quick_step(None, Some(4)))
            .key("Mod+Shift+5")
            .when(step_enabled::<4>).asks(),
        CommandSpec::new("quickStep.6", "Quick Step 6", "Home › Quick Steps", |s, _| s.run_quick_step(None, Some(5)))
            .key("Mod+Shift+6")
            .when(step_enabled::<5>).asks(),
        CommandSpec::new("quickStep.7", "Quick Step 7", "Home › Quick Steps", |s, _| s.run_quick_step(None, Some(6)))
            .key("Mod+Shift+7")
            .when(step_enabled::<6>).asks(),
        CommandSpec::new("quickStep.8", "Quick Step 8", "Home › Quick Steps", |s, _| s.run_quick_step(None, Some(7)))
            .key("Mod+Shift+8")
            .when(step_enabled::<7>).asks(),
        CommandSpec::new("quickStep.9", "Quick Step 9", "Home › Quick Steps", |s, _| s.run_quick_step(None, Some(8)))
            .key("Mod+Shift+9")
            .when(step_enabled::<8>).asks(),
        // Search Folders
        CommandSpec::new("searchFolder.list", "Search Folders", "Folder pane › Search Folders", |s, _| Ok(json!(s.prefs.search_folders))),
        CommandSpec::new("searchFolder.create", "New Search Folder", "Folder pane › Search Folders", |s, v| {
            s.create_search_folder(p::req_str(v, "name")?, p::req_str(v, "query")?)
        })
        .params(r#"{"name": string, "query": string (as typed in the search box: "is:unread", "from:ana,jun", "larger:1MB")}"#),
        CommandSpec::new("searchFolder.edit", "Customize Search Folder", "Folder pane › Search Folders", |s, v| {
            s.edit_search_folder(p::req_str(v, "name")?, p::str(v, "newName"), p::str(v, "query"))
        })
        .params(r#"{"name": string, "newName"?: string, "query"?: string}"#),
        CommandSpec::new("searchFolder.delete", "Delete Search Folder", "Folder pane › Search Folders", |s, v| {
            s.delete_search_folder(p::req_str(v, "name")?)
        })
        .params(r#"{"name": string (its messages stay where they are)}"#),
        CommandSpec::new("searchFolder.open", "Open Search Folder", "Folder pane › Search Folders", |s, v| {
            s.open_search_folder(p::req_str(v, "name")?)
        })
        .params(r#"{"name": string}"#),
        CommandSpec::new("search.clear", "Clear search", "Search box", |s, _| Ok(json!({"results": s.run_search("", SearchScope::All)})))
            .key("Escape"),
        CommandSpec::new("search.server", "Search the server", "Search › end of the results", |s, _| s.search_server())
            .when(|s| s.search.is_none().then_some("search for something first")),
        CommandSpec::new("folder.more", "Show more from the server", "Folder › end of the list", |s, v| {
            let (account, folder) = match (p::str(v, "account"), p::str(v, "folder")) {
                (Some(a), Some(f)) => (a.to_string(), f.to_string()),
                _ => match &s.view {
                    crate::View::Folder { account, folder } => (account.clone(), folder.clone()),
                    _ => return Err(CmdError::Disabled("open a folder first".into())),
                },
            };
            let step = 1000;
            let more = p::u64(v, "more").map_or(step, |n| u32::try_from(n.clamp(1, 100_000)).unwrap_or(step));
            s.show_more(&account, &folder, more)
        })
        .params(r#"{"account"?: string, "folder"?: string (default: the folder on view), "more"?: number (default: as many as Options keeps)}"#),
    ]);
    all
}

pub(super) fn sync_folder(s: &mut Session, _: &Value) -> CmdResult {
    let mut n = 0;
    let folders: Vec<(String, String)> = match &s.view {
        View::Folder { account, folder } => vec![(account.clone(), folder.clone())],
        View::Unified { role } => s.accounts.iter().filter_map(|a| a.folder(*role).map(|f| (a.config.id.clone(), f.path.clone()))).collect(),
        View::Empty | View::Outbox => Vec::new(),
    };
    for (account, folder) in folders {
        if s.account(&account).is_some_and(|a| !a.is_local()) {
            s.push_job(quatrelle_model::Job::SyncFolder { account, folder });
            n += 1;
        }
    }
    Ok(json!({"folders": n}))
}

pub(super) fn open_folder(s: &mut Session, v: &Value) -> CmdResult {
    let account = p::req_str(v, "account")?.to_string();
    let folder = p::req_str(v, "folder")?.to_string();
    if s.folder(&account, &folder).is_none() {
        return Err(CmdError::Params(format!("no folder `{folder}` in account `{account}`")));
    }
    s.open_view(View::Folder { account, folder });
    Ok(json!({"messages": s.list.len()}))
}

pub(super) fn unified(s: &mut Session, v: &Value) -> CmdResult {
    let role = match p::str(v, "role") {
        Some(r) => FolderRole::from_code(r).ok_or_else(|| CmdError::Params(format!("unknown folder role `{r}`")))?,
        None => FolderRole::Inbox,
    };
    s.open_view(View::Unified { role });
    Ok(json!({"messages": s.list.len()}))
}

pub(super) const QUICK_STEP_PARAMS: &str = r#"{"name": string, "actions": [{"do": "markRead"|"flag"|"pin"} | {"do": "categorize", "value": name} | {"do": "moveTo", "value": folder} | {"do": "moveToAccount", "value": {"account": string, "folder": string}} (that account's folder) | {"do": "moveToRole", "value": "archive"|"trash"|…} | {"do": "delete"}] (a move comes last; one at most), "complete"?: bool (follow-up done), "write"?: "reply"|"replyAll"|{"forward": {"to": addresses}}|{"newMessage": {"to": addresses}} (opens the message to finish; one message only)}"#;

/// A Quick Step's `complete` and `write`, when given (`write: null` takes it off).
#[allow(clippy::type_complexity)]
pub(super) fn quick_write(v: &Value) -> Result<(Option<bool>, Option<Option<crate::session::quick_steps::StepWrite>>), CmdError> {
    let complete = match v.get("complete") {
        None | Some(Value::Null) => None,
        Some(c) => Some(c.as_bool().ok_or_else(|| CmdError::Params("complete: true or false".into()))?),
    };
    let write = match v.get("write") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(w) => Some(Some(serde_json::from_value(w.clone()).map_err(|e| CmdError::Params(format!("write: {e}")))?)),
    };
    Ok((complete, write))
}

/// A Quick Step's `actions`, when given.
pub(super) fn quick_actions(v: &Value) -> Result<Option<Vec<quatrelle_model::organize::RuleAction>>, CmdError> {
    match v.get("actions") {
        None | Some(Value::Null) => Ok(None),
        Some(a) => serde_json::from_value(a.clone()).map(Some).map_err(|e| CmdError::Params(format!("actions: {e}"))),
    }
}

pub(super) fn open_message(s: &mut Session, v: &Value) -> CmdResult {
    let k = key_param(s, v)?;
    s.open_message(&k);
    Ok(json!({"key": k.to_id()}))
}

pub(super) fn select(s: &mut Session, v: &Value) -> CmdResult {
    let k = key_param(s, v)?;
    if p::bool(v, "add").unwrap_or(false) {
        s.toggle_selected(&k);
    } else {
        (s.chosen_alone, s.row_grown) = (None, None);
        s.rows_grown.clear();
        s.selection = vec![k.clone()];
        s.focus = Some(k.clone());
        s.anchor = Some(k);
    }
    Ok(json!({"selected": s.selection.len()}))
}

pub(super) fn select_all(s: &mut Session, _: &Value) -> CmdResult {
    s.select_every_message();
    Ok(json!({"selected": s.selection.len()}))
}

/// A page of the list's rows (`rows`: as many as it shows; else 10).
const PAGE: &str = r#"{"rows"?: number (a page: as many rows as the list shows)}"#;

fn page(v: &Value) -> i64 {
    p::u64(v, "rows").map_or(10, |n| i64::try_from(n.clamp(1, 10_000)).unwrap_or(10))
}

/// So many messages on (the presses of an arrow key queued in one frame).
const BY: &str = r#"{"by"?: number (rows to go: default 1)}"#;

const SCROLL: &str = r#"{"page"?: bool (a pane's height; else a few lines)}"#;

const UNREAD: &str = r#"{"folders"?: bool (once the list has none unread, on to the next folder that has)}"#;

fn by(v: &Value) -> i64 {
    p::u64(v, "by").map_or(1, |n| i64::try_from(n.clamp(1, 10_000)).unwrap_or(1))
}

/// The window of the message `key` names goes on `by` messages in the list (issue #391).
fn step_window(s: &mut Session, v: &Value, by: i64) -> CmdResult {
    let k = parse_key(v).ok_or_else(|| CmdError::Params("`key` is required (the window's message)".into()))?;
    s.step_window(&k, by)
}

/// A message's source in a window of its own (issue #27); its text, as shown there, comes back.
pub(super) fn message_source(s: &mut Session, v: &Value) -> CmdResult {
    let key = match parse_key(v) {
        Some(k) if s.knows_message(&k) => k,
        Some(k) => return Err(CmdError::Params(format!("`{}` is not in the list", k.to_id()))),
        None => s
            .reading
            .as_ref()
            .map(|r| r.key.clone())
            .or_else(|| s.focus.clone())
            .or_else(|| s.selection.first().cloned())
            .ok_or_else(|| CmdError::Disabled("select a message first".into()))?,
    };
    let header_only = p::bool(v, "headers").unwrap_or(false);
    let view = s.open_source(&key).ok_or_else(|| CmdError::Failed("the source couldn't be shown".into()))?;
    Ok(json!({
        "key": key.to_id(),
        "pending": view.pending,
        "error": view.error,
        "size": view.size,
        "truncated": view.truncated,
        "lines": if header_only { view.header_lines } else { view.lines.len() },
        "text": view.text(header_only),
    }))
}

pub(super) fn filter(s: &mut Session, v: &Value) -> CmdResult {
    let value = p::req_str(v, "value")?;
    s.filter = ListFilter::EVERY
        .into_iter()
        .find(|f| f.code().eq_ignore_ascii_case(value))
        .ok_or_else(|| CmdError::Params(format!("unknown filter `{value}`")))?;
    s.filter_keep = None;
    s.refresh_list();
    Ok(json!({"messages": s.list.len()}))
}

pub(super) fn summary_json(m: &quatrelle_model::Summary) -> Value {
    json!({
        "key": m.key.to_id(),
        "date": m.date,
        "received": m.received_at(),
        "from": m.from.to_string(),
        "subject": m.subject,
        "preview": m.preview,
        "unread": !m.flags.seen,
        "flagged": m.flags.flagged,
        "complete": m.flags.follow_up_complete(),
        "attachments": m.has_attachments,
    })
}

pub(super) fn list_messages(s: &mut Session, v: &Value) -> CmdResult {
    let limit = p::u64(v, "limit").map_or(50, |n| usize::try_from(n).unwrap_or(usize::MAX).min(10_000));
    // What the list shows about each sender (issue #29), as the check stands now.
    s.keep_senders();
    let messages: Vec<Value> = s
        .list
        .iter()
        .take(limit)
        .map(|m| {
            let mut j = summary_json(m);
            let marks = s.sender_marks(m);
            j["fromAddress"] = json!(marks.address);
            j["senderWarning"] = json!(marks.warning);
            j["external"] = json!(marks.external);
            j
        })
        .collect();
    Ok(json!({"view": s.view_title(), "total": s.list.len(), "messages": messages}))
}

pub(super) fn read_message(s: &mut Session, v: &Value) -> CmdResult {
    if parse_key(v).is_some() {
        let k = key_param(s, v)?;
        if s.reading.as_ref().is_none_or(|r| r.key != k) {
            s.open_message(&k);
            // Read now, not on the window's thread.
            s.finish_pending_body();
        }
    }
    let r = s.reading.as_ref().ok_or_else(|| CmdError::Disabled("open a message first".into()))?;
    let external = r.parsed.as_ref().is_some_and(|m| s.is_external(&m.from.email));
    match &r.parsed {
        Some(m) => Ok(json!({
            "warning": r.warning,
            "external": external,
            "key": r.key.to_id(),
            "subject": m.subject,
            "from": m.from.to_string(),
            "to": quatrelle_model::addr::format_list(&m.to),
            "cc": quatrelle_model::addr::format_list(&m.cc),
            "date": m.date,
            "text": m.text,
            "attachments": m.attachments.iter().map(|a| json!({"index": a.index, "name": a.name, "mime": a.mime, "size": a.size})).collect::<Vec<_>>(),
        })),
        None => Ok(json!({"key": r.key.to_id(), "pending": true, "error": r.error})),
    }
}

pub(super) fn search(s: &mut Session, v: &Value) -> CmdResult {
    let q = p::req_str(v, "query")?.to_string();
    // A scope asked for is where the box looks from now on (as Outlook's menu); none: that one.
    let scope = match p::str(v, "scope") {
        Some(x) => {
            let scope = SearchScope::from_code(x).ok_or_else(|| CmdError::Params(format!("no search scope `{x}`")))?;
            s.prefs.search_scope = scope;
            scope
        }
        None => s.prefs.search_scope,
    };
    if p::bool(v, "remember").unwrap_or(false) {
        s.remember_search(&q);
    }
    // The window adds a slice at a time to the index and draws between calls; `pending` says
    // whether more is left, so a big mailbox's first search never freezes it.
    let budget = p::u64(v, "index").and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
    let n = s.run_search_budgeted(&q, scope, budget);
    Ok(json!({"results": n, "scope": scope.code(), "pending": s.search_pending}))
}
