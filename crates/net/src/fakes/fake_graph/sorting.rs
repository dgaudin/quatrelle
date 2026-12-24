// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Graph server's categories, Focused and Other, as Microsoft documents them
//! (learn.microsoft.com/graph/api/resources: `message`, `outlookcategory`,
//! `inferenceclassificationoverride`, `manage-focused-inbox`).

use super::*;

type Answer = (u16, Vec<u8>, &'static str);

/// The mailbox's list of categories and its senders' overrides, and what a test scripts on them.
#[derive(Default)]
pub struct Sorting {
    /// `/me/outlook/masterCategories`: (`displayName`, `color`).
    pub master: Vec<(String, String)>,
    /// `/me/inferenceClassification/overrides`: (address, `classifyAs`), one per address.
    pub overrides: Vec<(String, String)>,
    /// How many overrides were posted.
    pub posted: usize,
    /// Messages asked for by their id come without their categories.
    pub unsaid: bool,
    /// The next change of a message's categories meets this one, put on by another device just
    /// before: refused once (412).
    pub meanwhile: Option<String>,
    /// A mailbox only read: no message's categories change (403).
    pub read_only: bool,
    /// The request asks for a message's categories or its class (`$select`).
    pub(super) asked: bool,
}

impl Data {
    /// A message's categories and class, when the request asks for them.
    pub(super) fn sorting_json(&self, m: &Msg, v: &mut Value) {
        if self.sorting.asked {
            v["categories"] = json!(m.categories);
            v["inferenceClassification"] = json!(if m.other { "other" } else { "focused" });
        }
        if self.sorting.unsaid
            && let Some(v) = v.as_object_mut()
        {
            v.remove("categories");
        }
    }

    /// A request about the categories or Focused and Other, answered; `None` for any other, and
    /// for a change of a message that changes more (its categories taken all the same).
    pub(super) fn sorting_route(&mut self, method: &str, parts: &[&str], input: &Value) -> Option<Answer> {
        let ok = |status: u16, v: Value| (status, v.to_string().into_bytes(), "application/json");
        let refuse = |status: u16, code: &str, message: &str| ok(status, json!({"error": {"code": code, "message": message}}));
        match (method, parts) {
            ("GET", ["me", "outlook", "masterCategories"]) => {
                let list: Vec<Value> = self
                    .sorting
                    .master
                    .iter()
                    .enumerate()
                    .map(|(i, (n, c))| json!({"id": format!("cat-{i}"), "displayName": n, "color": c}))
                    .collect();
                Some(ok(200, json!({ "value": list })))
            }
            ("POST", ["me", "inferenceClassification", "overrides"]) => {
                let address = input["senderEmailAddress"]["address"].as_str().unwrap_or_default().to_lowercase();
                let class = input["classifyAs"].as_str().unwrap_or_default().to_string();
                if !address.contains('@') || !matches!(class.as_str(), "focused" | "other") {
                    return Some(refuse(400, "ErrorInvalidRequest", "The request is invalid."));
                }
                self.sorting.posted += 1;
                let full = self.sorting.overrides.len() >= 1000;
                // One per address: another for it changes the first; a thousand at most.
                match self.sorting.overrides.iter_mut().find(|(a, _)| *a == address) {
                    Some(o) => o.1 = class.clone(),
                    None if full => return Some(refuse(400, "ErrorLimitExceeded", "Too many overrides.")),
                    None => self.sorting.overrides.push((address.clone(), class.clone())),
                }
                Some(ok(201, json!({"id": "o", "classifyAs": class, "senderEmailAddress": {"address": address}})))
            }
            ("PATCH", ["me", "messages", id]) if input.get("categories").or(input.get("inferenceClassification")).is_some() => {
                if self.sorting.read_only {
                    return Some(refuse(403, "ErrorAccessDenied", "Access is denied. Check credentials and try again."));
                }
                let id = plain_id(id).to_string();
                let meanwhile = if input.get("categories").is_some() { self.sorting.meanwhile.take() } else { None };
                let m = self.messages.iter_mut().find(|m| m.id == id)?;
                if let Some(theirs) = meanwhile {
                    m.categories.push(theirs);
                    return Some(refuse(412, "ErrorIrresolvableConflict", "The change key doesn't match the item's."));
                }
                if let Some(list) = input.get("categories") {
                    let list: Option<Vec<String>> = list.as_array().and_then(|l| l.iter().map(|n| n.as_str().map(str::to_string)).collect());
                    let Some(list) = list.filter(|l| l.iter().all(|n| n.chars().count() <= 255)) else {
                        return Some(refuse(400, "ErrorInvalidArgument", "The categories aren't valid."));
                    };
                    m.categories = list;
                }
                match input.get("inferenceClassification").and_then(Value::as_str) {
                    Some(c) if matches!(c, "focused" | "other") => m.other = c == "other",
                    None => {}
                    Some(_) => return Some(refuse(400, "ErrorInvalidArgument", "The classification isn't one.")),
                }
                None
            }
            _ => None,
        }
    }
}
