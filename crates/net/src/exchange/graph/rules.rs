// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Graph: the mailbox settings — automatic replies, and the Inbox rules Microsoft 365 runs.

use super::*;

mod reading;
mod writing;

use reading::{parts_of, rule_read};
use writing::{message_rule_changes, message_rule_json};

/// The most rules read of a mailbox.
const MAX_RULES: usize = 500;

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

    /// The Inbox's rules as Graph keeps them, whole.
    fn listed_rules(&self) -> Result<Vec<Value>> {
        let v = self.get("/me/mailFolders/inbox/messageRules?$top=500")?;
        Ok(v.get("value").and_then(Value::as_array).map(|l| l.iter().take(MAX_RULES).cloned().collect()).unwrap_or_default())
    }

    /// The Inbox's rules with all they do, in Quatrelle's terms where every part can be said
    /// there: made in Outlook, on the web, or here.
    pub fn message_rules(&self) -> Result<Vec<quatrelle_model::organize::ForeignRule>> {
        Ok(self.listed_rules()?.iter().filter_map(rule_read).collect())
    }

    /// The same list twice: as the dialog shows them, and as the rule watch audits them, every
    /// action kept, the ones Quatrelle doesn't know too.
    pub fn message_rules_watch(&self) -> Result<(Vec<quatrelle_model::organize::ForeignRule>, Vec<quatrelle_model::organize::rulewatch::Rule>)> {
        let listed = self.listed_rules()?;
        Ok((listed.iter().filter_map(rule_read).collect(), listed.iter().filter_map(reading::watch_rule).collect()))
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
        self.set_message_rules_among(wanted, delete, &[])
    }

    /// The same, the rules put in their places among the account's own (`order`), none of which is
    /// taken for one still to be made. A rule sent but not listed after comes back without an id.
    pub fn set_message_rules_among(
        &self,
        wanted: &[(Rule, Option<String>)],
        delete: &[String],
        order: &[quatrelle_model::organize::RuleOrder],
    ) -> Result<Vec<(String, String)>> {
        if wanted.is_empty() && delete.is_empty() {
            return Ok(Vec::new());
        }
        // What the server has before: a rule it just created is the one it didn't have, and one
        // it has already, sent before the answer was lost, is written over (`adopted_rules`).
        let listed = self.listed_rules()?;
        let before: Vec<String> = listed.iter().filter_map(|r| r.get("id")?.as_str().map(str::to_string)).collect();
        // One whose id the server no longer has (deleted elsewhere) is made anew, as Exchange's.
        let mut wanted = crate::ews::still_there(wanted, &before);
        let ours: Vec<&str> = order.iter().filter_map(|o| o.id.as_deref()).collect();
        let adopted = adopted_rules(&wanted, &listed, &ours);
        // The id each rule is written over, once: a rule that claims one an earlier one is
        // written over is a copy of it, made.
        let mut known: Vec<Option<String>> = Vec::with_capacity(wanted.len());
        for (i, (r, _)) in wanted.iter().enumerate() {
            let id = r.remote_id.clone().filter(|id| !id.is_empty()).or_else(|| adopted.get(i).cloned().flatten());
            known.push(id.filter(|id| !known.iter().flatten().any(|k| k == id)));
        }
        let place = |r: &Value| r.get("sequence").and_then(Value::as_u64).and_then(|p| u32::try_from(p).ok());
        let places: Vec<(String, u32)> = listed.iter().filter_map(|r| Some((r.get("id")?.as_str()?.to_string(), place(r)?))).collect();
        crate::exchange::inbox_rules::put_in_place(&mut wanted, &known, order, &places);
        // One that can't be said whole isn't sent (without one of the people it sends to, it would
        // do something else), and one the server refuses isn't kept: refused by its name, and the
        // others go.
        let mut refused: Vec<String> = Vec::new();
        for (i, (r, folder)) in wanted.iter().enumerate() {
            let id = known.get(i).and_then(Option::as_deref);
            let was = id.and_then(|id| listed.iter().find(|t| t.get("id").and_then(Value::as_str) == Some(id)));
            if let Some(who) = crate::exchange::inbox_rules::unreachable(r, &was.map(writing::people_named).unwrap_or_default()) {
                refused.push(crate::exchange::inbox_rules::no_address(&r.name, &who));
                continue;
            }
            let place = r.priority.and_then(|p| usize::try_from(p).ok());
            let written = match was {
                Some(was) => {
                    let there = was.get("sequence").and_then(Value::as_u64).and_then(|p| usize::try_from(p).ok());
                    message_rule_changes(r, folder.as_deref(), place.or(there).unwrap_or(i + 1), was)
                }
                None => message_rule_json(r, folder.as_deref(), place.unwrap_or(i + 1)),
            };
            let body = match written {
                Ok(body) => body,
                Err(NetError::No(why)) => {
                    refused.push(why);
                    continue;
                }
                Err(e) => return Err(e),
            };
            let sent = match id.filter(|_| was.is_some()) {
                Some(id) => {
                    let path = format!("/me/mailFolders/inbox/messageRules/{}", seg(id));
                    let body = serde_json::to_vec(&body).map_err(|e| NetError::Protocol(e.to_string()))?;
                    self.send_raw("PATCH", &path, "application/json", body).map(|_| ())
                }
                None => self.post("/me/mailFolders/inbox/messageRules", &body).map(|_| ()),
            };
            match sent {
                Err(NetError::No(why)) => refused.push(format!("the rule “{}”: {why}", r.name)),
                sent => sent?,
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
        if !refused.is_empty() {
            return Err(NetError::No(refused.join("; ")));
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
                None => {
                    log::warn!("the rule {} was sent to Graph but isn't listed there", r.name);
                    out.push((r.name.clone(), String::new()));
                }
            }
        }
        Ok(out)
    }
}

/// For each rule wanted that has no id on the server yet, the server's rule of the same name and
/// the same conditions, if it has one that no other rule of the account's (`ours`) claims: the rule sent before and
/// whose answer was lost (Quatrelle closed, the connection cut, before its id was kept). It's
/// written over, not made a second time, as Exchange's are (`ews::watch::rules`). One of the
/// same name that tests something else is someone else's, made in Outlook: left alone.
fn adopted_rules(wanted: &[(Rule, Option<String>)], listed: &[Value], ours: &[&str]) -> Vec<Option<String>> {
    let new = |r: &Rule| r.remote_id.as_deref().is_none_or(str::is_empty);
    if !wanted.iter().any(|(r, _)| new(r)) {
        return Vec::new();
    }
    let sent = wanted.iter().filter_map(|(r, _)| r.remote_id.clone()).filter(|id| !id.is_empty());
    let mut claimed: Vec<String> = sent.chain(ours.iter().map(|id| id.to_string())).collect();
    let mut out = Vec::with_capacity(wanted.len());
    for (r, folder) in wanted {
        let ours = new(r).then(|| message_rule_json(r, folder.as_deref(), 0).ok()).flatten().map(|v| tests_of(&v));
        let found = ours.and_then(|ours| {
            listed.iter().find_map(|t| {
                let id = t.get("id")?.as_str().filter(|id| !id.is_empty() && !claimed.iter().any(|c| c == id))?;
                let name = t.get("displayName").and_then(Value::as_str).unwrap_or_default();
                (name.trim() == r.name.trim() && tests_of(t) == ours).then(|| id.to_string())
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

/// A rule's conditions and exceptions, those set, each list in any order.
fn tests_of(rule: &Value) -> [std::collections::BTreeMap<String, Value>; 2] {
    [parts_of(rule, "conditions"), parts_of(rule, "exceptions")]
}

/// A rule as Graph lists it, read. For the fuzz target.
#[doc(hidden)]
pub fn listed_rule_read(rule: &Value) -> Option<quatrelle_model::organize::ForeignRule> {
    rule_read(rule)
}

/// What is sent to change a rule Graph listed (`{}`: to make one). For the fuzz target.
#[doc(hidden)]
pub fn rule_changes(rule: &Rule, folder: Option<&str>, was: &Value) -> Result<Value> {
    if was.as_object().is_some_and(serde_json::Map::is_empty) {
        return message_rule_json(rule, folder, 1);
    }
    message_rule_changes(rule, folder, 1, was)
}

#[cfg(test)]
mod tests;
