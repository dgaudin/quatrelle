// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! EWS: the Inbox rules Exchange runs (`GetInboxRules`, `UpdateInboxRules`), read as the server keeps them and written from Quatrelle's.

use super::*;

mod refused;
mod writing;

pub use refused::rule_update_checked;
pub(crate) use writing::inbox_rule_xml;

/// A rule's id: the element's attribute in the schema, its text from a server that keeps the
/// older shape (Exchange 2016 does).
fn rule_id(r: &El) -> String {
    r.child("RuleId").map(|x| x.attr("Id").map(str::to_string).unwrap_or_else(|| x.text.trim().to_string())).unwrap_or_default()
}

/// A person of `FromAddresses` or `SentToAddresses` as Quatrelle says them: their address, or
/// their name where Exchange names them by a directory path (issue #214). `None` when neither is
/// there.
fn address_text(a: &El) -> Option<String> {
    let email = a.text_of("EmailAddress").unwrap_or("").trim();
    let name = a.text_of("Name").unwrap_or("").trim();
    let said = if email.contains('@') { email } else { name };
    (!said.is_empty()).then(|| said.to_string())
}

/// A rule as the server keeps it, in Quatrelle's terms when every part of it can be said there.
pub(crate) fn server_rule(r: &El) -> quatrelle_model::organize::ForeignRule {
    let mut f = read_rule(r);
    // What isn't changed in an edit is read again from the element and written back (`xml_of`).
    // Damaged XML (a name with a quote or a `>` in it, written as it came) can read as another
    // rule there, or come back otherwise each time it's written: such a rule isn't offered as
    // Quatrelle's own, or an edit would send a rule that isn't the one shown.
    let once = xml_of(r);
    let again = parse(&once);
    let steady = again.kids.len() == 1 && xml_of(&again.kids[0]) == once && same_doing(f.rule.as_ref(), read_rule(&again.kids[0]).rule.as_ref());
    if !steady {
        f.rule = None;
    }
    f
}

/// The same rule, read from an element and from the same element written back and read again.
fn same_doing(a: Option<&quatrelle_model::organize::Rule>, b: Option<&quatrelle_model::organize::Rule>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => {
            a.match_all == b.match_all && a.stop == b.stop && same_conditions(&a.conditions, &b.conditions) && a.actions == b.actions
        }
        (None, None) => true,
        _ => false,
    }
}

/// A rule element read as the server keeps it, without the damaged-XML check of [`server_rule`].
fn read_rule(r: &El) -> quatrelle_model::organize::ForeignRule {
    use quatrelle_model::organize::{Condition, ForeignRule, HeaderField, Rule, RuleAction, RulePart, RuleSummary};
    let id = rule_id(r);
    let name = r.text_of("DisplayName").unwrap_or("").trim().to_string();
    let enabled = r.text_of("IsEnabled") != Some("false");
    let strings = |el: &El| -> Vec<String> { el.children("String").map(|s| s.text.trim().to_string()).filter(|s| !s.is_empty()).collect() };
    let mut conditions = Vec::new();
    let mut actions = Vec::new();
    let mut stop = false;
    let mut runnable = true;
    let (mut when, mut then): (Vec<RulePart>, Vec<RulePart>) = (Vec::new(), Vec::new());
    if let Some(c) = r.child("Conditions") {
        for k in &c.kids {
            match k.name.as_str() {
                "ContainsSubjectStrings" => {
                    let v = strings(k);
                    when.push(RulePart::Field { field: HeaderField::Subject, values: v.clone(), list: v.len() > 1 });
                    match v.len() {
                        1 => conditions.push(Condition::Subject(v[0].clone())),
                        0 => runnable = false,
                        _ => conditions.push(Condition::SubjectAny(v)),
                    }
                }
                "ContainsSenderStrings" => {
                    let v = strings(k);
                    when.push(RulePart::Field { field: HeaderField::From, values: v.clone(), list: v.len() > 1 });
                    match v.len() {
                        1 => conditions.push(Condition::From(v[0].clone())),
                        0 => runnable = false,
                        _ => conditions.push(Condition::FromAny(v)),
                    }
                }
                "ContainsRecipientStrings" => {
                    let v = strings(k);
                    when.push(RulePart::Field { field: HeaderField::To, values: v.clone(), list: v.len() > 1 });
                    match v.len() {
                        1 => conditions.push(Condition::To(v[0].clone())),
                        0 => runnable = false,
                        _ => conditions.push(Condition::ToAny(v)),
                    }
                }
                // "From these people" / "sent to these people": addresses as Exchange keeps
                // them, which Quatrelle reads by their address, or their name where the server
                // names them by a directory path; one said by neither (or anything else in the
                // list) leaves the rule as the server has it: run without that person, it would
                // match other mail (issue #214).
                "FromAddresses" | "SentToAddresses" => {
                    let who = k.name == "FromAddresses";
                    let people: Vec<String> = k.children("Address").filter_map(address_text).collect();
                    if people.len() != k.kids.len() {
                        runnable = false;
                    }
                    when.push(RulePart::Field {
                        field: if who { HeaderField::From } else { HeaderField::To },
                        values: people.clone(),
                        list: people.len() > 1,
                    });
                    match (who, people.len()) {
                        (true, 1) => conditions.push(Condition::From(people[0].clone())),
                        (false, 1) => conditions.push(Condition::To(people[0].clone())),
                        (true, 0) | (false, 0) => runnable = false,
                        (true, _) => conditions.push(Condition::FromAny(people)),
                        (false, _) => conditions.push(Condition::ToAny(people)),
                    }
                }
                "HasAttachments" if k.text.trim() == "true" => {
                    conditions.push(Condition::HasAttachment);
                    when.push(RulePart::HasAttachment);
                }
                "ContainsBodyStrings" => {
                    // Quatrelle's rules look at the subject and the addresses, not the body.
                    when.push(RulePart::Header { fields: vec!["body".into()], values: strings(k), list: true });
                    runnable = false;
                }
                other => {
                    when.push(RulePart::Word(other.to_string()));
                    runnable = false;
                }
            }
        }
    }
    // What a rule leaves out isn't said in Quatrelle's rules: one with exceptions is left as the
    // server has it (run here without them, it filed the mail they keep out; issue #214).
    if r.child("Exceptions").is_some_and(|e| !e.kids.is_empty()) {
        when.push(RulePart::Word("Exceptions".into()));
        runnable = false;
    }
    if let Some(a) = r.child("Actions") {
        for k in &a.kids {
            match k.name.as_str() {
                "Delete" if k.text.trim() == "true" => {
                    actions.push(RuleAction::Delete);
                    then.push(RulePart::Delete);
                }
                "MarkAsRead" if k.text.trim() == "true" => {
                    actions.push(RuleAction::MarkRead);
                    then.push(RulePart::MarkRead);
                }
                "AssignCategories" => {
                    for c in strings(k) {
                        actions.push(RuleAction::Categorize(c.clone()));
                        then.push(RulePart::Categorise(c));
                    }
                }
                "MoveToFolder" => {
                    // The folder by the id the server knows it by; the account's folders turn it
                    // into a path on the way in (see `worker::path_of_folder_id`).
                    let id = k.child("FolderId").and_then(|f| f.attr("Id")).unwrap_or("").to_string();
                    if id.is_empty() {
                        runnable = false;
                        then.push(RulePart::Word("move".into()));
                    } else {
                        actions.push(RuleAction::MoveTo(format!("id:{id}")));
                        // The folder by the id the server knows it by isn't a name to say.
                        then.push(RulePart::Word("move to one of its folders".into()));
                    }
                }
                "StopProcessingRules" if k.text.trim() == "true" => stop = true,
                other => {
                    then.push(RulePart::Word(other.to_string()));
                    runnable = false;
                }
            }
        }
    }
    let when = match when.len() {
        0 => RulePart::EveryMessage,
        1 => when.pop().unwrap_or(RulePart::EveryMessage),
        _ => RulePart::All(when),
    };
    let summary = RuleSummary { when, then, stop };
    let rule = runnable.then(|| Rule {
        name: name.clone(),
        enabled,
        account: None,
        conditions,
        match_all: true,
        actions,
        stop,
        server: true,
        remote_id: Some(id.clone()),
        priority: r.text_of("Priority").and_then(|p| p.trim().parse().ok()),
        refused: None,
    });
    ForeignRule { account: String::new(), id, name, enabled, runnable, rule, summary }
}

/// One rule element as the rule watch reads it: the actions kept one by one — the forward and
/// redirect targets above all, the classic exfiltration — an unknown action as `Other` (never
/// taken as harmless), and the server's « not supported / in error » marks as `unsupported`.
pub(super) fn watch_rule(r: &El) -> quatrelle_model::organize::rulewatch::Rule {
    use quatrelle_model::organize::rulewatch::{Action, Condition, Rule};
    let strings = |el: &El| -> Vec<String> { el.children("String").map(|s| s.text.trim().to_string()).filter(|s| !s.is_empty()).collect() };
    // An address as the servers write it: `EmailAddress` inside `Address`, with whatever
    // attributes come along (`RoutingType` on grommunio) ignored; some servers put the address
    // as the `Address` element's own text.
    let addresses = |el: &El| -> Vec<String> {
        el.children("Address")
            .filter_map(|a| {
                a.text_of("EmailAddress").map(|e| e.trim().to_string()).filter(|e| e.contains('@')).or_else(|| {
                    let t = a.text.trim().to_string();
                    if t.contains('@') { Some(t) } else { None }
                })
            })
            .collect()
    };
    let mut conditions = Vec::new();
    if let Some(c) = r.child("Conditions") {
        for k in &c.kids {
            match k.name.as_str() {
                "ContainsSubjectStrings" => conditions.push(Condition::SubjectContains(strings(k))),
                "ContainsBodyStrings" => conditions.push(Condition::BodyContains(strings(k))),
                // EWS keeps `ContainsSenderStrings` as a list of strings (grommunio writes them
                // upper-case; the audit's keyword match ignores case); `FromAddresses` is the
                // list of addresses.
                "ContainsSenderStrings" => conditions.push(Condition::FromContains(strings(k))),
                "FromAddresses" => conditions.push(Condition::FromContains(addresses(k))),
                other => conditions.push(Condition::Other(other.to_string())),
            }
        }
    }
    let mut actions = Vec::new();
    if let Some(a) = r.child("Actions") {
        for k in &a.kids {
            match k.name.as_str() {
                "ForwardToRecipients" | "ForwardAsAttachmentToRecipients" => actions.push(Action::Forward(addresses(k))),
                "RedirectToRecipients" => actions.push(Action::Redirect(addresses(k))),
                "Delete" if k.text.trim() == "true" => actions.push(Action::Delete),
                "PermanentDelete" if k.text.trim() == "true" => actions.push(Action::PermanentDelete),
                "MarkAsRead" if k.text.trim() == "true" => actions.push(Action::MarkRead),
                "MoveToFolder" => {
                    // The folder by the id the server knows it by (its `ChangeKey` comes along on
                    // some servers and is ignored; some put the id as the element's text); the
                    // worker turns it into a path.
                    let id = k
                        .child("FolderId")
                        .and_then(|f| {
                            f.attr("Id").map(str::to_string).or_else(|| {
                                let t = f.text.trim();
                                if t.is_empty() { None } else { Some(t.to_string()) }
                            })
                        })
                        .unwrap_or_default();
                    if id.is_empty() {
                        actions.push(Action::Other("MoveToFolder".into()));
                    } else {
                        actions.push(Action::MoveTo(format!("id:{id}")));
                    }
                }
                "StopProcessingRules" if k.text.trim() == "true" => actions.push(Action::StopProcessing),
                other => actions.push(Action::Other(other.to_string())),
            }
        }
    }
    Rule {
        id: rule_id(r),
        name: r.text_of("DisplayName").unwrap_or("").trim().to_string(),
        enabled: r.text_of("IsEnabled") != Some("false"),
        unsupported: ["IsNotSupported", "IsInError"].iter().any(|k| r.text_of(k) == Some("true") || r.attr(k) == Some("true")),
        conditions,
        actions,
    }
}

/// An element as EWS XML, its names in the `t:` namespace (what a rule sent back must look like).
fn xml_of(el: &El) -> String {
    let attrs: String = el.attrs.iter().filter(|(k, _)| *k != "xmlns" && !k.contains(':')).map(|(k, v)| format!(" {k}=\"{}\"", esc(v))).collect();
    let kids: String = el.kids.iter().map(xml_of).collect();
    format!("<t:{}{attrs}>{}{}</t:{}>", el.name, esc(&el.text), kids, el.name)
}

/// The most rules Exchange answers with (a mailbox's rule list is small; a hostile one isn't
/// unbounded).
const MAX_RULES: usize = 500;

impl Client {
    /// The ids of the rules Exchange keeps for the Inbox, by name.
    pub fn inbox_rule_ids(&self) -> Result<Vec<(String, String)>> {
        Ok(self.inbox_rules()?.into_iter().map(|r| (r.name, r.id)).collect())
    }

    /// The rules the Inbox keeps, as the server has them: Quatrelle's own and the ones made
    /// elsewhere (Outlook, a web page), each with what it does — and whether Quatrelle knows
    /// every part of it (it can then run it here).
    pub fn inbox_rules(&self) -> Result<Vec<quatrelle_model::organize::ForeignRule>> {
        Ok(self.inbox_rules_watch()?.0)
    }

    /// The same list twice: as the dialog shows them, and as the rule watch audits them — every
    /// action kept, including the forward and redirect targets the display doesn't need, and
    /// the server's own « not supported / in error » marks (which make the watch partial).
    pub fn inbox_rules_watch(&self) -> Result<(Vec<quatrelle_model::organize::ForeignRule>, Vec<quatrelle_model::organize::rulewatch::Rule>)> {
        let listed = self.inbox_rule_elements()?;
        Ok((listed.iter().map(server_rule).collect(), listed.iter().map(watch_rule).collect()))
    }

    /// The rule elements a `GetInboxRules` answers with, at most [`MAX_RULES`], as the server
    /// wrote them (what a rule changed here is written over).
    fn inbox_rule_elements(&self) -> Result<Vec<El>> {
        let doc = self.call("<m:GetInboxRules/>")?;
        let m = operation(&doc, "GetInboxRulesResponse")?;
        check_message(m)?;
        // Outlook's copy of the rules (issue #214): a change removes it, asked about first.
        self.outlook_rules_copy.set(Some(m.find("OutlookRuleBlobExists").is_some_and(|b| b.text.trim().eq_ignore_ascii_case("true"))));
        Ok(m.find("InboxRules").map(|l| l.children("Rule").take(MAX_RULES).cloned().collect()).unwrap_or_default())
    }

    /// Turn one of the server's own rules on or off: the rule is sent back as the server keeps
    /// it, with only `IsEnabled` changed (a SetRuleOperation replaces the whole rule).
    pub fn set_rule_enabled(&self, id: &str, enabled: bool) -> Result<()> {
        let mut rule = self.rule_element(id)?.ok_or_else(|| NetError::No("that rule is no longer on the server".into()))?;
        rule.kids.retain(|k| k.name != "IsEnabled");
        rule.kids.push(El { name: "IsEnabled".into(), text: if enabled { "true".into() } else { "false".into() }, ..Default::default() });
        let name = rule.text_of("DisplayName").unwrap_or_default().trim().to_string();
        self.update_rules(&format!("<t:SetRuleOperation>{}</t:SetRuleOperation>", xml_of(&rule)), &[name])
    }

    /// Remove one of the server's own rules.
    pub fn delete_rule(&self, id: &str) -> Result<()> {
        self.update_rules(&format!("<t:DeleteRuleOperation><t:RuleId Id=\"{0}\">{0}</t:RuleId></t:DeleteRuleOperation>", esc(id)), &[])
    }

    /// The element a rule is kept as, found by its id.
    pub(crate) fn rule_element(&self, id: &str) -> Result<Option<El>> {
        Ok(self.inbox_rule_elements()?.into_iter().find(|r| rule_id(r) == id))
    }

    /// The next change of the rules removes the copy Outlook keeps of them, which makes
    /// Exchange refuse every change while it's there (`RemoveOutlookRuleBlob`): the user agreed
    /// to lose the rules Outlook runs only on its computer.
    pub fn replace_outlook_rules(&self) {
        self.replace_outlook_rules.set(true);
    }

    /// Whether Outlook keeps its own copy of the rules, as the last read of them said (`None`
    /// before one): Exchange changes them only once it's removed (issue #214).
    pub fn outlook_rules_copy(&self) -> Option<bool> {
        self.outlook_rules_copy.get()
    }

    /// An `UpdateInboxRules` of these operations, removing Outlook's copy when asked to.
    pub(crate) fn update_request(&self, operations: &str) -> String {
        let remove = if self.replace_outlook_rules.get() { "<m:RemoveOutlookRuleBlob>true</m:RemoveOutlookRuleBlob>" } else { "" };
        format!("<m:UpdateInboxRules>{remove}<m:Operations>{operations}</m:Operations></m:UpdateInboxRules>")
    }

    /// One `UpdateInboxRules`, its answer checked: `names` says the rule each operation is about,
    /// in order, for what a refusal says of it.
    pub(crate) fn update_rules(&self, operations: &str, names: &[String]) -> Result<()> {
        let doc = self.call(&self.update_request(operations))?;
        refused::rule_update_checked(&doc, names)?;
        // Done once: Outlook's copy is gone.
        if self.replace_outlook_rules.replace(false) {
            self.outlook_rules_copy.set(Some(false));
        }
        Ok(())
    }

    /// Create, change and remove the Inbox rules Exchange runs, from Quatrelle's rules: each is
    /// paired with the id of the folder its action moves mail to (`None` for actions that need
    /// none). Answers the id every rule has on the server, by its name.
    ///
    /// Only what Exchange can express is sent ([`Rule::server_ready`]): the engine leaves the
    /// rest at home. A rule the server has never seen is created; one carrying a `remote_id` is
    /// changed; `delete` names the ids to remove, and only ever ones Quatrelle created.
    pub fn set_inbox_rules(&self, wanted: &[(Rule, Option<String>)], delete: &[String]) -> Result<Vec<(String, String)>> {
        if wanted.is_empty() && delete.is_empty() {
            return Ok(Vec::new());
        }
        // What the server has before: a rule it just created is the one it didn't have, and one
        // changed is written over what it was (issue #214).
        let listed = self.inbox_rule_elements()?;
        let before: Vec<String> = listed.iter().map(rule_id).collect();
        let wanted = &still_there(wanted, &before);
        let adopted = adopted_rules(wanted, &listed);
        // A server takes one operation per rule in a request ([MS-OXWSRULES]: a second is a
        // validation error, and nothing is done): the id each rule is written over, once.
        let mut known: Vec<Option<String>> = Vec::with_capacity(wanted.len());
        for (i, (r, _)) in wanted.iter().enumerate() {
            let id = r.remote_id.as_deref().filter(|id| !id.is_empty()).or(adopted.get(i).and_then(Option::as_deref));
            // A rule that claims the id an earlier one is written over is a copy of it: made.
            known.push(id.filter(|id| !known.iter().flatten().any(|k| k == id)).map(str::to_string));
        }
        let mut ops = String::new();
        // The rule each operation is about, in order, for what a refusal says of it.
        let mut names: Vec<String> = Vec::new();
        for (i, (r, folder)) in wanted.iter().enumerate() {
            let known = known.get(i).and_then(Option::as_deref);
            let rule = match known.and_then(|id| listed.iter().find(|e| rule_id(e) == id).map(|e| (id, e))) {
                Some((id, was)) => writing::inbox_rule_over(r, folder.as_deref(), i + 1, id, was),
                None => inbox_rule_xml(r, folder.as_deref(), i + 1, known),
            };
            if known.is_some() {
                ops.push_str(&format!("<t:SetRuleOperation>{rule}</t:SetRuleOperation>"));
            } else {
                ops.push_str(&format!("<t:CreateRuleOperation>{rule}</t:CreateRuleOperation>"));
            }
            names.push(r.name.clone());
        }
        let mut deleted: Vec<&str> = Vec::new();
        for id in delete.iter().map(String::as_str).filter(|id| !id.is_empty()) {
            // Written over in this request (a rule given again without its id, taken as the
            // server's own), deleted once already, or gone from the server (deleted elsewhere):
            // the server keeps it, or will have, or has no such rule to delete.
            if known.iter().flatten().any(|k| k == id) || deleted.contains(&id) || !before.iter().any(|b| b == id) {
                continue;
            }
            deleted.push(id);
            // The id travels both ways: as the attribute the schema names and as the text an
            // older answer shape uses (this Exchange 2016 writes the text).
            ops.push_str(&format!("<t:DeleteRuleOperation><t:RuleId Id=\"{0}\">{0}</t:RuleId></t:DeleteRuleOperation>", esc(id)));
            let name = listed.iter().find(|e| rule_id(e) == id).and_then(|e| e.text_of("DisplayName")).map(str::trim).unwrap_or_default();
            names.push(name.to_string());
        }
        if ops.is_empty() {
            return Ok(Vec::new());
        }
        let doc = self.call(&self.update_request(&ops))?;
        refused::rule_update_checked(&doc, &names)?;
        self.replace_outlook_rules.set(false);
        // Read the ids back: creating a rule answers none. A rule we sent without one is the
        // rule that appeared, under that name.
        let after = self.inbox_rule_ids()?;
        let mut out = Vec::new();
        for (i, (r, _)) in wanted.iter().enumerate() {
            let id = match known.get(i).cloned().flatten() {
                Some(id) => Some(id),
                // Made: the new one of its name no other made claims.
                None => after
                    .iter()
                    .find(|(name, id)| name == &r.name && !before.contains(id) && !out.iter().any(|(_, o): &(String, String)| o == id))
                    .map(|(_, id)| id.clone()),
            };
            match id {
                Some(id) => out.push((r.name.clone(), id)),
                None => log::warn!("the rule {} was sent to Exchange but isn't listed there", r.name),
            }
        }
        Ok(out)
    }
}

/// The rules to send, those whose id the server no longer has (`listed`: deleted elsewhere since,
/// in Outlook or on the web) taken as new: made anew with what they say now, never written over
/// a rule that isn't there (refused, and nothing of the request done) — nor left for the
/// rule's old content to come back. Shared with Graph's.
pub(crate) fn still_there(wanted: &[(Rule, Option<String>)], listed: &[String]) -> Vec<(Rule, Option<String>)> {
    wanted
        .iter()
        .map(|(r, folder)| {
            let mut r = r.clone();
            if r.remote_id.as_deref().is_some_and(|id| !id.is_empty() && !listed.iter().any(|l| l == id)) {
                log::info!("the rule {} is no longer on the server: made anew", r.name);
                r.remote_id = None;
            }
            (r, folder.clone())
        })
        .collect()
}

/// For each rule to send with no id on the server, the server's own rule it is, if any: one of the
/// same name with the same conditions, that no other rule sent claims. It is the rule made there
/// by an earlier send whose id never came back here (Quatrelle, or the CLI, closed before the list
/// was read back): written over, not made again — made again, the server kept one more copy at
/// each connection.
fn adopted_rules(wanted: &[(Rule, Option<String>)], listed: &[El]) -> Vec<Option<String>> {
    let new = |r: &Rule| r.remote_id.as_deref().is_none_or(str::is_empty);
    if !wanted.iter().any(|(r, _)| new(r)) {
        return Vec::new();
    }
    let theirs: Vec<quatrelle_model::organize::ForeignRule> = listed.iter().map(server_rule).filter(|t| !t.id.is_empty()).collect();
    let mut claimed: Vec<&str> = wanted.iter().filter_map(|(r, _)| r.remote_id.as_deref()).filter(|id| !id.is_empty()).collect();
    let mut out: Vec<Option<String>> = Vec::with_capacity(wanted.len());
    for (r, _) in wanted {
        let found = theirs.iter().filter(|_| new(r)).find(|t| {
            !claimed.contains(&t.id.as_str())
                && t.name == r.name.trim()
                && t.rule.as_ref().is_some_and(|t| same_conditions(&t.conditions, &r.conditions))
        });
        if let Some(t) = found {
            log::info!("the rule {} is on the server already ({}): written over, not made again", r.name, t.id);
            claimed.push(&t.id);
        }
        out.push(found.map(|t| t.id.clone()));
    }
    out
}

/// The same conditions, in whichever order.
fn same_conditions(a: &[quatrelle_model::organize::Condition], b: &[quatrelle_model::organize::Condition]) -> bool {
    a.len() == b.len() && a.iter().all(|c| b.contains(c)) && b.iter().all(|c| a.contains(c))
}

/// The rules a `GetInboxRules` answer lists, as the server keeps them, at most [`MAX_RULES`]. For
/// the fuzz target.
#[doc(hidden)]
pub fn rules_listed(doc: &El) -> Vec<quatrelle_model::organize::ForeignRule> {
    let mut out = Vec::new();
    for m in messages(doc) {
        if let Some(list) = m.find("InboxRules") {
            out.extend(list.children("Rule").take(MAX_RULES.saturating_sub(out.len())).map(server_rule));
            if out.len() >= MAX_RULES {
                break;
            }
        }
    }
    out
}

/// A rule as Exchange's XML holds it, written from Quatrelle's (the writer the server takes), to
/// read back. For the fuzz target.
#[doc(hidden)]
pub fn rule_written(r: &Rule, folder: Option<&str>, priority: usize, id: Option<&str>) -> String {
    inbox_rule_xml(r, folder, priority, id)
}

/// The rule elements a `GetInboxRules` answer lists, as the server wrote them, at most
/// [`MAX_RULES`]. For the fuzz target.
#[doc(hidden)]
pub fn rule_elements_listed(doc: &El) -> Vec<El> {
    let mut out = Vec::new();
    for m in messages(doc) {
        if let Some(list) = m.find("InboxRules") {
            out.extend(list.children("Rule").take(MAX_RULES.saturating_sub(out.len())).cloned());
        }
    }
    out
}

/// A rule element as Quatrelle reads it. For the fuzz target.
#[doc(hidden)]
pub fn rule_read(el: &El) -> quatrelle_model::organize::ForeignRule {
    server_rule(el)
}

/// A rule changed here, written over the server's element for it (`was`, its id kept), as the
/// server is sent it (issue #214). For the fuzz target.
#[doc(hidden)]
pub fn rule_written_over(was: &El, r: &Rule, folder: Option<&str>) -> String {
    writing::inbox_rule_over(r, folder, 1, &rule_id(was), was)
}
