// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Graph: the Inbox's rules read ([`message_rule_json`](super::message_rule_json) the other
//! way), as Quatrelle's own where every part of them can be said there, and as the rule watch
//! looks at them.

use std::collections::BTreeMap;

use quatrelle_model::organize::rulewatch;
use quatrelle_model::organize::{Condition, ForeignRule, HeaderField, Rule, RuleAction, RulePart, RuleSummary};
use serde_json::Value;

use crate::exchange::inbox_rules::{importance_said, sensitivity_said, words};

/// The parts of a rule's `conditions`, `actions` or `exceptions` that are set (not null, false or
/// empty), each list in any order.
pub(super) fn parts_of(rule: &Value, of: &str) -> BTreeMap<String, Value> {
    let Some(all) = rule.get(of).and_then(Value::as_object) else { return BTreeMap::new() };
    all.iter()
        .filter(|(k, v)| !k.contains('@') && !matches!(v, Value::Null | Value::Bool(false)) && v.as_array().is_none_or(|a| !a.is_empty()))
        .map(|(k, v)| {
            let v = match v.as_array() {
                Some(list) => {
                    let mut list = list.clone();
                    list.sort_by_key(Value::to_string);
                    Value::Array(list)
                }
                None => v.clone(),
            };
            (k.clone(), v)
        })
        .collect()
}

/// A list of texts, whole; `None` when it holds anything else.
fn texts(v: &Value) -> Option<Vec<String>> {
    v.as_array()?.iter().map(|s| s.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)).collect()
}

/// A person (`recipient`) as Quatrelle says them: their address, or their name where there is
/// none.
pub(super) fn person(v: &Value) -> Option<String> {
    let said = |k: &str| v.get("emailAddress")?.get(k)?.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    said("address").filter(|a| a.contains('@')).or_else(|| said("name"))
}

/// The people of a list, whole; `None` when one has neither address nor name.
fn people(v: &Value) -> Option<Vec<String>> {
    v.as_array()?.iter().map(person).collect()
}

/// A number of kilobytes a size range has, `Some(None)` when it's left open.
fn kb(range: &Value, end: &str) -> Option<Option<u32>> {
    match range.get(end) {
        None | Some(Value::Null) => Some(None),
        Some(n) => n.as_u64().and_then(|n| u32::try_from(n).ok()).map(Some),
    }
}

/// One test of a rule as Quatrelle's own; `None` when it has none such.
fn test(name: &str, v: &Value) -> Option<Condition> {
    let yes = *v == Value::Bool(true);
    match name {
        "subjectContains" => words(texts(v)?, Condition::Subject, Condition::SubjectAny),
        "senderContains" => words(texts(v)?, Condition::From, Condition::FromAny),
        "recipientContains" => words(texts(v)?, Condition::To, Condition::ToAny),
        "fromAddresses" => words(people(v)?, Condition::From, Condition::FromAny),
        "sentToAddresses" => words(people(v)?, Condition::To, Condition::ToAny),
        "bodyContains" => Some(Condition::Body(texts(v)?)),
        "bodyOrSubjectContains" => Some(Condition::SubjectOrBody(texts(v)?)),
        "headerContains" => Some(Condition::Header { name: String::new(), any: texts(v)? }),
        // Two categories: whether both are needed isn't documented.
        "categories" => match texts(v)?.as_slice() {
            [one] => Some(Condition::Category(one.clone())),
            _ => None,
        },
        "hasAttachments" if yes => Some(Condition::HasAttachment),
        "importance" => importance_said(v.as_str()?).map(Condition::Importance),
        "sensitivity" => sensitivity_said(v.as_str()?).map(Condition::Sensitivity),
        "isMeetingRequest" if yes => Some(Condition::MeetingRequest),
        "notSentToMe" if yes => Some(Condition::NotToMe),
        "sentCcMe" if yes => Some(Condition::CcMe),
        "sentOnlyToMe" if yes => Some(Condition::OnlyToMe),
        "sentToMe" if yes => Some(Condition::ToMe),
        "sentToOrCcMe" if yes => Some(Condition::ToOrCcMe),
        "withinSizeRange" => {
            let (min, max) = (kb(v, "minimumSize")?, kb(v, "maximumSize")?);
            (min.is_some() || max.is_some()).then_some(Condition::Size { min, max })
        }
        _ => None,
    }
}

/// A test as it's said to the user.
fn said(name: &str, v: &Value) -> RulePart {
    let field = |field: HeaderField, values: Vec<String>| RulePart::Field { field, list: values.len() > 1, values };
    match test(name, v) {
        Some(Condition::Subject(t)) => field(HeaderField::Subject, vec![t]),
        Some(Condition::SubjectAny(v)) => field(HeaderField::Subject, v),
        Some(Condition::From(t)) => field(HeaderField::From, vec![t]),
        Some(Condition::FromAny(v)) => field(HeaderField::From, v),
        Some(Condition::To(t)) => field(HeaderField::To, vec![t]),
        Some(Condition::ToAny(v)) => field(HeaderField::To, v),
        Some(Condition::HasAttachment) => RulePart::HasAttachment,
        Some(c) => RulePart::Test(c),
        None => RulePart::Word(name.to_string()),
    }
}

fn tests(rule: &Value, of: &str) -> (Option<Vec<Condition>>, Vec<RulePart>) {
    let parts = parts_of(rule, of);
    (parts.iter().map(|(k, v)| test(k, v)).collect(), parts.iter().map(|(k, v)| said(k, v)).collect())
}

/// What a rule does, one part of its `actions`; `None` when Quatrelle doesn't know it.
fn action(name: &str, v: &Value) -> Option<Vec<RuleAction>> {
    let yes = *v == Value::Bool(true);
    let folder = || v.as_str().filter(|id| !id.is_empty()).map(|id| format!("id:{id}"));
    Some(match name {
        "moveToFolder" => vec![RuleAction::MoveTo(folder()?)],
        "copyToFolder" => vec![RuleAction::CopyTo(folder()?)],
        "markAsRead" if yes => vec![RuleAction::MarkRead],
        "assignCategories" => texts(v)?.into_iter().map(RuleAction::Categorize).collect(),
        "delete" if yes => vec![RuleAction::Delete],
        "permanentDelete" if yes => vec![RuleAction::DeleteForGood],
        "forwardTo" => vec![RuleAction::Forward(people(v)?)],
        "forwardAsAttachmentTo" => vec![RuleAction::ForwardAsAttachment(people(v)?)],
        "redirectTo" => vec![RuleAction::Redirect(people(v)?)],
        "markImportance" => vec![RuleAction::SetImportance(importance_said(v.as_str()?)?)],
        _ => return None,
    })
}

fn head(r: &Value) -> Option<(String, String, bool)> {
    let id = r.get("id")?.as_str().filter(|id| !id.is_empty())?.to_string();
    let name = r.get("displayName").and_then(Value::as_str).unwrap_or_default().trim().to_string();
    Some((id, name, r.get("isEnabled").and_then(Value::as_bool).unwrap_or(true)))
}

/// A rule as Graph lists it, in Quatrelle's terms: its `rule` is `None` when a part of it can't be
/// said there. The folders it files mail into by their ids (`id:…`).
pub(super) fn rule_read(r: &Value) -> Option<ForeignRule> {
    let (id, name, enabled) = head(r)?;
    let (conditions, mut when) = tests(r, "conditions");
    let (exceptions, unless) = tests(r, "exceptions");
    let (mut does, mut then, mut stop) = (Some(Vec::new()), Vec::new(), false);
    for (k, v) in parts_of(r, "actions") {
        if k == "stopProcessingRules" && v == Value::Bool(true) {
            stop = true;
            continue;
        }
        let one = action(&k, &v);
        match &one {
            Some(actions) => then.extend(actions.iter().map(|a| match a {
                RuleAction::Delete => RulePart::Delete,
                RuleAction::MarkRead => RulePart::MarkRead,
                RuleAction::Categorize(c) => RulePart::Categorise(c.clone()),
                // The folder by the id the server knows it by isn't a name to say.
                RuleAction::MoveTo(_) => RulePart::Word("move to one of its folders".into()),
                RuleAction::CopyTo(_) => RulePart::Word("copy to one of its folders".into()),
                a => RulePart::Does(a.clone()),
            })),
            None => then.push(RulePart::Word(k)),
        }
        does = does.zip(one).map(|(mut all, one)| {
            all.extend(one);
            all
        });
    }
    if !unless.is_empty() {
        when.push(RulePart::Except(unless));
    }
    let when = match when.len() {
        0 => RulePart::EveryMessage,
        1 => when.pop().unwrap_or(RulePart::EveryMessage),
        _ => RulePart::All(when),
    };
    let rule = match (conditions, exceptions, does) {
        (Some(conditions), Some(exceptions), Some(actions)) => Some(Rule {
            name: name.clone(),
            enabled,
            conditions,
            exceptions,
            actions,
            stop,
            server: true,
            remote_id: Some(id.clone()),
            // Its place among the others, which changing it keeps.
            priority: r.get("sequence").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()),
            ..Default::default()
        }),
        _ => None,
    }
    .filter(Rule::within_bounds);
    Some(ForeignRule { account: String::new(), id, name, enabled, runnable: rule.is_some(), rule, summary: RuleSummary { when, then, stop } })
}

/// A rule as the watch looks at it: its actions kept one by one, whom it sends mail to above all;
/// one Quatrelle doesn't know as such, never taken for harmless.
pub(super) fn watch_rule(r: &Value) -> Option<rulewatch::Rule> {
    use rulewatch::{Action, Condition as Seen};
    let (id, name, enabled) = head(r)?;
    let conditions = parts_of(r, "conditions").into_iter().map(|(k, v)| match k.as_str() {
        "subjectContains" => Seen::SubjectContains(texts(&v).unwrap_or_default()),
        "bodyContains" | "bodyOrSubjectContains" => Seen::BodyContains(texts(&v).unwrap_or_default()),
        "senderContains" => Seen::FromContains(texts(&v).unwrap_or_default()),
        "fromAddresses" => Seen::FromContains(people(&v).unwrap_or_default()),
        _ => Seen::Other(k),
    });
    // Whom it sends to, one by one: a person that can't be read leaves the others.
    let targets = |v: &Value| v.as_array().map(|l| l.iter().map(|p| person(p).unwrap_or_else(|| "?".into())).collect::<Vec<_>>()).unwrap_or_default();
    let actions = parts_of(r, "actions").into_iter().map(|(k, v)| match k.as_str() {
        "forwardTo" | "forwardAsAttachmentTo" => Action::Forward(targets(&v)),
        "redirectTo" => Action::Redirect(targets(&v)),
        "delete" if v == Value::Bool(true) => Action::Delete,
        "permanentDelete" if v == Value::Bool(true) => Action::PermanentDelete,
        "markAsRead" if v == Value::Bool(true) => Action::MarkRead,
        "stopProcessingRules" if v == Value::Bool(true) => Action::StopProcessing,
        "moveToFolder" if v.as_str().is_some_and(|id| !id.is_empty()) => Action::MoveTo(format!("id:{}", v.as_str().unwrap_or_default())),
        _ => Action::Other(k),
    });
    let unsupported = r.get("hasError").and_then(Value::as_bool).unwrap_or(false);
    Some(rulewatch::Rule { id, name, enabled, unsupported, conditions: conditions.collect(), actions: actions.collect() })
}
