// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! EWS: Quatrelle's rules written as Exchange's `InboxRules` hold them, and a rule changed here
//! written over the server's own (issue #214): what wasn't changed goes back as the server wrote
//! it, and the people it names keep the entries the server had.

use super::*;

/// A rule test's values, as Exchange writes a list of them.
fn rule_strings(element: &str, values: &[String]) -> String {
    let list: String = values.iter().filter(|v| !v.trim().is_empty()).map(|v| format!("<t:String>{}</t:String>", esc(v))).collect();
    if list.is_empty() { String::new() } else { format!("<t:{element}>{list}</t:{element}>") }
}

/// The same texts once, whatever their case.
fn unique(v: &mut Vec<String>) {
    let mut seen = std::collections::HashSet::new();
    v.retain(|t| seen.insert(t.trim().to_lowercase()));
}

/// A rule as Exchange's `InboxRules` hold it, for `CreateRuleOperation` / `SetRuleOperation`.
/// Only the parts Exchange can express are written; the engine never sends the others.
///
/// Written as the schema has it (`RulePredicatesType`, `RuleActionsType`): each test and action
/// once, in the schema's order, and the yes-or-no ones saying `true`. Exchange refuses anything
/// else with the whole update: `<t:Delete/>` (an empty boolean) or a sender test after a subject
/// test was enough for every rule sent from here to be turned down. The same test twice (two
/// "from" tests) becomes one list, which Exchange matches when any of it does.
pub(crate) fn inbox_rule_xml(r: &Rule, folder: Option<&str>, priority: usize, id: Option<&str>) -> String {
    format!(
        "<t:Rule>{}<t:Conditions>{}</t:Conditions><t:Actions>{}</t:Actions></t:Rule>",
        rule_head(r, priority, id),
        conditions_xml(r, None),
        actions_xml(r, folder)
    )
}

/// A rule's id, name, place and switch.
fn rule_head(r: &Rule, priority: usize, id: Option<&str>) -> String {
    let mut x = String::new();
    if let Some(id) = id {
        x.push_str(&format!("<t:RuleId Id=\"{0}\">{0}</t:RuleId>", esc(id)));
    }
    x.push_str(&format!("<t:DisplayName>{}</t:DisplayName>", esc(&r.name)));
    // Its place among the server's rules: the one it had, so that changing it leaves the others
    // where they are (a new rule goes last).
    x.push_str(&format!("<t:Priority>{}</t:Priority>", r.priority.unwrap_or(priority as u32)));
    x.push_str(&format!("<t:IsEnabled>{}</t:IsEnabled>", r.enabled));
    x
}

/// A rule's tests, inside `Conditions`. `was`: the rule's `Conditions` as the server had them,
/// whose people (`FromAddresses`, `SentToAddresses`: Outlook's "from people" and "sent to
/// people") stay named so while every text is still one of them or an address.
fn conditions_xml(r: &Rule, was: Option<&El>) -> String {
    let (mut senders, mut recipients, mut subjects, mut attachments) = (Vec::new(), Vec::new(), Vec::new(), false);
    for c in &r.conditions {
        match c {
            Condition::From(t) => senders.push(t.clone()),
            Condition::To(t) => recipients.push(t.clone()),
            Condition::Subject(t) => subjects.push(t.clone()),
            Condition::HasAttachment => attachments = true,
            // A list: any of them matches (Exchange's own "from these people").
            Condition::FromAny(v) => senders.extend(v.iter().cloned()),
            Condition::ToAny(v) => recipients.extend(v.iter().cloned()),
            Condition::SubjectAny(v) => subjects.extend(v.iter().cloned()),
            // Exchange knows neither: the engine keeps those rules at home.
            Condition::AnyText(_) | Condition::Bulk | Condition::ListId(_) => {}
        }
    }
    // People first, each one kept (two can be said alike, one name), then words once each.
    let people = |v: &[String], name: &str| if v.is_empty() { None } else { as_addresses(v, was.and_then(|w| w.child(name))) };
    let from = people(&senders, "FromAddresses");
    let to = people(&recipients, "SentToAddresses");
    for v in [&mut senders, &mut recipients, &mut subjects] {
        unique(v);
    }
    let mut x = String::new();
    if to.is_none() {
        x.push_str(&rule_strings("ContainsRecipientStrings", &recipients));
    }
    if from.is_none() {
        x.push_str(&rule_strings("ContainsSenderStrings", &senders));
    }
    x.push_str(&rule_strings("ContainsSubjectStrings", &subjects));
    if let Some(from) = from {
        x.push_str(&format!("<t:FromAddresses>{from}</t:FromAddresses>"));
    }
    if attachments {
        x.push_str("<t:HasAttachments>true</t:HasAttachments>");
    }
    if let Some(to) = to {
        x.push_str(&format!("<t:SentToAddresses>{to}</t:SentToAddresses>"));
    }
    x
}

/// A rule's actions, inside `Actions`; `folder`, the id of the one it moves mail to.
fn actions_xml(r: &Rule, folder: Option<&str>) -> String {
    let mut x = String::new();
    let mut categories: Vec<String> = r
        .actions
        .iter()
        .filter_map(|a| match a {
            RuleAction::Categorize(c) => Some(c.clone()),
            _ => None,
        })
        .collect();
    unique(&mut categories);
    x.push_str(&rule_strings("AssignCategories", &categories));
    let has = |want: fn(&RuleAction) -> bool| r.actions.iter().any(want);
    if has(|a| matches!(a, RuleAction::Delete)) {
        x.push_str("<t:Delete>true</t:Delete>");
    }
    if has(|a| matches!(a, RuleAction::MarkRead)) {
        x.push_str("<t:MarkAsRead>true</t:MarkAsRead>");
    }
    if let Some(folder) = folder.filter(|_| has(|a| matches!(a, RuleAction::MoveTo(_) | RuleAction::MoveToRole(_)))) {
        x.push_str(&format!("<t:MoveToFolder><t:FolderId Id=\"{}\"/></t:MoveToFolder>", esc(folder)));
    }
    if r.stop {
        x.push_str("<t:StopProcessingRules>true</t:StopProcessingRules>");
    }
    x
}

/// Whether `t` can be a new person of `FromAddresses` or `SentToAddresses`: an address.
fn is_address(t: &str) -> bool {
    let t = t.trim();
    t.split_once('@').is_some_and(|(user, domain)| !user.is_empty() && !domain.is_empty()) && !t.chars().any(char::is_whitespace)
}

/// `texts` as the people of `was` (a rule's `FromAddresses` or `SentToAddresses` as the server
/// wrote it): each one it named as it came (their name, kind and directory path, which Quatrelle
/// doesn't show), matched by its place first, as two can be said alike, then by what it says; a
/// new one by its address. `None` when `was` isn't there or a text is neither: words then, as
/// "from contains" says.
fn as_addresses(texts: &[String], was: Option<&El>) -> Option<String> {
    let mut old: Vec<Option<(&El, String)>> = was?.children("Address").map(|a| address_text(a).map(|t| (a, t))).collect();
    let same = |slot: &Option<(&El, String)>, t: &str| slot.as_ref().is_some_and(|(_, said)| said.as_str() == t.trim());
    let mut kept: Vec<Option<&El>> =
        texts.iter().enumerate().map(|(i, t)| old.get_mut(i).filter(|s| same(s, t)).and_then(Option::take).map(|(a, _)| a)).collect();
    for (t, k) in texts.iter().zip(kept.iter_mut()).filter(|(_, k)| k.is_none()) {
        *k = old.iter_mut().find(|s| same(s, t)).and_then(Option::take).map(|(a, _)| a);
    }
    let mut out = String::new();
    for (t, kept) in texts.iter().zip(kept) {
        match kept {
            Some(a) => out.push_str(&xml_of(a)),
            None if is_address(t) => {
                out.push_str(&format!("<t:Address><t:EmailAddress>{}</t:EmailAddress><t:RoutingType>SMTP</t:RoutingType></t:Address>", esc(t.trim())))
            }
            None => return None,
        }
    }
    Some(out)
}

/// The same parts, whatever their order (the rule editor keeps its own).
fn same_parts<T: std::fmt::Debug>(a: &[T], b: &[T]) -> bool {
    let said = |v: &[T]| {
        let mut v: Vec<String> = v.iter().map(|x| format!("{x:?}")).collect();
        v.sort();
        v
    };
    said(a) == said(b)
}

/// `r`, changed here, written over `was`, the server's own element for it (issue #214): of its
/// conditions, and of its actions, what wasn't changed goes back as the server wrote it, its
/// exceptions too, and the people it names that are still named keep the entries the server
/// had. A rule Quatrelle can't say whole (`server_rule` gives none) is written as it is here.
pub(crate) fn inbox_rule_over(r: &Rule, folder: Option<&str>, priority: usize, id: &str, was: &El) -> String {
    let Some(old) = server_rule(was).rule else {
        return inbox_rule_xml(r, folder, priority, Some(id));
    };
    // The folder as the server names it, as the rule read from it does (`id:…`).
    let actions: Vec<RuleAction> = r
        .actions
        .iter()
        .map(|a| match (a, folder) {
            (RuleAction::MoveTo(_) | RuleAction::MoveToRole(_), Some(f)) => RuleAction::MoveTo(format!("id:{f}")),
            (a, _) => a.clone(),
        })
        .collect();
    let conditions = match was.child("Conditions") {
        Some(c) if old.match_all == r.match_all && same_parts(&old.conditions, &r.conditions) => xml_of(c),
        c => format!("<t:Conditions>{}</t:Conditions>", conditions_xml(r, c)),
    };
    let exceptions = was.child("Exceptions").map(xml_of).unwrap_or_default();
    let actions = match was.child("Actions") {
        Some(a) if old.stop == r.stop && same_parts(&old.actions, &actions) => xml_of(a),
        _ => format!("<t:Actions>{}</t:Actions>", actions_xml(r, folder)),
    };
    format!("<t:Rule>{}{conditions}{exceptions}{actions}</t:Rule>", rule_head(r, priority, Some(id)))
}
