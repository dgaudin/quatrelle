// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: contact groups made, changed, copied and read. One is deleted as any contact
//! (`contact.delete`), moved as any (`contact.move`), and written to by its name or reference in
//! a message's fields.

use quatrelle_model::EmailAddress;
use quatrelle_model::addr::{parse_one, split_entries};

use super::*;
use crate::session::pim::GroupChange;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("group.create", "New contact group", "People › New contact group", |s, v| {
            let members = people(s, v, "members")?;
            s.create_group(p::str(v, "account"), p::str(v, "book"), p::req_str(v, "name")?, p::str(v, "note").unwrap_or_default(), &members)
        })
        .params(
            r#"{"name": string (up to 255 characters), "members"?: ["Name <address>" | {"name"?, "email"} | {"uid": a contact's} | {"ref": a contact's}] | "a, b", "note"?: string, "account"?: string, "book"?: string (an address book of the account; else where new contacts go)} (a Microsoft 365 account's stays on this computer)"#,
        )
        .key("Mod+Shift+L")
        // The groups a message goes to, on the account's server.
        .asks(),
        CommandSpec::new("group.update", "Edit contact group", "People › Contact group", |s, v| {
            let who = p::contact(v)?;
            let change = GroupChange {
                name: p::str(v, "name").map(str::to_string),
                note: p::str(v, "note").map(str::to_string),
                add: people(s, v, "add")?,
                remove: strings(v, "remove")?,
            };
            s.update_group(&who, change)
        })
        .params(
            r#"{"uid": string (or "ref": string, as contact.list gives it), "name"?: string, "note"?: string, "add"?: as group.create's members, "remove"?: [string] (each an address, or a member's `key` from group.members)} (what isn't named stays, members that can't be read here included)"#,
        )
        .asks(),
        CommandSpec::new("group.members", "Contact group's members", "People › Contact group", |s, v| {
            let g = s.group_people(&p::contact(v)?)?;
            Ok(json!({
                "state": if g.loading { "loading" } else if g.failed.is_some() { "failed" } else { "ready" },
                "error": g.failed,
                "members": g.rows.iter().map(|r| json!({"name": r.name, "email": r.address, "key": r.key, "group": r.group})).collect::<Vec<_>>(),
                "hidden": g.hidden,
                "more": g.more,
            }))
        })
        .params(r#"{"uid": string (or "ref": string, as contact.list gives it)} → {"state": "loading"|"ready"|"failed", "members": [{"name", "email", "key", "group": bool}], "hidden": number (members the group has that aren't listed), "more": bool} (on Exchange, asked of its server: loading at first)"#),
        CommandSpec::new("group.copy", "Copy contact group", "People › Contact group", |s, v| {
            let who = p::contact(v)?;
            s.copy_group(&who, p::str(v, "account"), p::req_str(v, "book")?)
        })
        .params(r#"{"uid": string (or "ref": string, as contact.list gives it), "book": string, "account"?: string (another account's book; default the group's)} (refused when a member can't be read here, rather than copied without them)"#)
        .asks(),
    ]
}

/// The strings of a list, or one string alone.
fn strings(v: &Value, key: &str) -> Result<Vec<String>, CmdError> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(x)) => Ok(vec![x.clone()]),
        Some(Value::Array(a)) => {
            a.iter().map(|x| x.as_str().map(str::to_string).ok_or_else(|| CmdError::Params(format!("`{key}` is a list of strings")))).collect()
        }
        Some(_) => Err(CmdError::Params(format!("`{key}` is a list of strings"))),
    }
}

/// The people a parameter names: addresses as a field takes them, `{"name", "email"}`, or the
/// contact with a `uid` or a `ref`, by its first address.
fn people(s: &Session, v: &Value, key: &str) -> Result<Vec<EmailAddress>, CmdError> {
    let typed = |text: &str| -> Result<Vec<EmailAddress>, CmdError> {
        split_entries(text)
            .into_iter()
            .filter(|e| !e.trim().is_empty())
            .map(|e| parse_one(e).ok_or_else(|| CmdError::Params(format!("`{}` is not an email address", quatrelle_model::pim::plain_name(e)))))
            .collect()
    };
    let list = match v.get(key) {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::String(x)) => return typed(x),
        Some(Value::Array(a)) => a,
        Some(_) => return Err(CmdError::Params(format!("`{key}` is a list of people"))),
    };
    let mut out = Vec::new();
    for x in list {
        if let Some(text) = x.as_str() {
            out.extend(typed(text)?);
        } else if let Some(who) = crate::session::pim::named_in(x)? {
            let c = s.person_ref(&who).ok_or_else(|| s.no_contact(&who))?.card;
            let email = c.emails.iter().map(|e| e.value.trim()).find(|e| quatrelle_model::vcard::plain_address(e));
            let email = email.ok_or_else(|| CmdError::Params(format!("{} has no address", quatrelle_model::pim::plain_name(&c.display()))))?;
            out.push(EmailAddress::new(c.display(), email));
        } else {
            out.push(EmailAddress::new(p::str(x, "name").unwrap_or_default(), p::req_str(x, "email")?.trim()));
        }
    }
    Ok(out)
}
