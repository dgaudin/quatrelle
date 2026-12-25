// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! How rules are kept in a file (or in the Sieve script Quatrelle writes).
//!
//! A version of Quatrelle from before the exceptions would read a rule that has some and run it
//! without them: it would move, or delete, the very mail to leave alone. A rule with anything
//! such a version doesn't know is therefore written as one that does nothing (turned off, no
//! condition, no action), its name and account kept, with the rule itself beside, under a name
//! only later versions read. A rule with none of it is written as it always was.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Value, json};

use super::{Condition, Rule, RuleAction};

/// What the rule itself is kept under, beside the one an earlier version reads.
const WHOLE: &str = "whole";

impl Rule {
    /// Whether an earlier version would misread it.
    fn is_new(&self) -> bool {
        let new_condition = |c: &Condition| {
            !matches!(
                c,
                Condition::From(_)
                    | Condition::To(_)
                    | Condition::Subject(_)
                    | Condition::AnyText(_)
                    | Condition::HasAttachment
                    | Condition::Bulk
                    | Condition::ListId(_)
                    | Condition::FromAny(_)
                    | Condition::ToAny(_)
                    | Condition::SubjectAny(_)
            )
        };
        let new_action = |a: &RuleAction| {
            !matches!(
                a,
                RuleAction::MoveTo(_)
                    | RuleAction::MoveToAccount { .. }
                    | RuleAction::MoveToRole(_)
                    | RuleAction::MarkRead
                    | RuleAction::Flag
                    | RuleAction::Pin
                    | RuleAction::Categorize(_)
                    | RuleAction::Delete
            )
        };
        self.sent || !self.exceptions.is_empty() || self.conditions.iter().any(new_condition) || self.actions.iter().any(new_action)
    }

    /// The rule as it's kept in a file.
    pub fn stored(&self) -> Value {
        let whole = match &self.aside {
            Some(as_written) => serde_json::from_str(as_written).unwrap_or(Value::Null),
            None if self.is_new() => serde_json::to_value(self).unwrap_or(Value::Null),
            None => return serde_json::to_value(self).unwrap_or(Value::Null),
        };
        json!({ "name": self.name, "enabled": false, "account": self.account, "conditions": [], "actions": [], WHOLE: whole })
    }

    /// The rule a file keeps. One written with parts this version doesn't know is set aside: it
    /// does nothing, and goes back to the file as it was.
    pub fn from_stored(kept: Value) -> Rule {
        let (name, account) = (
            kept.get("name").and_then(Value::as_str).unwrap_or_default().to_string(),
            kept.get("account").and_then(Value::as_str).map(str::to_string),
        );
        let whole = match kept {
            Value::Object(mut fields) if fields.contains_key(WHOLE) => fields.remove(WHOLE).unwrap_or(Value::Null),
            other => other,
        };
        let as_written = whole.to_string();
        serde_json::from_value(whole).unwrap_or_else(|_| Rule { name, account, enabled: false, aside: Some(as_written), ..Default::default() })
    }
}

/// Rules as a file keeps them.
pub fn stored_rules(rules: &[Rule]) -> Value {
    Value::Array(rules.iter().map(Rule::stored).collect())
}

/// The rules a file keeps; `None` when it isn't a list of them.
pub fn rules_from_stored(kept: Value) -> Option<Vec<Rule>> {
    match kept {
        Value::Array(list) if list.iter().all(Value::is_object) => Some(list.into_iter().map(Rule::from_stored).collect()),
        _ => None,
    }
}

/// Rules in a document, kept as [`stored_rules`] writes them: the document itself, or a field of
/// one (`#[serde(with = "kept_rules")]`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeptRules(pub Vec<Rule>);

impl Serialize for KeptRules {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        kept_rules::serialize(&self.0, s)
    }
}

impl<'de> Deserialize<'de> for KeptRules {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<KeptRules, D::Error> {
        kept_rules::deserialize(d).map(KeptRules)
    }
}

pub mod kept_rules {
    use super::*;

    pub fn serialize<S: Serializer>(rules: &[Rule], s: S) -> Result<S::Ok, S::Error> {
        stored_rules(rules).serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Rule>, D::Error> {
        rules_from_stored(Value::deserialize(d)?).ok_or_else(|| serde::de::Error::custom("not a list of rules"))
    }
}
