// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The organisation's address book's commands: its list a page at a time, a search, someone's
//! card, and the copy kept on this computer. Each asks the server something of the organisation
//! (or takes a file off this computer): an agent is always asked first.

use quatrelle_model::addr::directory::{Colleague, ColleagueCard, DirectoryNo, PAGE};

use super::*;
use crate::CardState;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("directory.list", "Organisation's address book", "Message › Names › Address Book", list)
            .params(
                r#"{"account"?: string (default: the first Exchange account), "query"?: string (none: everyone, by name), "offset"?: number} → {"total", "people": [{"name", "email", "kind", "title", "department", "office", "phone", "mobile", "company"} | null (on its way)], "searching", "more", "no"?: string, "copy"?: Unix seconds, "seen"?: Unix seconds}; run again for what was on its way"#,
            )
            .asks(),
        CommandSpec::new("directory.card", "Colleague's details", "Message › Names › Address Book", card)
            .params(
                r#"{"address": string (of the account's organisation), "account"?: string} → {"state": "loading"|"ready"|"none"|"failed", "card"?, "no"?: string}; run again for what was on its way"#,
            )
            .asks(),
        CommandSpec::new("directory.download", "Keep a copy of the address book", "Message › Names › Address Book", |s, v| {
            let account = account(s, v)?;
            s.take_copy(&account)
        })
        .params(r#"{"account"?: string}"#)
        .asks(),
        CommandSpec::new("directory.forget", "Remove the copy of the address book", "Message › Names › Address Book", |s, v| {
            let account = account(s, v)?;
            s.forget_copy(&account)
        })
        .params(r#"{"account"?: string}: the copy and the people seen, on this computer only"#)
        .asks(),
    ]
}

/// The account whose organisation a command is about.
fn account(s: &Session, v: &Value) -> Result<String, CmdError> {
    match account_of(s, v)? {
        Some(a) if s.has_directory(&a) => Ok(a),
        Some(_) => Err(CmdError::Failed("that account has no organisation's address book".into())),
        None => s.directory_account(None).ok_or_else(|| CmdError::Failed("no account has an organisation's address book".into())),
    }
}

fn list(s: &mut Session, v: &Value) -> CmdResult {
    let account = account(s, v)?;
    let from = usize::try_from(p::u64(v, "offset").unwrap_or(0)).unwrap_or(usize::MAX);
    let view = s.directory_view(&account, p::str(v, "query").unwrap_or_default(), from, usize::try_from(PAGE).unwrap_or(1));
    let mut o = json!({
        "total": view.total,
        "people": view.rows.iter().map(|r| r.as_ref().map(line)).collect::<Vec<_>>(),
        "searching": view.searching,
        "more": view.more,
    });
    for (k, at) in [("copy", view.copy), ("seen", view.seen)] {
        if let Some(at) = at {
            o[k] = json!(at);
        }
    }
    if let Some(no) = &view.no {
        o["no"] = json!(said(no));
    }
    Ok(o)
}

fn card(s: &mut Session, v: &Value) -> CmdResult {
    let address = p::req_str(v, "address")?.to_string();
    let account = match account_of(s, v)? {
        Some(a) => a,
        None => s.colleague_account(None, &address).ok_or_else(|| CmdError::Failed("that address isn't in an organisation's address book".into()))?,
    };
    Ok(match s.open_card(&account, &address)? {
        CardState::Asked => json!({"state": "loading"}),
        CardState::Known(c) => json!({"state": "ready", "card": whole(&c)}),
        CardState::NoOne => json!({"state": "none"}),
        CardState::No(no) => json!({"state": "failed", "no": said(&no)}),
    })
}

fn said(no: &DirectoryNo) -> &str {
    match no {
        DirectoryNo::NotBrowsable => "this server doesn't list its address book: search for a name",
        DirectoryNo::NotPermitted => "the permissions given to Quatrelle don't cover the organisation's address book",
        DirectoryNo::NoCopy => "this server offers no copy of its address book",
        DirectoryNo::Failed { why } => why,
    }
}

fn line(c: &Colleague) -> Value {
    json!({
        "name": c.name, "email": c.address, "kind": c.kind.code(), "title": c.title, "department": c.department,
        "office": c.office, "phone": c.phone, "mobile": c.mobile, "company": c.company,
    })
}

fn whole(c: &ColleagueCard) -> Value {
    let who = |a: &Addressee| json!({"name": a.name, "email": a.address});
    json!({
        "who": line(&c.who), "phones": c.phones, "address": c.postal, "assistant": c.assistant, "notes": c.notes,
        "manager": c.manager.as_ref().map(who), "reports": c.reports.iter().map(who).collect::<Vec<_>>(), "moreReports": c.more_reports,
    })
}
