// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Commands: the Home tab (new, delete, junk, respond, move, tags, categories, rules).

use quatrelle_model::organize::sent_follow_up::SentFollowUp;

use super::*;

/// `mail.editSubject`: message `key` (else the one open) given `subject` (adapted from upstream
/// 8b0e7fa). The window asks for the subject; this only changes it.
fn edit_subject(s: &mut Session, v: &Value) -> CmdResult {
    let subject = p::req_str(v, "subject")?;
    let key = match v.get("key") {
        Some(_) => parse_key(v).ok_or_else(|| CmdError::Params("`key` is not a message (account:validity:uid:folder)".into()))?,
        None => s.reading.as_ref().map(|r| r.key.clone()).ok_or_else(|| CmdError::Disabled("open a message first".into()))?,
    };
    s.edit_subject(key, subject)
}

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        // Home › New
        CommandSpec::new("mail.new", "New mail", "Home › New", new_mail)
            .key("Mod+N / Mod+Shift+M")
            .params(r#"{"account"?: string, "to"?: string (who it's to, "Name <address>")}"#)
            .when(has_account),
        // Home › Delete
        CommandSpec::new("mail.delete", "Delete", "Home › Delete", delete).key("Delete").params(r#"{"permanent"?: bool}"#).on_selection(can_change_mail).asks_when(deletes_for_good),
        // The mail another mailbox's server wouldn't put in its Deleted Items, deleted for good
        // once the window asked, wherever the list is (by their keys, not the selection).
        CommandSpec::new("mail.deleteRefused", "Delete for good", "Home › Delete", delete_refused).params(r#"{"keys": [string]}"#).asks(),
        // Shift+Delete: past Deleted Items (in the Outbox, as Delete: the message isn't sent).
        CommandSpec::new("mail.deleteForGood", "Delete for good", "Home › Delete", |s, _| delete(s, &json!({"permanent": true})))
            .key("Shift+Delete")
            .on_selection(can_change_mail)
            .asks(),
        CommandSpec::new("list.rowAction", "A message's own button in the list", "Message list › row", row_action)
            .params(r#"{"key": string, "action": "delete"|"archive"|"flag"|"read"|"pin"} (that message alone, whatever is selected; what's selected and open kept)"#)
            .asks_when(row_asks),
        CommandSpec::new("mail.archive", "Archive", "Home › Delete", |s, _| s.archive_selection())
            .key("Backspace")
            .on_selection(can_change_mail)
            .asks_when(archives_off_the_server),
        CommandSpec::new("mail.ignore", "Ignore conversation", "Home › Delete", |s, _| s.ignore_selection()).on_selection(can_change_mail),
        CommandSpec::new("mail.cleanUp", "Clean up conversation", "Home › Delete › Clean Up", |s, _| {
            s.conversations_selected();
            let sel = s.selected();
            let keys: Vec<quatrelle_model::MessageKey> = sel.iter().map(|m| m.key.clone()).collect();
            let mut folders: Vec<(String, String)> = sel.iter().map(|m| (m.key.account.clone(), m.key.folder.clone())).collect();
            folders.sort();
            folders.dedup();
            s.clean_up(&folders, Some(&keys))
        })
        .on_selection(can_change_mail),
        CommandSpec::new("folder.cleanUp", "Clean up folder", "Home › Delete › Clean Up", |s, v| {
            let folders = match p::str(v, "folder") {
                Some(f) => {
                    let account = account_param(s, v)?;
                    if s.folder(&account, f).is_none() {
                        return Err(CmdError::Params(format!("no folder `{f}`")));
                    }
                    vec![(account, f.to_string())]
                }
                None => match &s.view {
                    View::Folder { account, folder } => vec![(account.clone(), folder.clone())],
                    View::Unified { role } => s.accounts.iter().filter_map(|a| a.folder(*role).map(|f| (a.config.id.clone(), f.path.clone()))).collect(),
                    _ => return Err(CmdError::Disabled("open a folder first".into())),
                },
            };
            s.clean_up(&folders, None)
        })
        .params(r#"{"account"?: string, "folder"?: string (none: the folder on screen)}"#),
        CommandSpec::new("mail.junk", "Report junk", "Home › Delete", |s, _| s.move_selection(MoveTarget::Role(FolderRole::Junk))).on_selection(can_change_mail),
        CommandSpec::new("mail.notJunk", "Not junk", "Home › Delete", |s, v| {
            // "Always trust mail from this sender", as Outlook asks.
            if p::bool(v, "always").unwrap_or(false) {
                s.junk_list_selection(JunkList::Safe, false)?;
                return Ok(json!({"trusted": true}));
            }
            s.move_selection(MoveTarget::Role(FolderRole::Inbox))
        })
        .params(r#"{"always"?: bool}"#)
        .on_selection(can_change_mail)
        // Always: the sender made safe.
        .asks_when(|_, v| p::bool(v, "always") == Some(true)),
        // Home › Delete › Junk
        CommandSpec::new("junk.blockSender", "Block sender", "Home › Delete › Junk", |s, _| s.junk_list_selection(JunkList::Blocked, false))
            .on_selection(can_change_mail),
        // A safe sender's mail skips Junk and the scam check, and its web pictures load (which
        // tells the sender it was read).
        CommandSpec::new("junk.neverBlockSender", "Never block sender", "Home › Delete › Junk", |s, _| s.junk_list_selection(JunkList::Safe, false))
            .on_selection(has_selection)
            .asks(),
        CommandSpec::new("junk.neverBlockDomain", "Never block sender's domain", "Home › Delete › Junk", |s, _| {
            s.junk_list_selection(JunkList::Safe, true)
        })
        .on_selection(has_selection)
        .asks(),
        CommandSpec::new("junk.lists", "Junk Email options", "Home › Delete › Junk", |s, _| {
            Ok(json!({"blocked": s.prefs.blocked_senders, "safe": s.prefs.safe_senders}))
        }),
        CommandSpec::new("junk.edit", "Edit a junk list", "Home › Delete › Junk › Junk Email options", |s, v| {
            let which = match p::req_str(v, "list")? {
                "blocked" => JunkList::Blocked,
                "safe" => JunkList::Safe,
                other => return Err(CmdError::Params(format!("no list `{other}` (blocked or safe)"))),
            };
            let entry = s.set_junk_entry(which, p::req_str(v, "entry")?, p::bool(v, "on").unwrap_or(true))?;
            Ok(json!({"entry": entry, "blocked": s.prefs.blocked_senders, "safe": s.prefs.safe_senders}))
        })
        .params(r#"{"list": "blocked"|"safe", "entry": string (an address or @domain), "on"?: bool}"#)
        // A sender made safe, or a blocked one let through again.
        .asks_when(|_, v| match p::str(v, "list") {
            Some("blocked") => p::bool(v, "on") == Some(false),
            Some("safe") => p::bool(v, "on") != Some(false),
            _ => true,
        }),
        // Home › Respond
        CommandSpec::new("mail.reply", "Reply", "Home › Respond", |s, _| s.reply_compose(ReplyMode::Reply)).key("Mod+R").when(has_reading),
        CommandSpec::new("mail.replyAll", "Reply all", "Home › Respond", |s, _| s.reply_compose(ReplyMode::ReplyAll)).key("Mod+Shift+R").when(has_reading),
        CommandSpec::new("mail.forward", "Forward", "Home › Respond", |s, _| s.reply_compose(ReplyMode::Forward)).key("Mod+F").when(has_reading),
        CommandSpec::new("mail.vote", "Vote", "Home › Respond", vote)
            .params(r#"{"choice": string (one of the message's voting buttons), "key"?: string (else the message being read)}"#)
            .when(has_voting)
            // Sent at once, to whoever asked.
            .asks(),
        CommandSpec::new("mail.forwardAsAttachment", "Forward as attachment", "Reading pane › More", |s, _| s.forward_as_attachment()).when(has_reading),
        // A received message's subject changed, as Outlook's Edit Message lets it be (upstream 8b0e7fa).
        CommandSpec::new("mail.editSubject", "Edit subject", "Reading pane › More", edit_subject)
            .params(r#"{"subject": string, "key"?: string (a message; else the one open)}"#),
        // Home › Move
        CommandSpec::new("mail.move", "Move to", "Home › Move", move_to).key("Mod+Shift+V").params(
            r#"{"folder": string, "account"?: string (another account's folder, whatever the two accounts are: each message is set aside on this computer, filed and checked there, and only then deleted where it was; "archives" is the Archives account, made on first use)}"#,
        ).on_selection(can_change_mail).asks(),
        CommandSpec::new("mail.copy", "Copy to folder", "Home › Move", copy_to).key("Mod+Shift+Y").params(
            r#"{"folder": string, "account"?: string (another account's folder; else the messages' own account)}"#,
        ).on_selection(can_copy_mail).asks(),
        // Home › Tags
        CommandSpec::new("mail.markRead", "Mark as read", "Home › Tags", |s, _| s.flag_selection(Flag::Seen, Some(true))).key("Mod+Q").on_selection(has_selection),
        CommandSpec::new("mail.markUnread", "Mark as unread", "Home › Tags", |s, _| s.flag_selection(Flag::Seen, Some(false))).key("Mod+U").on_selection(has_selection),
        CommandSpec::new("mail.toggleRead", "Read / Unread", "Home › Tags", |s, _| s.flag_selection(Flag::Seen, None)).on_selection(has_selection),
        CommandSpec::new("mail.flag", "Flag / Unflag", "Home › Tags", flag)
            .key("Insert")
            .params(r#"{"key"?: string (that message, from the To-Do List), "on"?: bool, "due"?: "today"|"tomorrow"|"thisWeek"|"nextWeek"|"none"|"YYYY-MM-DD" (Follow Up: flag, due then), "start"?: "YYYY-MM-DD"|"none" (the follow-up's start), "reminder"?: "YYYY-MM-DDTHH:MM"|unix seconds|false|"none"|null (when it rings), "title"?: string|false|"none"|null (the flag's title, the task's PidLidToDoTitle on Exchange); "none" in any case takes it off, "complete"?: true (Mark Complete: unflag, mark it done today; flagging again or "on": false clears that)}"#),
        CommandSpec::new("mail.markAllRead", "Mark all as read", "Folder", mark_all_read).when(has_account),
        CommandSpec::new("mail.categorize", "Categorize", "Home › Tags", |s, v| s.categorize_selection(p::req_str(v, "category")?, p::bool(v, "on")))
            .params(r#"{"category": string, "on"?: bool}"#)
            .on_selection(has_selection),
        CommandSpec::new("mail.pin", "Pin / Unpin", "Home › Tags", |s, v| s.pin_selection(p::bool(v, "on"))).params(r#"{"on"?: bool}"#).on_selection(has_selection),
        CommandSpec::new("mail.snooze", "Snooze", "Home › Tags", snooze)
            .params(r#"{"preset": "later"|"tomorrow"|"weekend"|"nextWeek"} | {"at": "YYYY-MM-DDTHH:MM" (local; a day alone: 8:00)} | {"until": unix seconds}"#)
            .on_selection(can_change_mail),
        CommandSpec::new("mail.unsnooze", "Unsnooze", "Home › Tags", |s, _| s.unsnooze_selection()).on_selection(has_selection),
        CommandSpec::new("mail.moveToFocused", "Move to Focused", "Home › Move", |s, _| s.set_focus_for_selection(true)).on_selection(has_selection),
        CommandSpec::new("mail.moveToOther", "Move to Other", "Home › Move", |s, _| s.set_focus_for_selection(false)).on_selection(has_selection),
        // Categories
        CommandSpec::new("category.list", "Categories", "Home › Tags › Categorize", |s, _| {
            Ok(json!(s.prefs.categories.iter().map(|c| json!({"name": c.name, "keyword": c.keyword, "color": c.color})).collect::<Vec<_>>()))
        }),
        CommandSpec::new("category.create", "New category", "Home › Tags › Categorize", |s, v| {
            s.add_category(p::req_str(v, "name")?, p::u64(v, "color").and_then(|c| u8::try_from(c).ok()))
        })
        .params(r#"{"name": string, "color"?: number}"#),
        CommandSpec::new("category.delete", "Delete category", "Home › Tags › Categorize", |s, v| s.remove_category(p::req_str(v, "name")?))
            .params(r#"{"name": string}"#),
        // Rules
        CommandSpec::new("rules.list", "Rules", "Home › Rules", |s, _| Ok(json!(s.rules))),
        CommandSpec::new("rules.set", "Replace rules", "Home › Rules", |s, v| {
            let rules = v.get("rules").cloned().ok_or_else(|| CmdError::Params("`rules` is required".into()))?;
            let rules = serde_json::from_value(rules).map_err(|e| CmdError::Params(format!("rules: {e}")))?;
            s.set_rules(rules)
        })
        .params(r#"{"rules": [Rule]} (see rules.add)"#).asks(),
        CommandSpec::new("rules.replaceOutlookCopy", "Replace Outlook's copy of the rules", "Home › Rules", |s, v| {
            s.replace_outlook_rules(p::req_str(v, "account")?)
        })
        .params(r#"{"account": string} (an Exchange account; the rules Outlook runs only on its computer are lost)"#).asks(),
        CommandSpec::new("rules.add", "New rule", "Home › Rules", |s, v| {
            let rule = v.get("rule").cloned().ok_or_else(|| CmdError::Params("`rule` is required".into()))?;
            let rule = serde_json::from_value(rule).map_err(|e| CmdError::Params(format!("rule: {e}")))?;
            let mut rules = s.rules.clone();
            rules.push(rule);
            s.set_rules(rules)
        })
        .params(
            r#"{"rule": {"name": string, "conditions": [{"if": "from"|"to"|"subject"|"anyText", "value": string} | {"if": "hasAttachment"|"bulk"}], "matchAll"?: bool, "actions": [{"do": "moveTo", "value": folder (its path, or its full name as it reads)} | {"do": "moveToAccount", "value": {"account": string, "folder": string}} (another account's folder) | {"do": "moveToRole", "value": "archive"|…} | {"do": "categorize", "value": name} | {"do": "markRead"|"flag"|"pin"|"delete"}], "account"?: string (whose mail it's for), "stop"?: bool, "enabled"?: bool}}"#,
        ).asks(),
        CommandSpec::new("rules.delete", "Delete rule", "Home › Rules", |s, v| {
            let i = p::u64(v, "index").and_then(|i| usize::try_from(i).ok()).ok_or_else(|| CmdError::Params("`index` is required".into()))?;
            if i >= s.rules.len() {
                return Err(CmdError::Params(format!("no rule {i}")));
            }
            let mut rules = s.rules.clone();
            rules.remove(i);
            s.set_rules(rules)
        })
        .params(r#"{"index": number}"#)
        // A rule the user made may be what files away the mail they don't want to see.
        .asks(),
        CommandSpec::new("rules.server.enabled", "Turn a server rule on or off", "Rules", |s, v| {
            s.set_server_rule_enabled(p::req_str(v, "account")?, p::req_str(v, "id")?, p::bool(v, "enabled").unwrap_or(true))
        })
        .params(r#"{"account": string, "id": string, "enabled": bool}"#).asks(),
        // It can't be undone: the interface asks first (naming the rule) and says so here.
        CommandSpec::new("rules.server.delete", "Remove a server rule", "Rules", |s, v| {
            if !p::bool(v, "confirmed").unwrap_or(false) {
                return Err(CmdError::Disabled("a rule removed from the server can't be brought back: confirm it first (`confirmed`)".into()));
            }
            s.delete_server_rule(p::req_str(v, "account")?, p::req_str(v, "id")?)
        })
        .params(r#"{"account": string, "id": string, "confirmed": bool (asked first: it can't be undone)}"#).asks(),
        CommandSpec::new("rules.server.save", "Change a server rule", "Rules", |s, v| {
            let rule = v.get("rule").cloned().ok_or_else(|| CmdError::Params("`rule` is required".into()))?;
            let rule = serde_json::from_value(rule).map_err(|e| CmdError::Params(format!("rule: {e}")))?;
            s.save_server_rule(p::req_str(v, "account")?, p::req_str(v, "id")?, rule)
        })
        .params(r#"{"account": string, "id": string, "rule": Rule}"#).asks(),
        CommandSpec::new("rules.server.run", "Run a server rule now", "Rules", |s, v| {
            s.run_server_rule(p::req_str(v, "account")?, p::req_str(v, "id")?)
        })
        .params(r#"{"account": string, "id": string}"#).asks(),
        CommandSpec::new("rules.server.resume", "Run my rules again", "File › Info", |s, v| s.resume_server_rules(p::req_str(v, "account")?))
            .params(r#"{"account": string (an IMAP account whose rules another program's filters stopped)}"#).asks(),
        CommandSpec::new("rules.export", "Export rules", "Home › Rules › Options", |s, v| {
            let path = p::req_str(v, "path")?;
            let bytes = s.rules_file()?;
            std::fs::write(path, bytes).map_err(|e| CmdError::Failed(format!("{path}: {e}")))?;
            Ok(json!({ "rules": s.rules.len(), "path": path }))
        })
        .params(r#"{"path": string}"#).asks(),
        CommandSpec::new("rules.import", "Import rules", "Home › Rules › Options", |s, v| {
            let path = p::req_str(v, "path")?;
            let bytes = read_capped(path, 4 << 20)?;
            s.import_rules(&bytes, p::bool(v, "replace").unwrap_or(false))
        })
        .params(r#"{"path": string, "replace"?: bool (in place of the rules here; else added after them)}"#).asks(),
        CommandSpec::new("rules.run", "Run rules now", "Home › Rules", |s, v| {
            let only = p::u64(v, "index").and_then(|i| usize::try_from(i).ok());
            let scope = match p::str(v, "folder").map(str::trim).filter(|f| !f.is_empty()) {
                Some(folder) => RulesScope::Folder { account: p::str(v, "account").map(str::to_string), folder: folder.to_string() },
                None if p::bool(v, "inbox").unwrap_or(false) => RulesScope::Inbox,
                None => RulesScope::List,
            };
            s.run_rules_now(only, scope)
        })
        .params(r#"{"index"?: number, "inbox"?: bool (the mail already in the Inbox, not the list on screen), "folder"?: string and "account"?: string (the mail already in that folder — the rule's account's, or the current one, when `account` isn't given)}"#)
            .when(has_account).asks(),
    ]
}

pub(super) fn new_mail(s: &mut Session, v: &Value) -> CmdResult {
    // Who it's to, checked before anything opens.
    let to = match p::str(v, "to").map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => quatrelle_model::addr::parse_list(t).map_err(|bad| CmdError::Params(format!("not an email address: {bad}")))?,
        None => Vec::new(),
    };
    let c = s.new_compose(p::str(v, "account"))?;
    if !to.is_empty() {
        c.to = quatrelle_model::addr::format_field(&to);
    }
    Ok(json!({"compose": c.id}))
}

/// Most messages `mail.delete` takes by their keys.
const MAX_KEYS: usize = 1000;

/// `mail.deleteRefused`: these messages for good, by their keys (those another mailbox's server
/// wouldn't put in its Deleted Items, which the window asked about once they were back).
fn delete_refused(s: &mut Session, v: &Value) -> CmdResult {
    let list = v.get("keys").and_then(Value::as_array).ok_or_else(|| CmdError::Params("`keys` is a list of message keys".into()))?;
    if list.len() > MAX_KEYS {
        return Err(CmdError::Params(format!("at most {MAX_KEYS} messages at once")));
    }
    let keys: Vec<quatrelle_model::MessageKey> = list
        .iter()
        .map(|k| k.as_str().and_then(quatrelle_model::MessageKey::from_id).ok_or_else(|| CmdError::Params(format!("not a message key: {k}"))))
        .collect::<Result<_, _>>()?;
    s.delete_keys_for_good(&keys)
}

/// The messages a command on the selection acts on: those `keys` names, else the selection.
fn targeted(s: &Session, v: &Value) -> Vec<quatrelle_model::MessageKey> {
    let named: Vec<quatrelle_model::MessageKey> = v
        .get("keys")
        .and_then(Value::as_array)
        .map(|k| k.iter().filter_map(Value::as_str).filter_map(quatrelle_model::MessageKey::from_id).collect())
        .unwrap_or_default();
    if named.is_empty() { s.selection.clone() } else { named }
}

/// Whether `mail.delete` with `v` deletes for good, wherever [`delete`] may, for agents to be
/// asked first (issue #281): `permanent`; the Outbox (its mail taken out, never sent) or Deleted
/// Items on screen; or a message it deletes (those `keys` names, else the selection) in the
/// Outbox, or where Delete is for good: Deleted Items, the account's or another mailbox's opened
/// here, found by a search too, or a mailbox whose server won't keep it
/// ([`crate::session::AccountState::deletes_for_good`]).
fn deletes_for_good(s: &Session, v: &Value) -> bool {
    let shown = |role| s.view_role() == Some(role) && s.search.is_none();
    let for_good =
        |k: &quatrelle_model::MessageKey| k.folder == crate::session::OUTBOX || s.account(&k.account).is_some_and(|a| a.deletes_for_good(&k.folder));
    p::bool(v, "permanent").unwrap_or(false)
        || (s.view == View::Outbox && s.search.is_none())
        || shown(FolderRole::Trash)
        || targeted(s, v).iter().any(for_good)
}

/// Whether `mail.archive` with `v` takes mail off its server: a message it archives (those
/// `keys` names, else the selection) in an IMAP account set to archive on this computer, its
/// copy here checked and then deleted there.
fn archives_off_the_server(s: &Session, v: &Value) -> bool {
    targeted(s, v).iter().any(|k| s.archives_here(&k.account))
}

/// Whether `list.rowAction` with `v` is asked about: its delete or its archive of the message
/// `key` names, as [`deletes_for_good`] and [`archives_off_the_server`] decide.
fn row_asks(s: &Session, v: &Value) -> bool {
    let keys = json!({"keys": [v.get("key").cloned().unwrap_or(Value::Null)]});
    match p::str(v, "action") {
        Some("delete") => deletes_for_good(s, &keys),
        Some("archive") => archives_off_the_server(s, &keys),
        _ => false,
    }
}

pub(super) fn delete(s: &mut Session, v: &Value) -> CmdResult {
    // From a message's own window, by where its message is, not by what the main window shows (in
    // Deleted Items, a message of the Inbox was deleted for good).
    let window = s.window_stands_in();
    let outbox = if window {
        !s.selection.is_empty() && s.selection.iter().all(|k| k.folder == crate::session::OUTBOX)
    } else {
        s.view == View::Outbox && s.search.is_none()
    };
    if outbox {
        return s.delete_outbox_selection();
    }
    let in_trash = !window && s.view_role() == Some(FolderRole::Trash) && s.search.is_none();
    // In Deleted Items (its mailbox's own, for another mailbox opened here), or in another
    // mailbox that has none: for good (the window asked first).
    let all_for_good = s.selected().iter().all(|m| s.account(&m.key.account).is_some_and(|a| a.deletes_for_good(&m.key.folder)));
    if p::bool(v, "permanent").unwrap_or(false) || in_trash || all_for_good {
        return s.expunge_selection();
    }
    s.move_selection(MoveTarget::Role(FolderRole::Trash))
}

/// A button a message's row shows under the pointer: what it does to that message alone, the
/// selection as it was and the message open kept (issue #216: it was selected first, and the
/// selection the user had was lost).
fn row_action(s: &mut Session, v: &Value) -> CmdResult {
    let id = p::req_str(v, "key")?;
    // In the list, a search's too, whose folder's own list isn't in memory.
    let key = quatrelle_model::MessageKey::from_id(id)
        .filter(|k| s.summary(k).is_some() || s.message_by_id(id).is_some())
        .ok_or_else(|| CmdError::Params(format!("no message kept as `{id}`")))?;
    let code = p::req_str(v, "action")?;
    let action = crate::RowAction::from_code(code).ok_or_else(|| CmdError::Params(format!("`{code}` isn't delete, archive, flag, read or pin")))?;
    let next = s.successor(std::slice::from_ref(&key));
    let elsewhere = s.reading.as_ref().is_some_and(|r| r.key != key && s.is_elsewhere(&r.key));
    let selection = std::mem::replace(&mut s.selection, vec![key.clone()]);
    let (focus, anchor, reading) = (s.focus.take(), s.anchor.take(), s.reading.take());
    // (An Outbox key counts rows: another message's once one above it goes.)
    let outbox: Option<Vec<(String, u64)>> = (key.folder == crate::session::OUTBOX).then(|| s.outbox_rows());
    s.row_acts = true;
    let done = match action {
        crate::RowAction::Delete => delete(s, &json!({})),
        crate::RowAction::Archive => s.archive_selection(),
        crate::RowAction::Flag => flag(s, &json!({})),
        crate::RowAction::Read => s.flag_selection(Flag::Seen, None),
        crate::RowAction::Pin => s.pin_selection(None),
    };
    s.row_acts = false;
    let gone = matches!(action, crate::RowAction::Delete | crate::RowAction::Archive) && done.is_ok();
    // The one open was read from the row's conversation, in another folder: with none of it left
    // in the list, it's no longer shown there, and the next message is.
    if gone && elsewhere && reading.as_ref().is_some_and(|r| !s.is_elsewhere(&r.key)) {
        s.after_removal(next);
        return done;
    }
    // Put back as it was, but the message deleted or archived.
    let kept = |k: &Option<quatrelle_model::MessageKey>| if gone && k.as_ref() == Some(&key) { None } else { k.clone() };
    s.selection = selection.into_iter().filter(|k| !gone || *k != key).collect();
    s.focus = kept(&focus);
    s.anchor = kept(&anchor);
    s.reading = if gone && reading.as_ref().is_some_and(|r| r.key == key) { None } else { reading };
    if gone && s.reading.as_ref().is_some_and(|r| r.thread.contains(&key)) {
        s.rethread(true);
    }
    if let Some(rows) = outbox.filter(|_| gone) {
        s.follow_outbox_rows(&rows);
        s.show_outbox_again();
    }
    done
}

pub(super) fn move_to(s: &mut Session, v: &Value) -> CmdResult {
    let folder = p::req_str(v, "folder")?;
    if let Some(account) = p::str(v, "account") {
        return s.move_across(account, folder);
    }
    if let Some(role) = folder.strip_prefix("role:").and_then(FolderRole::from_code) {
        return s.move_selection(MoveTarget::Role(role));
    }
    s.move_selection(MoveTarget::Folder(folder.to_string()))
}

pub(super) fn copy_to(s: &mut Session, v: &Value) -> CmdResult {
    let folder = p::req_str(v, "folder")?;
    match p::str(v, "account") {
        Some(account) => s.copy_across(account, folder),
        None => s.copy_selection(folder),
    }
}

pub(super) fn snooze(s: &mut Session, v: &Value) -> CmdResult {
    let until = match (p::str(v, "preset"), p::str(v, "at"), v.get("until").and_then(Value::as_i64)) {
        (Some(code), _, _) => {
            quatrelle_model::organize::SnoozeUntil::from_code(code).ok_or_else(|| CmdError::Params(format!("unknown preset `{code}`")))?.at(&s.clock)
        }
        // A time of the user's own (issue #274: Choose a date…), as the presets' a day alone is
        // eight in its morning.
        (None, Some(at), _) => match crate::parse_local(at, &s.clock) {
            Some((day, true)) => s.clock.utc(day.saturating_add(8 * 3600)),
            Some((t, false)) => t,
            None => return Err(CmdError::Params(format!("`at`: not a date and time (YYYY-MM-DDTHH:MM): `{at}`"))),
        },
        (None, None, Some(t)) => t,
        (None, None, None) => return Err(CmdError::Params("`preset`, `at` or `until` is required".into())),
    };
    s.snooze_selection(until)
}

/// Flag or unflag; or Follow Up by a day, or Mark Complete.
pub(super) fn flag(s: &mut Session, v: &Value) -> CmdResult {
    // The message named by `key` (a row of the To-Do List), or the list's selection.
    let sel: Vec<std::sync::Arc<quatrelle_model::Summary>> = match p::str(v, "key") {
        Some(id) => vec![s.message_by_id(id).ok_or_else(|| CmdError::Params(format!("no message kept as `{id}`")))?],
        None => {
            let sel = s.selected();
            if sel.is_empty() {
                return Err(CmdError::Disabled("no message selected".into()));
            }
            sel
        }
    };
    if p::bool(v, "complete") == Some(true) {
        return s.complete_for(&sel);
    }
    let day = |key: &str| follow_up_day(s, v, key);
    let reminder = follow_up_reminder(s, v)?;
    // The flag's title (`false`, `none` — any case — or null: taken off); absent: left as it is.
    let title = match v.get("title") {
        None => None,
        Some(Value::Null) | Some(Value::Bool(false)) => Some(None),
        Some(Value::String(x)) if x.trim().is_empty() || x.trim().eq_ignore_ascii_case("none") => Some(None),
        Some(Value::String(x)) => Some(Some(x.trim().chars().take(255).collect::<String>())),
        Some(_) => return Err(CmdError::Params("`title` is a string, false or none".into())),
    };
    let (start, due) = (day("start")?, day("due")?);
    if start.is_none() && due.is_none() && reminder.is_none() && title.is_none() {
        if v.get("key").is_some() {
            let on = p::bool(v, "on").unwrap_or_else(|| !sel.first().is_some_and(|m| m.flags.flagged));
            let was = s.follow_up_days_of(&sel);
            let undo = s.set_flagged(&sel, on);
            s.remember_follow_up(undo, was);
            return Ok(json!({"on": on, "count": sel.len()}));
        }
        return s.flag_selection(Flag::Flagged, p::bool(v, "on"));
    }
    // Just a due day keeps the start, the reminder and the title (`follow_up_for`); the others
    // are named.
    if start.is_none() && reminder.is_none() && title.is_none() {
        return s.follow_up_for(&sel, due.flatten());
    }
    s.follow_up_set_for(&sel, start, due, reminder, title)
}

/// A follow-up's day under `key` as `mail.flag` takes it: a Follow Up choice's code (`today`,
/// `tomorrow`, `thisWeek`, `nextWeek`) or a date (`none` or null: taken off); absent: left as it is.
pub(super) fn follow_up_day(s: &Session, v: &Value, key: &str) -> Result<Option<Option<i64>>, CmdError> {
    match v.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(d)) if d.trim().eq_ignore_ascii_case("none") || d.trim().is_empty() => Ok(Some(None)),
        Some(Value::String(d)) => match quatrelle_model::dates::FollowUp::from_code(d) {
            Some(f) => Ok(Some(Some(f.due(&s.clock)))),
            None if quatrelle_model::job::is_day(d) => {
                let num = |a: usize, z: usize| d.get(a..z).and_then(|x| x.parse::<u32>().ok()).unwrap_or(1);
                Ok(Some(Some(quatrelle_model::dates::days_from_civil(i64::from(num(0, 4)), num(5, 7), num(8, 10)))))
            }
            None => Err(CmdError::Params(format!("`{key}`: not today, tomorrow, thisWeek, nextWeek, none or a date: `{d}`"))),
        },
        Some(_) => Err(CmdError::Params(format!("`{key}` is a date (YYYY-MM-DD), or none"))),
    }
}

/// A follow-up's `reminder` as `mail.flag` takes it: a local date and time, a day alone (at eight
/// in its morning) or Unix seconds (`false`, `none` — any case — or null: taken off); absent: left
/// as it is.
pub(super) fn follow_up_reminder(s: &Session, v: &Value) -> Result<Option<Option<i64>>, CmdError> {
    match v.get("reminder") {
        None => Ok(None),
        Some(Value::Bool(false)) | Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(x)) if x.trim().is_empty() || x.trim().eq_ignore_ascii_case("none") => Ok(Some(None)),
        Some(x) => {
            let text = x.as_str().map(str::trim).map(|t| if t.len() == 10 { format!("{t}T08:00") } else { t.to_string() });
            match text.as_deref().and_then(|t| crate::parse_local(t, &s.clock)).or_else(|| x.as_i64().map(|n| (n, false))) {
                Some((t, false)) => Ok(Some(Some(t))),
                _ => Err(CmdError::Params("`reminder` is YYYY-MM-DDTHH:MM, Unix seconds, false or none".into())),
            }
        }
    }
}

/// `compose.update`'s `followUp`: the flag the message being written goes with once sent
/// (`false` or null: none), its day and its reminder as `mail.flag` takes them (no day, or
/// `none`: no date); absent: left as it is. Refused whole when a part can't be one.
pub(super) fn sent_follow_up(s: &Session, v: &Value) -> Result<Option<Option<SentFollowUp>>, CmdError> {
    match v.get("followUp") {
        None => Ok(None),
        Some(Value::Null | Value::Bool(false)) => Ok(Some(None)),
        Some(f @ Value::Object(_)) => {
            let due = follow_up_day(s, f, "due")?.flatten();
            let reminder = follow_up_reminder(s, f)?.flatten();
            let follow_up = SentFollowUp { due, reminder };
            if !follow_up.sound() {
                return Err(CmdError::Params("`followUp`: its day or its reminder is out of range".into()));
            }
            Ok(Some(Some(follow_up)))
        }
        Some(_) => Err(CmdError::Params(r#"`followUp` is {"due"?: …, "reminder"?: …}, or false"#.into())),
    }
}

pub(super) fn mark_all_read(s: &mut Session, _: &Value) -> CmdResult {
    let keys: Vec<_> = s.list.iter().filter(|m| !m.flags.seen).map(|m| m.key.clone()).collect();
    let n = keys.len();
    let mut by_account: std::collections::BTreeMap<String, Vec<_>> = Default::default();
    for k in keys {
        by_account.entry(k.account.clone()).or_default().push(k);
    }
    for (a, keys) in by_account {
        s.apply_op(&a, quatrelle_model::Op::SetFlag { keys, flag: Flag::Seen, on: true, all: false });
    }
    Ok(json!({"count": n}))
}
