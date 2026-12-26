// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! EWS: Quatrelle's rules written as Exchange's `InboxRules` hold them, and a rule changed here
//! written over the server's own (issue #214): what wasn't changed goes back as the server wrote
//! it, and the people it names keep the entries the server had.

use quatrelle_model::organize::ServerKind;

use super::*;
use crate::exchange::inbox_rules::{
    Tests, actions_there, attaches, copy_folder, forwards, importance_word, is_address, not_known_whole, redirects, said_whole, same_parts, sent_to,
};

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
/// Refused when a part of it can't be written: it would be another rule.
///
/// Written as the schema has it (`RulePredicatesType`, `RuleActionsType`): each test and action
/// once, in the schema's order, and the yes-or-no ones saying `true`. Exchange refuses anything
/// else with the whole update: `<t:Delete/>` (an empty boolean) or a sender test after a subject
/// test was enough for every rule sent from here to be turned down. The same test twice (two
/// "from" tests) becomes one list, which Exchange matches when any of it does.
pub(crate) fn inbox_rule_xml(r: &Rule, folder: Option<&str>, priority: usize, id: Option<&str>) -> Result<String> {
    said_whole(r, ServerKind::Exchange)?;
    Ok(format!(
        "<t:Rule>{}<t:Conditions>{}</t:Conditions>{}<t:Actions>{}</t:Actions></t:Rule>",
        rule_head(r, priority, id),
        tests_xml(&r.conditions, None),
        exceptions_xml(r, None),
        actions_xml(r, folder, None)
    ))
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

/// A rule's `Exceptions`, none written when it has none.
fn exceptions_xml(r: &Rule, was: Option<&El>) -> String {
    let tests = tests_xml(&r.exceptions, was);
    if tests.is_empty() { String::new() } else { format!("<t:Exceptions>{tests}</t:Exceptions>") }
}

/// A rule's tests, inside `Conditions` or `Exceptions`. `was`: that element as the server had
/// it, whose people (`FromAddresses`, `SentToAddresses`: Outlook's "from people" and "sent to
/// people") stay named so while every text is still one of them or an address.
fn tests_xml(tests: &[Condition], was: Option<&El>) -> String {
    let mut t = Tests::of(tests);
    // People first, each one kept (two can be said alike, one name), then words once each.
    let people =
        |v: &[String], name: &str| if v.is_empty() { None } else { was.and_then(|w| w.child(name)).and_then(|was| as_addresses(v, Some(was))) };
    let from = people(&t.senders, "FromAddresses");
    let to = people(&t.recipients, "SentToAddresses");
    for v in [&mut t.senders, &mut t.recipients, &mut t.subjects, &mut t.body, &mut t.subject_or_body, &mut t.headers, &mut t.categories] {
        unique(v);
    }
    // In the schema's order (`RulePredicatesType`, [MS-OXWSRULES] 2.2.4.4).
    let mut x = String::new();
    let yes = |x: &mut String, is: bool, name: &str| {
        if is {
            x.push_str(&format!("<t:{name}>true</t:{name}>"));
        }
    };
    x.push_str(&rule_strings("Categories", &t.categories));
    x.push_str(&rule_strings("ContainsBodyStrings", &t.body));
    x.push_str(&rule_strings("ContainsHeaderStrings", &t.headers));
    if to.is_none() {
        x.push_str(&rule_strings("ContainsRecipientStrings", &t.recipients));
    }
    if from.is_none() {
        x.push_str(&rule_strings("ContainsSenderStrings", &t.senders));
    }
    x.push_str(&rule_strings("ContainsSubjectOrBodyStrings", &t.subject_or_body));
    x.push_str(&rule_strings("ContainsSubjectStrings", &t.subjects));
    if let Some(from) = from {
        x.push_str(&format!("<t:FromAddresses>{from}</t:FromAddresses>"));
    }
    yes(&mut x, t.attachments, "HasAttachments");
    if let Some(i) = t.importance {
        x.push_str(&format!("<t:Importance>{}</t:Importance>", importance_word(i)));
    }
    yes(&mut x, t.meeting, "IsMeetingRequest");
    yes(&mut x, t.not_to_me, "NotSentToMe");
    yes(&mut x, t.cc_me, "SentCcMe");
    yes(&mut x, t.only_to_me, "SentOnlyToMe");
    if let Some(to) = to {
        x.push_str(&format!("<t:SentToAddresses>{to}</t:SentToAddresses>"));
    }
    yes(&mut x, t.to_me, "SentToMe");
    yes(&mut x, t.to_or_cc_me, "SentToOrCcMe");
    if let Some(s) = t.sensitivity {
        x.push_str(&format!("<t:Sensitivity>{}</t:Sensitivity>", s.exchange()));
    }
    let range = |name: &str, first: (&str, Option<String>), last: (&str, Option<String>)| {
        let ends: String = [first, last].into_iter().filter_map(|(n, v)| v.map(|v| format!("<t:{n}>{v}</t:{n}>"))).collect();
        if ends.is_empty() { String::new() } else { format!("<t:{name}>{ends}</t:{name}>") }
    };
    if let Some((after, before)) = t.received {
        let stamp = |t: Option<i64>| t.map(|t| quatrelle_model::dates::utc_stamp(t.clamp(0, 253_402_300_799)));
        x.push_str(&range("WithinDateRange", ("StartDateTime", stamp(after)), ("EndDateTime", stamp(before))));
    }
    if let Some((min, max)) = t.size {
        // `xs:int`: no more than one holds.
        let kb = |n: Option<u32>| n.map(|n| n.min(i32::MAX as u32).to_string());
        x.push_str(&range("WithinSizeRange", ("MinimumSize", kb(min)), ("MaximumSize", kb(max))));
    }
    x
}

/// The people a rule of the server's sends mail to, as Quatrelle says them.
pub(super) fn people_named(rule: &El) -> Vec<String> {
    let Some(actions) = rule.child("Actions") else { return Vec::new() };
    let sendings =
        actions.kids.iter().filter(|k| matches!(k.name.as_str(), "ForwardAsAttachmentToRecipients" | "ForwardToRecipients" | "RedirectToRecipients"));
    sendings.flat_map(|k| k.children("Address").filter_map(address_text)).collect()
}

/// A rule's actions, inside `Actions`, in the schema's order (`RuleActionsType`, [MS-OXWSRULES]
/// 2.2.4.1); `folder`, the id of the one it moves mail to; `was`, that element as the server had
/// it, whose people stay named as they were.
fn actions_xml(r: &Rule, folder: Option<&str>, was: Option<&El>) -> String {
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
    if let Some(copies) = copy_folder(r) {
        x.push_str(&format!("<t:CopyToFolder><t:FolderId Id=\"{}\"/></t:CopyToFolder>", esc(copies)));
    }
    if has(|a| matches!(a, RuleAction::Delete)) {
        x.push_str("<t:Delete>true</t:Delete>");
    }
    // The people a rule sends to: each one it had as it came, a new one by the address (one
    // that has none was refused before, `unreachable`).
    let sends = |x: &mut String, name: &str, to: Vec<String>| {
        if !to.is_empty()
            && let Some(people) = as_addresses(&to, was.and_then(|w| w.child(name)))
        {
            x.push_str(&format!("<t:{name}>{people}</t:{name}>"));
        }
    };
    sends(&mut x, "ForwardAsAttachmentToRecipients", sent_to(r, attaches));
    sends(&mut x, "ForwardToRecipients", sent_to(r, forwards));
    if let Some(i) = r.actions.iter().find_map(|a| if let RuleAction::SetImportance(i) = a { Some(*i) } else { None }) {
        x.push_str(&format!("<t:MarkImportance>{}</t:MarkImportance>", importance_word(i)));
    }
    if has(|a| matches!(a, RuleAction::MarkRead)) {
        x.push_str("<t:MarkAsRead>true</t:MarkAsRead>");
    }
    if let Some(folder) = folder.filter(|_| has(|a| matches!(a, RuleAction::MoveTo(_) | RuleAction::MoveToRole(_)))) {
        x.push_str(&format!("<t:MoveToFolder><t:FolderId Id=\"{}\"/></t:MoveToFolder>", esc(folder)));
    }
    if has(|a| matches!(a, RuleAction::DeleteForGood)) {
        x.push_str("<t:PermanentDelete>true</t:PermanentDelete>");
    }
    sends(&mut x, "RedirectToRecipients", sent_to(r, redirects));
    if r.stop {
        x.push_str("<t:StopProcessingRules>true</t:StopProcessingRules>");
    }
    x
}

/// `texts` as the people of `was` (a rule's `FromAddresses`, `ForwardToRecipients`… as the server
/// wrote it): each one it named as it came (their name, kind and directory path, which Quatrelle
/// doesn't show), matched by its place first, as two can be said alike, then by what it says; a
/// new one by its address. `None` when a text is neither: words then, as "from contains" says.
fn as_addresses(texts: &[String], was: Option<&El>) -> Option<String> {
    let mut old: Vec<Option<(&El, String)>> =
        was.map(|w| w.children("Address").map(|a| address_text(a).map(|t| (a, t))).collect()).unwrap_or_default();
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

/// `r`, changed here, written over `was`, the server's own element for it (issue #214): of its
/// conditions, its exceptions and its actions, what wasn't changed goes back as the server wrote
/// it, and the people it names that are still named keep the entries the server
/// had. One with a part Quatrelle can't say (`server_rule` gives no rule) is refused: written as
/// it is here, it would lose that part.
pub(crate) fn inbox_rule_over(r: &Rule, folder: Option<&str>, priority: usize, id: &str, was: &El) -> Result<String> {
    said_whole(r, ServerKind::Exchange)?;
    let there = server_rule(was);
    let old = there.rule.ok_or_else(|| not_known_whole(&there.name))?;
    let actions = actions_there(r, folder);
    let conditions = match was.child("Conditions") {
        Some(c) if old.match_all == r.match_all && same_parts(&old.conditions, &r.conditions) => xml_of(c),
        c => format!("<t:Conditions>{}</t:Conditions>", tests_xml(&r.conditions, c)),
    };
    let exceptions = match was.child("Exceptions") {
        Some(e) if same_parts(&old.exceptions, &r.exceptions) => xml_of(e),
        e => exceptions_xml(r, e),
    };
    let actions = match was.child("Actions") {
        Some(a) if old.stop == r.stop && same_parts(&old.actions, &actions) => xml_of(a),
        _ => format!("<t:Actions>{}</t:Actions>", actions_xml(r, folder, was.child("Actions"))),
    };
    Ok(format!("<t:Rule>{}{conditions}{exceptions}{actions}</t:Rule>", rule_head(r, priority, Some(id))))
}
