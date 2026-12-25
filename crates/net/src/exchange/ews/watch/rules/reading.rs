// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! EWS: a rule read as the server keeps it, in Quatrelle's terms where every part of it can be
//! said there. A part that can't leaves the rule whole on the server: shown, never run here nor
//! changed.

use quatrelle_model::organize::{Condition, ForeignRule, HeaderField, Rule, RuleAction, RulePart, RuleSummary};

use super::{El, address_text, rule_id};
use crate::exchange::inbox_rules::{importance_said, sensitivity_said, words};

fn strings(el: &El) -> Vec<String> {
    el.children("String").map(|s| s.text.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

/// The people a rule names: addresses as Exchange keeps them, which Quatrelle reads by their
/// address, or their name where the server names them by a directory path; `None` for one said by
/// neither, or anything else in the list: without that person, the rule would match other mail
/// (issue #214), or send to fewer people.
fn people(el: &El) -> (Vec<String>, bool) {
    let said: Vec<String> = el.children("Address").filter_map(address_text).collect();
    let whole = said.len() == el.kids.len() && !said.is_empty();
    (said, whole)
}

/// The folder an action names, by the id the server knows it by; the account's folders turn it
/// into a path on the way in (see `worker::path_of_folder_id`).
fn folder(el: &El) -> Option<String> {
    let id = el.child("FolderId").and_then(|f| f.attr("Id")).unwrap_or("");
    (!id.is_empty()).then(|| format!("id:{id}"))
}

/// One test of a rule: as Quatrelle's own (`None`: it has none such), and as it's said.
fn test(k: &El) -> (Option<Condition>, RulePart) {
    let yes = k.text.trim() == "true";
    let plain = |c: Condition| (Some(c.clone()), RulePart::Test(c));
    let unknown = || (None, RulePart::Word(k.name.clone()));
    let field = |field: HeaderField, values: Vec<String>| RulePart::Field { field, list: values.len() > 1, values };
    match k.name.as_str() {
        "ContainsSubjectStrings" => (words(strings(k), Condition::Subject, Condition::SubjectAny), field(HeaderField::Subject, strings(k))),
        "ContainsSenderStrings" => (words(strings(k), Condition::From, Condition::FromAny), field(HeaderField::From, strings(k))),
        "ContainsRecipientStrings" => (words(strings(k), Condition::To, Condition::ToAny), field(HeaderField::To, strings(k))),
        // "From these people" / "sent to these people".
        "FromAddresses" => {
            let (who, whole) = people(k);
            (words(who.clone(), Condition::From, Condition::FromAny).filter(|_| whole), field(HeaderField::From, who))
        }
        "SentToAddresses" => {
            let (who, whole) = people(k);
            (words(who.clone(), Condition::To, Condition::ToAny).filter(|_| whole), field(HeaderField::To, who))
        }
        "HasAttachments" if yes => (Some(Condition::HasAttachment), RulePart::HasAttachment),
        "ContainsBodyStrings" if !strings(k).is_empty() => plain(Condition::Body(strings(k))),
        "ContainsSubjectOrBodyStrings" if !strings(k).is_empty() => plain(Condition::SubjectOrBody(strings(k))),
        "ContainsHeaderStrings" if !strings(k).is_empty() => plain(Condition::Header { name: String::new(), any: strings(k) }),
        // Two categories: whether both are needed isn't documented.
        "Categories" => match strings(k).as_slice() {
            [one] => plain(Condition::Category(one.clone())),
            _ => unknown(),
        },
        "Importance" => importance_said(&k.text).map_or_else(unknown, |i| plain(Condition::Importance(i))),
        "Sensitivity" => sensitivity_said(&k.text).map_or_else(unknown, |s| plain(Condition::Sensitivity(s))),
        "IsMeetingRequest" if yes => plain(Condition::MeetingRequest),
        "NotSentToMe" if yes => plain(Condition::NotToMe),
        "SentCcMe" if yes => plain(Condition::CcMe),
        "SentOnlyToMe" if yes => plain(Condition::OnlyToMe),
        "SentToMe" if yes => plain(Condition::ToMe),
        "SentToOrCcMe" if yes => plain(Condition::ToOrCcMe),
        "WithinDateRange" => match (end(k, "StartDateTime", crate::jmap::utc_date), end(k, "EndDateTime", crate::jmap::utc_date)) {
            (Some(after), Some(before)) if after.is_some() || before.is_some() => plain(Condition::Received { after, before }),
            _ => unknown(),
        },
        "WithinSizeRange" => match (end(k, "MinimumSize", |t| t.parse().ok()), end(k, "MaximumSize", |t| t.parse().ok())) {
            (Some(min), Some(max)) if min.is_some() || max.is_some() => plain(Condition::Size { min, max }),
            _ => unknown(),
        },
        _ => unknown(),
    }
}

/// One end of a range: `Some(None)` when it's left open, `None` when it can't be read.
fn end<T>(range: &El, name: &str, read: impl Fn(&str) -> Option<T>) -> Option<Option<T>> {
    match range.text_of(name).map(str::trim) {
        None | Some("") => Some(None),
        Some(t) => read(t).map(Some),
    }
}

/// The tests of `Conditions` or `Exceptions`: `None` for the first when one of them can't be said.
fn tests(el: Option<&El>) -> (Option<Vec<Condition>>, Vec<RulePart>) {
    let (read, said): (Vec<_>, Vec<_>) = el.map(|e| e.kids.iter().map(test).unzip()).unwrap_or_default();
    (read.into_iter().collect(), said)
}

/// What a rule does: `None` for an action Quatrelle doesn't know; the stop apart.
fn actions(el: Option<&El>) -> (Option<Vec<RuleAction>>, Vec<RulePart>, bool) {
    let (mut read, mut said, mut stop) = (Some(Vec::new()), Vec::new(), false);
    for k in el.map(|e| e.kids.as_slice()).unwrap_or_default() {
        let yes = k.text.trim() == "true";
        let sends = |does: fn(Vec<String>) -> RuleAction| {
            let (who, whole) = people(k);
            (whole.then(|| vec![does(who.clone())]), vec![RulePart::Does(does(who))])
        };
        // The folder by the id the server knows it by isn't a name to say.
        let files = |does: fn(String) -> RuleAction, verb: &str| match folder(k) {
            Some(id) => (Some(vec![does(id)]), vec![RulePart::Word(format!("{verb} to one of its folders"))]),
            None => (None, vec![RulePart::Word(verb.into())]),
        };
        let does = |a: RuleAction| (Some(vec![a.clone()]), vec![RulePart::Does(a)]);
        let unknown = || (None, vec![RulePart::Word(k.name.clone())]);
        let (one, part) = match k.name.as_str() {
            "Delete" if yes => (Some(vec![RuleAction::Delete]), vec![RulePart::Delete]),
            "MarkAsRead" if yes => (Some(vec![RuleAction::MarkRead]), vec![RulePart::MarkRead]),
            "AssignCategories" => {
                (Some(strings(k).into_iter().map(RuleAction::Categorize).collect()), strings(k).into_iter().map(RulePart::Categorise).collect())
            }
            "MoveToFolder" => files(RuleAction::MoveTo, "move"),
            "CopyToFolder" => files(RuleAction::CopyTo, "copy"),
            "ForwardToRecipients" => sends(RuleAction::Forward),
            "ForwardAsAttachmentToRecipients" => sends(RuleAction::ForwardAsAttachment),
            "RedirectToRecipients" => sends(RuleAction::Redirect),
            "MarkImportance" => importance_said(&k.text).map_or_else(unknown, |i| does(RuleAction::SetImportance(i))),
            "PermanentDelete" if yes => does(RuleAction::DeleteForGood),
            "StopProcessingRules" if yes => {
                stop = true;
                continue;
            }
            _ => unknown(),
        };
        read = match (read, one) {
            (Some(mut all), Some(one)) => {
                all.extend(one);
                Some(all)
            }
            _ => None,
        };
        said.extend(part);
    }
    (read, said, stop)
}

/// A rule element read as the server keeps it, without the damaged-XML check of
/// [`server_rule`](super::server_rule).
pub(super) fn read_rule(r: &El) -> ForeignRule {
    let id = rule_id(r);
    let name = r.text_of("DisplayName").unwrap_or("").trim().to_string();
    let enabled = r.text_of("IsEnabled") != Some("false");
    let (conditions, mut when) = tests(r.child("Conditions"));
    let (exceptions, unless) = tests(r.child("Exceptions"));
    let (does, then, stop) = actions(r.child("Actions"));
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
            priority: r.text_of("Priority").and_then(|p| p.trim().parse().ok()),
            ..Default::default()
        }),
        _ => None,
    }
    .filter(Rule::within_bounds);
    ForeignRule { account: String::new(), id, name, enabled, runnable: rule.is_some(), rule, summary: RuleSummary { when, then, stop } }
}
