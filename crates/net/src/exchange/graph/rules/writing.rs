// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Graph: Quatrelle's rules written as `messageRules` hold them, and what is sent to change one
//! the server has.

use quatrelle_model::organize::{Condition, Rule, RuleAction, ServerKind};
use serde_json::{Map, Value, json};

use super::reading::{parts_of, person, rule_read};
use crate::exchange::inbox_rules::{
    Tests, actions_there, attaches, copy_folder, forwards, importance_word, is_address, not_known_whole, redirects, said_whole, same_parts, sent_to,
};
use crate::{NetError, Result};

/// The same texts once, whatever their case.
fn unique(v: &[String]) -> Vec<&str> {
    let mut seen = std::collections::HashSet::new();
    v.iter().map(|t| t.trim()).filter(|t| !t.is_empty() && seen.insert(t.to_lowercase())).collect()
}

/// `texts` as the people of `was` (a rule's `forwardTo`, `fromAddresses`… as the server listed
/// it): each it named as it came, a new one by the address; `None` when one is neither.
fn recipients(texts: &[String], was: Option<&Value>) -> Option<Value> {
    let old: &[Value] = was.and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let one = |t: &String| match old.iter().find(|p| person(p).as_deref() == Some(t.trim())) {
        Some(p) => Some(p.clone()),
        None => is_address(t).then(|| json!({ "emailAddress": { "address": t.trim() } })),
    };
    texts.iter().map(one).collect::<Option<Vec<Value>>>().map(Value::Array)
}

/// The people a rule of the server's sends mail to, as Quatrelle says them.
pub(super) fn people_named(rule: &Value) -> Vec<String> {
    let actions = parts_of(rule, "actions");
    let sendings = ["forwardTo", "forwardAsAttachmentTo", "redirectTo"].into_iter().filter_map(|k| actions.get(k)?.as_array());
    sendings.flatten().filter_map(person).collect()
}

/// A rule's tests, as its `conditions` or `exceptions`; `was`, those the server had: its people
/// ("from these people") stay named so while every text is still one of them or an address.
fn tests_json(tests: &[Condition], was: Option<&Value>) -> Map<String, Value> {
    let t = Tests::of(tests);
    let mut out = Map::new();
    let words = |out: &mut Map<String, Value>, name: &str, v: &[String]| {
        let v = unique(v);
        if !v.is_empty() {
            out.insert(name.into(), json!(v));
        }
    };
    let people = |v: &[String], name: &str| {
        let was = was.and_then(|w| w.get(name)).filter(|w| w.as_array().is_some_and(|l| !l.is_empty()))?;
        if v.is_empty() { None } else { recipients(v, Some(was)) }
    };
    match people(&t.senders, "fromAddresses") {
        Some(who) => drop(out.insert("fromAddresses".into(), who)),
        None => words(&mut out, "senderContains", &t.senders),
    }
    match people(&t.recipients, "sentToAddresses") {
        Some(who) => drop(out.insert("sentToAddresses".into(), who)),
        None => words(&mut out, "recipientContains", &t.recipients),
    }
    words(&mut out, "subjectContains", &t.subjects);
    words(&mut out, "bodyContains", &t.body);
    words(&mut out, "bodyOrSubjectContains", &t.subject_or_body);
    words(&mut out, "headerContains", &t.headers);
    words(&mut out, "categories", &t.categories);
    for (name, is) in [
        ("hasAttachments", t.attachments),
        ("isMeetingRequest", t.meeting),
        ("sentOnlyToMe", t.only_to_me),
        ("sentToMe", t.to_me),
        ("sentCcMe", t.cc_me),
        ("sentToOrCcMe", t.to_or_cc_me),
        ("notSentToMe", t.not_to_me),
    ] {
        if is {
            out.insert(name.into(), Value::Bool(true));
        }
    }
    if let Some(i) = t.importance {
        out.insert("importance".into(), json!(importance_word(i).to_ascii_lowercase()));
    }
    if let Some(s) = t.sensitivity {
        out.insert("sensitivity".into(), json!(s.exchange().to_ascii_lowercase()));
    }
    if let Some((min, max)) = t.size {
        let mut range = Map::new();
        for (name, end) in [("minimumSize", min), ("maximumSize", max)] {
            if let Some(kb) = end {
                range.insert(name.into(), json!(kb.min(i32::MAX as u32)));
            }
        }
        out.insert("withinSizeRange".into(), Value::Object(range));
    }
    out
}

/// A rule's `actions`; `folder`, the id of the one it moves mail to; `was`, those the server had.
fn actions_json(r: &Rule, folder: Option<&str>, was: Option<&Value>) -> Map<String, Value> {
    let mut out = Map::new();
    let mut categories: Vec<String> = Vec::new();
    for a in &r.actions {
        match a {
            RuleAction::MoveTo(_) | RuleAction::MoveToRole(_) => {
                if let Some(folder) = folder {
                    out.insert("moveToFolder".into(), Value::String(folder.to_string()));
                }
            }
            RuleAction::MarkRead => drop(out.insert("markAsRead".into(), Value::Bool(true))),
            RuleAction::Categorize(c) => categories.push(c.clone()),
            RuleAction::Delete => drop(out.insert("delete".into(), Value::Bool(true))),
            RuleAction::DeleteForGood => drop(out.insert("permanentDelete".into(), Value::Bool(true))),
            RuleAction::SetImportance(i) => drop(out.insert("markImportance".into(), json!(importance_word(*i).to_ascii_lowercase()))),
            // Below, each kind once.
            RuleAction::CopyTo(_) | RuleAction::Forward(_) | RuleAction::ForwardAsAttachment(_) | RuleAction::Redirect(_) => {}
            // Never sent: the rules sent are those the server can run (`Rule::server_ready_for`).
            RuleAction::Flag | RuleAction::Pin | RuleAction::MoveToAccount { .. } | RuleAction::Reply(_) | RuleAction::Notify(_) => {}
        }
    }
    if !categories.is_empty() {
        out.insert("assignCategories".into(), json!(categories));
    }
    if let Some(copies) = copy_folder(r) {
        out.insert("copyToFolder".into(), Value::String(copies.to_string()));
    }
    // One that can't be written was refused before (`inbox_rules::unreachable`).
    for (name, to) in [("forwardTo", sent_to(r, forwards)), ("forwardAsAttachmentTo", sent_to(r, attaches)), ("redirectTo", sent_to(r, redirects))] {
        if !to.is_empty()
            && let Some(who) = recipients(&to, was.and_then(|w| w.get(name)))
        {
            out.insert(name.into(), who);
        }
    }
    if r.stop {
        out.insert("stopProcessingRules".into(), Value::Bool(true));
    }
    out
}

/// A rule as Graph's `messageRules` hold it, to make it. Refused when a part of it can't be
/// written: it would be another rule.
pub(super) fn message_rule_json(r: &Rule, folder: Option<&str>, sequence: usize) -> Result<Value> {
    said_whole(r, ServerKind::Graph)?;
    let mut out = json!({
        "displayName": r.name,
        "sequence": sequence,
        "isEnabled": r.enabled,
        "conditions": Value::Object(tests_json(&r.conditions, None)),
        "actions": Value::Object(actions_json(r, folder, None)),
    });
    let exceptions = tests_json(&r.exceptions, None);
    if !exceptions.is_empty() {
        out["exceptions"] = Value::Object(exceptions);
    }
    Ok(out)
}

/// `now`, over what the server had: a `PATCH` may keep what isn't said ("existing properties that
/// are not included in the request body will maintain their previous values"), so each part no
/// longer there is said to be none.
fn over(mut now: Map<String, Value>, was: Option<&Value>) -> Value {
    for (k, _) in was.and_then(Value::as_object).into_iter().flatten().filter(|(k, v)| !v.is_null() && !k.contains('@')) {
        now.entry(k.clone()).or_insert(Value::Null);
    }
    Value::Object(now)
}

/// What is sent to change `was`, a rule as the server listed it, into `r`: of its conditions, its
/// exceptions and its actions, those that changed. One with a part Quatrelle can't say is refused:
/// written over, it would lose that part.
pub(super) fn message_rule_changes(r: &Rule, folder: Option<&str>, sequence: usize, was: &Value) -> Result<Value> {
    said_whole(r, ServerKind::Graph)?;
    let there = rule_read(was).ok_or_else(|| NetError::No(format!("the rule “{}” can't be read on the server", r.name)))?;
    let old = there.rule.ok_or_else(|| not_known_whole(&there.name))?;
    let mut out = json!({ "displayName": r.name, "sequence": sequence, "isEnabled": r.enabled });
    if !same_parts(&old.conditions, &r.conditions) {
        let was = was.get("conditions");
        out["conditions"] = over(tests_json(&r.conditions, was), was);
    }
    let none = parts_of(was, "exceptions").is_empty() && r.exceptions.is_empty();
    if !none && !same_parts(&old.exceptions, &r.exceptions) {
        let was = was.get("exceptions");
        out["exceptions"] = over(tests_json(&r.exceptions, was), was);
    }
    if old.stop != r.stop || !same_parts(&old.actions, &actions_there(r, folder)) {
        let was = was.get("actions");
        out["actions"] = over(actions_json(r, folder, was), was);
    }
    Ok(out)
}
