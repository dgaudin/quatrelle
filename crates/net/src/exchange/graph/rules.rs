// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Graph: the mailbox settings — automatic replies, and the Inbox rules Microsoft 365 runs.

use super::*;

impl Client {
    /// The automatic replies.
    pub fn vacation(&self) -> Result<quatrelle_model::job::Vacation> {
        let v = self.get("/me/mailboxSettings/automaticRepliesSetting")?;
        let status = v.get("status").and_then(Value::as_str).unwrap_or("disabled").to_ascii_lowercase();
        let scheduled = status == "scheduled";
        // To the second, as Outlook schedules them (issue #330), in the zone they're given in
        // (UTC unless asked otherwise).
        let at = |k: &str| {
            let d = v.get(k)?;
            let local = jmap::utc_date(d.get("dateTime").and_then(Value::as_str)?)?;
            let zone = d.get("timeZone").and_then(Value::as_str).and_then(quatrelle_model::zone::Zone::named);
            scheduled.then(|| zone.unwrap_or(quatrelle_model::zone::Zone::UTC).to_utc(local))
        };
        let (start, end) = (at("scheduledStartDateTime"), at("scheduledEndDateTime"));
        let day = |t: i64| quatrelle_model::dates::day_string(t.div_euclid(86_400));
        let message = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default();
        let (inside, outside_html) = (message("internalReplyMessage"), message("externalReplyMessage"));
        let (text, external) = (crate::exchange::reply_text(inside), crate::exchange::reply_text(outside_html));
        let outside = match v.get("externalAudience").and_then(Value::as_str).unwrap_or("all").to_ascii_lowercase().as_str() {
            "none" => "none",
            "contactsonly" => "known",
            _ => "",
        };
        let own = !external.is_empty() && external != text;
        Ok(quatrelle_model::job::Vacation {
            enabled: status != "disabled",
            subject: String::new(),
            external: own.then_some(external),
            outside: outside.to_string(),
            text,
            from: start.map(day),
            until: end.map(|t| day(t.saturating_sub(1))),
            starts: start.map(quatrelle_model::dates::utc_stamp),
            ends: end.map(quatrelle_model::dates::utc_stamp),
            formatted: crate::exchange::reply_formatted(inside) || crate::exchange::reply_formatted(outside_html),
            html: crate::exchange::reply_formatted(inside).then(|| inside.to_string()),
            external_html: (own && crate::exchange::reply_formatted(outside_html)).then(|| outside_html.to_string()),
            // Another program's Sieve filters (issue #243): an IMAP account's, never Graph's.
            ..Default::default()
        })
    }

    pub fn set_vacation(&self, v: &quatrelle_model::job::Vacation) -> Result<()> {
        let bound = |exact: &Option<String>, day: &Option<String>, at: &str| crate::exchange::reply_bound(exact.as_deref(), day.as_deref(), at);
        let (start, end) = (bound(&v.starts, &v.from, "00:00:00"), bound(&v.ends, &v.until, "23:59:59"));
        let dated = start.is_some() || end.is_some();
        let audience = match v.outside.as_str() {
            "none" => "none",
            "known" => "contactsOnly",
            _ => "all",
        };
        // The messages as the server keeps them now: their formatting stays while their words do
        // (unread, nothing is written: they'd go as plain text). With no one outside answered and
        // no reply for outside given, the server's stays (inside's was written over it).
        let now = self.get("/me/mailboxSettings/automaticRepliesSetting")?;
        let has = |k: &str| now.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        let mut s = json!({
            "status": if !v.enabled { "disabled" } else if dated { "scheduled" } else { "alwaysEnabled" },
            "externalAudience": audience,
            "internalReplyMessage": crate::exchange::reply_inside(v, &has("internalReplyMessage")),
            "externalReplyMessage": crate::exchange::reply_outside(v, &has("externalReplyMessage")),
        });
        if v.enabled && dated {
            // From the first moment to the last (open ends far off), in UTC.
            let utc = |t: i64| json!({"dateTime": quatrelle_model::dates::utc_date_time(t), "timeZone": "UTC"});
            s["scheduledStartDateTime"] = utc(start.unwrap_or(946_684_800));
            s["scheduledEndDateTime"] = utc(end.unwrap_or(4_102_444_799));
        }
        let body = serde_json::to_vec(&json!({ "automaticRepliesSetting": s })).map_err(|e| NetError::Protocol(e.to_string()))?;
        self.send_raw("PATCH", "/me/mailboxSettings", "application/json", body).map(|_| ())
    }

    /// The ids of the Inbox rules Graph keeps, by name.
    pub fn message_rule_ids(&self) -> Result<Vec<(String, String)>> {
        let v = self.get("/me/mailFolders/inbox/messageRules?$select=id,displayName&$top=500")?;
        Ok(v.get("value")
            .and_then(Value::as_array)
            .map(|list| list.iter().filter_map(|r| Some((r.get("displayName")?.as_str()?.to_string(), r.get("id")?.as_str()?.to_string()))).collect())
            .unwrap_or_default())
    }

    /// The Inbox's rules as Graph lists them: id, name and conditions.
    fn listed_rules(&self) -> Result<Vec<Value>> {
        let v = self.get("/me/mailFolders/inbox/messageRules?$select=id,displayName,conditions&$top=500")?;
        Ok(v.get("value").and_then(Value::as_array).cloned().unwrap_or_default())
    }

    /// The Inbox's rules, as Graph keeps them (made in Outlook on the web, or here).
    pub fn message_rules(&self) -> Result<Vec<quatrelle_model::organize::ForeignRule>> {
        let v = self.get("/me/mailFolders/inbox/messageRules?$select=id,displayName,isEnabled&$top=500")?;
        Ok(v.get("value")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|r| {
                        Some(quatrelle_model::organize::ForeignRule {
                            account: String::new(),
                            id: r.get("id")?.as_str()?.to_string(),
                            name: r.get("displayName").and_then(Value::as_str).unwrap_or("").to_string(),
                            enabled: r.get("isEnabled").and_then(Value::as_bool).unwrap_or(true),
                            runnable: false,
                            rule: None,
                            summary: quatrelle_model::organize::RuleSummary {
                                when: quatrelle_model::organize::RulePart::Unsaid,
                                then: Vec::new(),
                                stop: false,
                            },
                        })
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    /// The Inbox's rules with all they do, in Quatrelle's terms where every part can be said
    /// there: what Quatrelle's own say on the server, after a change it did only in part.
    pub(crate) fn message_rules_whole(&self) -> Result<Vec<quatrelle_model::organize::ForeignRule>> {
        let v = self.get("/me/mailFolders/inbox/messageRules?$top=500")?;
        Ok(v.get("value").and_then(Value::as_array).map(|list| list.iter().take(500).filter_map(rule_read).collect()).unwrap_or_default())
    }

    /// Turn one of the Inbox's rules on or off.
    pub fn set_rule_enabled(&self, id: &str, enabled: bool) -> Result<()> {
        let body = serde_json::to_vec(&json!({ "isEnabled": enabled })).map_err(|e| NetError::Protocol(e.to_string()))?;
        self.send_raw("PATCH", &format!("/me/mailFolders/inbox/messageRules/{}", seg(id)), "application/json", body).map(drop)
    }

    /// Remove one of the Inbox's rules.
    pub fn delete_rule(&self, id: &str) -> Result<()> {
        self.send_raw("DELETE", &format!("/me/mailFolders/inbox/messageRules/{}", seg(id)), "application/json", Vec::new()).map(drop)
    }

    /// Create, change and remove the Inbox rules Graph runs, from Quatrelle's rules, as
    /// [`ews::Client::set_inbox_rules`](crate::ews::Client::set_inbox_rules) does.
    pub fn set_message_rules(&self, wanted: &[(Rule, Option<String>)], delete: &[String]) -> Result<Vec<(String, String)>> {
        if wanted.is_empty() && delete.is_empty() {
            return Ok(Vec::new());
        }
        // What the server has before: a rule it just created is the one it didn't have, and one
        // it has already, sent before the answer was lost, is written over (`adopted_rules`).
        let listed = self.listed_rules()?;
        let before: Vec<String> = listed.iter().filter_map(|r| r.get("id")?.as_str().map(str::to_string)).collect();
        // One whose id the server no longer has (deleted elsewhere) is made anew, as Exchange's.
        let wanted = &crate::ews::still_there(wanted, &before);
        let adopted = adopted_rules(wanted, &listed);
        // The id each rule is written over, once: a rule that claims one an earlier one is
        // written over is a copy of it, made.
        let mut known: Vec<Option<String>> = Vec::with_capacity(wanted.len());
        for (i, (r, _)) in wanted.iter().enumerate() {
            let id = r.remote_id.clone().filter(|id| !id.is_empty()).or_else(|| adopted.get(i).cloned().flatten());
            known.push(id.filter(|id| !known.iter().flatten().any(|k| k == id)));
        }
        for (i, (r, folder)) in wanted.iter().enumerate() {
            let sequence = r.priority.and_then(|p| usize::try_from(p).ok()).unwrap_or(i + 1);
            let body = message_rule_json(r, folder.as_deref(), sequence);
            match known.get(i).and_then(Option::as_deref) {
                Some(id) => {
                    let path = format!("/me/mailFolders/inbox/messageRules/{}", seg(id));
                    self.send_raw("PATCH", &path, "application/json", serde_json::to_vec(&body).map_err(|e| NetError::Protocol(e.to_string()))?)?;
                }
                None => {
                    self.post("/me/mailFolders/inbox/messageRules", &body)?;
                }
            }
        }
        let mut deleted: Vec<&str> = Vec::new();
        for id in delete.iter().map(String::as_str).filter(|id| !id.is_empty()) {
            // Written over just now (a rule given again without its id, taken as the server's
            // own), deleted once already, or gone from the server: the server keeps it, or has
            // deleted it.
            if known.iter().flatten().any(|k| k == id) || deleted.contains(&id) || !before.iter().any(|b| b == id) {
                continue;
            }
            deleted.push(id);
            let path = format!("/me/mailFolders/inbox/messageRules/{}", seg(id));
            self.send_raw("DELETE", &path, "application/json", Vec::new())?;
        }
        let after = self.message_rule_ids()?;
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
                None => log::warn!("the rule {} was sent to Graph but isn't listed there", r.name),
            }
        }
        Ok(out)
    }
}

/// For each rule wanted that has no id on the server yet, the server's rule of the same name and
/// the same conditions, if it has one that no other wanted rule claims: the rule sent before and
/// whose answer was lost (Quatrelle closed, the connection cut, before its id was kept). It's
/// written over, not made a second time, as Exchange's are (`ews::watch::rules`). One of the
/// same name that tests something else is someone else's, made in Outlook: left alone.
fn adopted_rules(wanted: &[(Rule, Option<String>)], listed: &[Value]) -> Vec<Option<String>> {
    let new = |r: &Rule| r.remote_id.as_deref().is_none_or(str::is_empty);
    if !wanted.iter().any(|(r, _)| new(r)) {
        return Vec::new();
    }
    let mut claimed: Vec<String> = wanted.iter().filter_map(|(r, _)| r.remote_id.clone()).filter(|id| !id.is_empty()).collect();
    let mut out = Vec::with_capacity(wanted.len());
    for (r, folder) in wanted {
        let ours = (new(r)).then(|| conditions_of(&message_rule_json(r, folder.as_deref(), 0)));
        let found = ours.and_then(|ours| {
            listed.iter().find_map(|t| {
                let id = t.get("id")?.as_str().filter(|id| !id.is_empty() && !claimed.iter().any(|c| c == id))?;
                let name = t.get("displayName").and_then(Value::as_str).unwrap_or_default();
                (name.trim() == r.name.trim() && conditions_of(t) == ours).then(|| id.to_string())
            })
        });
        if let Some(id) = &found {
            log::info!("the rule {} is on the server already ({id}): written over, not made again", r.name);
            claimed.push(id.clone());
        }
        out.push(found);
    }
    out
}

/// A rule as Graph lists it, read back into Quatrelle's terms ([`message_rule_json`] the other way):
/// its `rule` is `None` when a part of it can't be said there (a condition or an action
/// Quatrelle doesn't know, an exception). The folder it moves mail to by its id (`id:…`).
fn rule_read(r: &Value) -> Option<quatrelle_model::organize::ForeignRule> {
    let id = r.get("id")?.as_str().filter(|id| !id.is_empty())?.to_string();
    let name = r.get("displayName").and_then(Value::as_str).unwrap_or_default().trim().to_string();
    let enabled = r.get("isEnabled").and_then(Value::as_bool).unwrap_or(true);
    let rule = (|| {
        if !parts_of(r, "exceptions").is_empty() {
            return None;
        }
        let words =
            |v: &Value| -> Option<Vec<String>> { v.as_array()?.iter().map(|s| s.as_str().map(str::to_string)).collect::<Option<Vec<String>>>() };
        let one = |mut v: Vec<String>, single: fn(String) -> Condition, any: fn(Vec<String>) -> Condition| match v.len() {
            1 => v.pop().map(single),
            _ => Some(any(v)),
        };
        let mut conditions = Vec::new();
        for (k, v) in parts_of(r, "conditions") {
            conditions.push(match k.as_str() {
                "subjectContains" => one(words(&v)?, Condition::Subject, Condition::SubjectAny)?,
                "senderContains" => one(words(&v)?, Condition::From, Condition::FromAny)?,
                "recipientContains" => one(words(&v)?, Condition::To, Condition::ToAny)?,
                "hasAttachments" => Condition::HasAttachment,
                _ => return None,
            });
        }
        let (mut actions, mut stop) = (Vec::new(), false);
        for (k, v) in parts_of(r, "actions") {
            match k.as_str() {
                "moveToFolder" => actions.push(RuleAction::MoveTo(format!("id:{}", v.as_str()?))),
                "markAsRead" => actions.push(RuleAction::MarkRead),
                "assignCategories" => actions.extend(words(&v)?.into_iter().map(RuleAction::Categorize)),
                "delete" => actions.push(RuleAction::Delete),
                "stopProcessingRules" => stop = true,
                _ => return None,
            }
        }
        Some(Rule {
            name: name.clone(),
            enabled,
            account: None,
            conditions,
            match_all: true,
            actions,
            stop,
            server: true,
            remote_id: Some(id.clone()),
            priority: None,
            refused: None,
        })
    })();
    let summary = quatrelle_model::organize::RuleSummary { when: quatrelle_model::organize::RulePart::Unsaid, then: Vec::new(), stop: false };
    Some(quatrelle_model::organize::ForeignRule { account: String::new(), id, name, enabled, runnable: rule.is_some(), rule, summary })
}

/// A rule's conditions, those set, each list in any order.
fn conditions_of(rule: &Value) -> std::collections::BTreeMap<String, Value> {
    parts_of(rule, "conditions")
}

/// The parts of a rule's `conditions`, `actions` or `exceptions` that are set (not null, false or
/// empty), each list in any order.
fn parts_of(rule: &Value, of: &str) -> std::collections::BTreeMap<String, Value> {
    let Some(all) = rule.get(of).and_then(Value::as_object) else { return std::collections::BTreeMap::new() };
    all.iter()
        .filter(|(_, v)| !matches!(v, Value::Null | Value::Bool(false)) && v.as_array().is_none_or(|a| !a.is_empty()))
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

/// A rule as Graph's `messageRules` hold it. Only the parts Exchange can express are written;
/// the engine never sends the others (`Rule::server_blockers`).
fn message_rule_json(r: &Rule, folder: Option<&str>, sequence: usize) -> Value {
    let mut conditions = serde_json::Map::new();
    let mut subjects: Vec<String> = Vec::new();
    let mut senders: Vec<String> = Vec::new();
    let mut recipients: Vec<String> = Vec::new();
    for c in &r.conditions {
        match c {
            Condition::Subject(t) => subjects.push(t.clone()),
            Condition::From(t) => senders.push(t.clone()),
            Condition::To(t) => recipients.push(t.clone()),
            Condition::SubjectAny(v) => subjects.extend(v.iter().cloned()),
            Condition::FromAny(v) => senders.extend(v.iter().cloned()),
            Condition::ToAny(v) => recipients.extend(v.iter().cloned()),
            Condition::HasAttachment => {
                conditions.insert("hasAttachments".into(), Value::Bool(true));
            }
            Condition::AnyText(_) | Condition::Bulk | Condition::ListId(_) => {}
        }
    }
    if !subjects.is_empty() {
        conditions.insert("subjectContains".into(), json!(subjects));
    }
    if !senders.is_empty() {
        conditions.insert("senderContains".into(), json!(senders));
    }
    if !recipients.is_empty() {
        conditions.insert("recipientContains".into(), json!(recipients));
    }
    let mut actions = serde_json::Map::new();
    for a in &r.actions {
        match a {
            RuleAction::MoveTo(_) | RuleAction::MoveToRole(_) => {
                if let Some(folder) = folder {
                    actions.insert("moveToFolder".into(), Value::String(folder.to_string()));
                }
            }
            RuleAction::MarkRead => {
                actions.insert("markAsRead".into(), Value::Bool(true));
            }
            RuleAction::Categorize(c) => {
                let list = actions.entry("assignCategories").or_insert_with(|| json!([]));
                if let Some(list) = list.as_array_mut() {
                    list.push(Value::String(c.clone()));
                }
            }
            RuleAction::Delete => {
                actions.insert("delete".into(), Value::Bool(true));
            }
            // Never sent: the rules sent are those the server can run (`Rule::server_ready`).
            RuleAction::Flag | RuleAction::Pin | RuleAction::MoveToAccount { .. } => {}
        }
    }
    if r.stop {
        actions.insert("stopProcessingRules".into(), Value::Bool(true));
    }
    json!({
        "displayName": r.name,
        "sequence": sequence,
        "isEnabled": r.enabled,
        "conditions": Value::Object(conditions),
        "actions": Value::Object(actions),
    })
}

#[cfg(test)]
mod tests;
