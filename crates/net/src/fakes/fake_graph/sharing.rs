// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Graph server's `calendarPermissions`
//! (learn.microsoft.com/graph/api/resources/calendarpermission): "My Organization", which can't
//! be taken off, then those given a role; only the role of one can be changed; someone there
//! already isn't added twice.

use super::*;

type Answer = (u16, Vec<u8>, &'static str);

#[derive(Default)]
pub struct Sharing {
    /// Whom each calendar is shared with, by its id; one not here is shared with the
    /// organization alone.
    pub with: std::collections::HashMap<String, Vec<Value>>,
    /// The next person added is, and the answer lost.
    pub lose_answer: bool,
    /// The connection closes before this answer.
    pub(super) cut: bool,
    /// This role is refused, whoever it's for.
    pub refuse_role: Option<&'static str>,
}

/// An entry as Graph lists it; without an address, the organization's.
pub fn entry(address: &str, name: &str, role: &str) -> Value {
    let everyone = address.is_empty();
    let mut roles = vec!["freeBusyRead", "limitedRead", "read", "write"];
    roles.extend(if everyone { vec!["none"] } else { vec!["delegateWithoutPrivateEventAccess", "delegateWithPrivateEventAccess"] });
    let mut email = json!({ "name": name });
    if !everyone {
        email["address"] = json!(address);
    }
    json!({
        "id": if everyone { "RGVmYXVsdA==".to_string() } else { format!("id/{address}") },
        "isRemovable": !everyone, "isInsideOrganization": true, "role": role, "allowedRoles": roles, "emailAddress": email,
    })
}

impl Data {
    pub(super) fn sharing_route(&mut self, method: &str, parts: &[&str], input: &Value) -> Option<Answer> {
        let ["me", "calendars", calendar, "calendarPermissions", rest @ ..] = parts else { return None };
        let ok = |status: u16, v: Value| (status, v.to_string().into_bytes(), "application/json");
        let error = |status: u16, code: &str| ok(status, json!({"error": {"code": code, "message": "Refused."}}));
        if matches!(method, "POST" | "PATCH") && self.sharing.refuse_role.is_some_and(|r| input["role"] == r) {
            return Some(error(403, "ErrorAccessDenied"));
        }
        let with = self.sharing.with.entry(calendar.to_string()).or_insert_with(|| vec![entry("", "My Organization", "freeBusyRead")]);
        let id = rest.first().map(|i| i.replace("%2F", "/").replace("%40", "@").replace("%3D", "="));
        let at = id.as_ref().and_then(|id| with.iter().position(|e| e["id"] == *id));
        Some(match (method, at) {
            ("GET", None) if rest.is_empty() => ok(200, json!({ "value": with })),
            ("POST", None) if rest.is_empty() => {
                let address = input.pointer("/emailAddress/address").and_then(Value::as_str).unwrap_or_default();
                if address.is_empty() || with.iter().any(|e| e.pointer("/emailAddress/address").and_then(Value::as_str) == Some(address)) {
                    return Some(error(400, "ErrorInvalidRequest"));
                }
                let made = entry(address, "Named by Graph", input["role"].as_str().unwrap_or_default());
                with.push(made.clone());
                self.sharing.cut = std::mem::take(&mut self.sharing.lose_answer);
                ok(200, made)
            }
            ("PATCH", Some(at)) if input.as_object().is_some_and(|o| o.len() == 1) => match with.get_mut(at) {
                Some(e) => {
                    e["role"] = input["role"].clone();
                    ok(200, e.clone())
                }
                None => error(404, "ErrorItemNotFound"),
            },
            ("DELETE", Some(at)) if with.get(at).is_some_and(|e| e["isRemovable"] == true) => {
                with.remove(at);
                (204, Vec::new(), "text/plain")
            }
            ("PATCH" | "DELETE", Some(_)) => error(400, "ErrorInvalidRequest"),
            _ => error(404, "ErrorItemNotFound"),
        })
    }
}
