// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Commands: the mail rules, those kept here and those a server keeps.
//!
//! One that would make mail leave by itself, or run a rule that sends or deletes for good on mail
//! already there, answers `{"ask": …}` with whom it goes to, and does it once it's run again
//! `confirmed`: the window asks the person, whoever asked for the command.

use super::*;

/// How the params say `confirmed`.
macro_rules! confirmed {
    () => {
        r#", "confirmed"?: bool (what makes mail leave by itself, or is gone for good, answers {"ask": …} without: whom it goes to)"#
    };
}

/// Whether the person was shown what the command asks about.
fn confirmed(v: &Value) -> bool {
    p::bool(v, "confirmed").unwrap_or(false)
}

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("rules.list", "Rules", "Home › Rules", |s, _| Ok(json!(s.rules))),
        CommandSpec::new("rules.set", "Replace rules", "Home › Rules", |s, v| {
            let rules = v.get("rules").cloned().ok_or_else(|| CmdError::Params("`rules` is required".into()))?;
            let rules = serde_json::from_value(rules).map_err(|e| CmdError::Params(format!("rules: {e}")))?;
            s.set_rules_asking(rules, confirmed(v))
        })
        .params(concat!(r#"{"rules": [Rule] (see rules.add)"#, confirmed!(), "}")).asks(),
        CommandSpec::new("rules.replaceOutlookCopy", "Replace Outlook's copy of the rules", "Home › Rules", |s, v| {
            s.replace_outlook_rules(p::req_str(v, "account")?)
        })
        .params(r#"{"account": string} (an Exchange account; the rules Outlook runs only on its computer are lost)"#).asks(),
        CommandSpec::new("rules.add", "New rule", "Home › Rules", |s, v| {
            let rule = v.get("rule").cloned().ok_or_else(|| CmdError::Params("`rule` is required".into()))?;
            let rule = serde_json::from_value(rule).map_err(|e| CmdError::Params(format!("rule: {e}")))?;
            let mut rules = s.rules.clone();
            rules.push(rule);
            s.set_rules_asking(rules, confirmed(v))
        })
        .params(
            concat!(
                r#"{"rule": {"name": string, "conditions": [Test], "exceptions"?: [Test] (it does nothing for mail any one of them holds for), "matchAll"?: bool, "actions": [{"do": "moveTo"|"copyTo", "value": folder (its path, or its full name as it reads)} | {"do": "moveToAccount", "value": {"account": string, "folder": string}} (another account's folder) | {"do": "moveToRole", "value": "archive"|…} | {"do": "categorize", "value": name} | {"do": "markRead"|"flag"|"pin"|"delete"|"deleteForGood"} | {"do": "forward"|"forwardAsAttachment"|"redirect", "value": [address]} | {"do": "reply", "value": template's title} | {"do": "notify", "value": words} | {"do": "setImportance", "value": 1|0|-1} (on the server only)], "account"?: string (whose mail it's for), "sent"?: bool (for the mail you send, once it's in Sent), "server"?: bool (kept on the account's server when it can run it), "stop"?: bool, "enabled"?: bool}"#,
                confirmed!(),
                r#"}; Test: {"if": "from"|"to"|"subject"|"anyText", "value": string} | {"if": "fromAny"|"toAny"|"subjectAny"|"body"|"subjectOrBody", "value": [string]} | {"if": "header", "value": {"name": string ("": any), "any": [string]}} | {"if": "importance", "value": 1|0|-1} | {"if": "sensitivity", "value": "normal"|"personal"|"private"|"confidential"} | {"if": "category", "value": name} | {"if": "size", "value": {"min"?: kilobytes, "max"?: kilobytes}} | {"if": "received", "value": {"after"?: unix seconds, "before"?: unix seconds}} | {"if": "hasAttachment"|"bulk"|"onlyToMe"|"toMe"|"ccMe"|"toOrCcMe"|"notToMe"|"meetingRequest"}"#
            ),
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
            s.set_server_rule_enabled(p::req_str(v, "account")?, p::req_str(v, "id")?, p::bool(v, "enabled").unwrap_or(true), confirmed(v))
        })
        .params(concat!(r#"{"account": string, "id": string, "enabled": bool"#, confirmed!(), "}")).asks(),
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
            s.save_server_rule(p::req_str(v, "account")?, p::req_str(v, "id")?, rule, confirmed(v))
        })
        .params(concat!(r#"{"account": string, "id": string, "rule": Rule"#, confirmed!(), "}")).asks(),
        CommandSpec::new("rules.server.run", "Run a server rule now", "Rules", |s, v| {
            s.run_server_rule(p::req_str(v, "account")?, p::req_str(v, "id")?, confirmed(v))
        })
        .params(concat!(r#"{"account": string, "id": string"#, confirmed!(), "}")).asks(),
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
        .params(r#"{"path": string, "replace"?: bool (in place of the rules here; else added after them)} (a rule that sends mail by itself comes in turned off)"#).asks(),
        CommandSpec::new("rules.run", "Run rules now", "Home › Rules", |s, v| {
            let only = p::u64(v, "index").and_then(|i| usize::try_from(i).ok());
            let scope = match p::str(v, "folder").map(str::trim).filter(|f| !f.is_empty()) {
                Some(folder) => RulesScope::Folder { account: p::str(v, "account").map(str::to_string), folder: folder.to_string() },
                None if p::bool(v, "inbox").unwrap_or(false) => RulesScope::Inbox,
                None => RulesScope::List,
            };
            s.run_rules_now(only, scope, confirmed(v))
        })
        .params(concat!(r#"{"index"?: number, "inbox"?: bool (the mail already in the Inbox, not the list on screen), "folder"?: string and "account"?: string (the mail already in that folder — the rule's account's, or the current one, when `account` isn't given)"#, confirmed!(), "}"))
            .when(has_account).asks(),
    ]
}
