// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! One of the account's own Microsoft 365 calendars shared with people: its `calendarPermissions`
//! (learn.microsoft.com/graph/api/resources/calendarpermission), listed whole, then each person
//! given a role, changed or taken off by a request of their own, sent once.
//! `Calendars.ReadWrite`, which every account already granted, is what they ask for. Graph has
//! none of this for contacts, tasks or mail folders.
//!
//! What Graph answers is hostile as any server's: a listing that isn't whole is an error, never
//! a shorter list; an entry with a role Quatrelle doesn't know is shown as custom and left alone.

use std::collections::HashMap;

use quatrelle_model::job::{
    Level, MAX_PERMISSIONS, PERMISSION_ADDRESS_BYTES, PERMISSION_NAME_CHARS, Permission, PermissionSet, Rights, Role, Terms, Who,
};
use quatrelle_model::pim::plain_name;

use super::*;

/// The roles as Graph names them; `none` is everyone's alone (someone given nothing is taken off).
const ROLES: [(&str, Level); 7] = [
    ("write", Level::Editor),
    ("read", Level::Reviewer),
    ("limitedRead", Level::FreeBusyTimeAndSubjectAndLocation),
    ("freeBusyRead", Level::FreeBusyTimeOnly),
    ("none", Level::None),
    ("delegateWithoutPrivateEventAccess", Level::Delegate),
    ("delegateWithPrivateEventAccess", Level::DelegateWithPrivate),
];

/// What a person can be given from here: a delegate is made in Outlook.
const GIVEN: [Level; 4] = [Level::Editor, Level::Reviewer, Level::FreeBusyTimeAndSubjectAndLocation, Level::FreeBusyTimeOnly];

/// A calendar's sharing: whom it lists, and the id Graph has for each entry (by [`Who::key`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shared {
    pub set: PermissionSet,
    ids: HashMap<String, String>,
}

/// The entries of a `calendarPermissions` listing. `None`: the listing isn't one.
pub fn shared_in(list: &[Value]) -> Shared {
    let mut out = Shared::default();
    let mut terms = Terms { levels: GIVEN.to_vec(), ..Default::default() };
    for v in list {
        if out.set.entries.len() + out.set.unknown.len() >= MAX_PERMISSIONS {
            out.set.cut = true;
            break;
        }
        let text = |at: &str| v.pointer(at).and_then(Value::as_str).unwrap_or("").trim();
        let name: String = plain_name(text("/emailAddress/name")).chars().take(PERMISSION_NAME_CHARS).collect();
        let address = text("/emailAddress/address");
        let flag = |k: &str| v.get(k).and_then(Value::as_bool);
        let bad = address.len() > PERMISSION_ADDRESS_BYTES
            || address.chars().any(|c| c.is_control() || c.is_whitespace() || quatrelle_model::pim::teams::is_invisible(c));
        let who = if address.is_empty() && flag("isInsideOrganization") == Some(true) && flag("isRemovable") == Some(false) {
            Who::Default
        } else if bad || (address.is_empty() && name.is_empty()) {
            out.set.unknown.push(if name.is_empty() { "?".into() } else { name });
            continue;
        } else {
            Who::User { address: address.to_string(), name, sid: String::new() }
        };
        let key = who.key();
        let level = ROLES.iter().find(|(r, _)| *r == text("/role")).map(|(_, l)| *l);
        let rights = level.and_then(Level::rights).unwrap_or(Rights { role: Role::Unknown, ..Rights::default() });
        // What this one may be given: what Graph allows them, among what's given from here.
        if let Some(allowed) = v.get("allowedRoles").and_then(Value::as_array) {
            let allowed: Vec<&str> = allowed.iter().filter_map(Value::as_str).collect();
            let everyone = who.is_everyone();
            let can = |r: &str, l: &Level| allowed.contains(&r) && (GIVEN.contains(l) || (everyone && *l == Level::None));
            terms.own_levels.insert(key.clone(), ROLES.iter().filter(|(r, l)| can(r, l)).map(|(_, l)| *l).collect());
        }
        // An entry without an id can be neither changed nor taken off.
        let id = text("/id");
        if flag("isRemovable") == Some(false) || id.is_empty() {
            terms.fixed.insert(key.clone());
        }
        if id.is_empty() {
            terms.own_levels.insert(key.clone(), Vec::new());
        } else {
            out.ids.insert(key, id.to_string());
        }
        out.set.entries.push(Permission { who, rights, said: None, unreadable: level.is_none() });
    }
    out.set.calendar = true;
    out.set.terms = Some(terms);
    out
}

fn path(calendar: &str) -> String {
    format!("/me/calendars/{}/calendarPermissions", seg(calendar))
}

/// Whom the account's own calendar `id` is shared with, as Graph lists them now.
pub fn permissions(c: &Client, id: &str) -> Result<Shared> {
    match c.all_whole(&path(id), MAX_PERMISSIONS)? {
        Some(list) => Ok(shared_in(&list)),
        None => Err(NetError::No("the server lists more people than Quatrelle reads: change these permissions in Outlook".into())),
    }
}

/// Take `off` off, then give `given` their roles, one request each, none sent twice; it stops at
/// the first refusal, and a read again says how far it went.
pub fn share(c: &Client, id: &str, now: &Shared, given: &[Permission], off: &[Who]) -> Result<()> {
    let at = path(id);
    let entry = |who: &Who| now.ids.get(&who.key()).map(|id| format!("{at}/{}", seg(id)));
    for who in off {
        let entry = entry(who).ok_or_else(|| NetError::No("someone in this share can't be named to the server".into()))?;
        match c.delete_item(&entry) {
            Ok(_) | Err(NetError::Gone(_)) => {}
            Err(e) => return Err(e),
        }
    }
    for p in given {
        let level = p.level(true);
        let role = ROLES.iter().find(|(_, l)| *l == level && (GIVEN.contains(l) || (*l == Level::None && p.who.is_everyone()))).map(|(r, _)| *r);
        let role = role.ok_or_else(|| NetError::No("not a level Microsoft 365 gives from here".into()))?;
        match (entry(&p.who), p.who.address()) {
            (Some(entry), _) => c.send_raw("PATCH", &entry, "application/json", json!({ "role": role }).to_string().into_bytes())?,
            (None, Some(address)) => {
                let name = Some(p.who.shown()).filter(|n| !n.is_empty()).unwrap_or(address);
                let body = json!({"emailAddress": {"address": address, "name": name}, "role": role});
                c.post_once(&at, "application/json", body.to_string().into_bytes())?
            }
            (None, None) => return Err(NetError::No("someone in this share can't be named to the server".into())),
        };
    }
    Ok(())
}

#[cfg(test)]
mod tests;
