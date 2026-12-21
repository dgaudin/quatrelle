// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Graph server's Inbox rules (`/me/mailFolders/inbox/messageRules`): listed, made,
//! changed and removed as Graph does, each answered whole (Graph lists only the properties set).

use super::*;

type Answer = (u16, Vec<u8>, &'static str);

impl Data {
    /// A request about the Inbox's rules, answered; `None` for any other.
    pub(super) fn rules_route(&mut self, method: &str, parts: &[&str], input: &Value) -> Option<Answer> {
        let ok = |status: u16, v: Value| (status, v.to_string().into_bytes(), "application/json");
        let missing = || ok(404, json!({"error": {"code": "ErrorItemNotFound", "message": "Not found."}}));
        let ["me", "mailFolders", "inbox", "messageRules", rest @ ..] = parts else { return None };
        if self.message_rule_refused.as_deref().is_some_and(|n| matches!(method, "POST" | "PATCH") && input["displayName"] == n) {
            return Some(ok(400, json!({"error": {"code": "ErrorInvalidArgument", "message": "One of the parameters is invalid."}})));
        }
        Some(match (method, rest) {
            ("GET", []) => ok(200, json!({ "value": self.message_rules })),
            ("POST", []) => {
                self.message_rules_made += 1;
                let mut rule = input.clone();
                rule["id"] = json!(format!("rule-{}", self.message_rules_made));
                self.message_rules.push(rule.clone());
                ok(201, rule)
            }
            ("PATCH", [id]) => match self.message_rules.iter_mut().find(|r| r["id"] == *id) {
                Some(rule) => {
                    if let (Some(rule), Some(changes)) = (rule.as_object_mut(), input.as_object()) {
                        rule.extend(changes.clone());
                    }
                    ok(200, rule.clone())
                }
                None => missing(),
            },
            ("DELETE", [id]) => {
                let before = self.message_rules.len();
                self.message_rules.retain(|r| r["id"] != *id);
                if self.message_rules.len() == before { missing() } else { (204, Vec::new(), "text/plain") }
            }
            _ => missing(),
        })
    }
}
