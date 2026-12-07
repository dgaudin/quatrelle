// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The fake EWS server's inbox rules: listed, and changed (made, set, deleted), refused while
//! Outlook's own copy of them is kept.

use super::*;

impl Data {
    /// An inbox rules operation answered; `None` for any other, which `route` answers.
    pub(super) fn rules_route(&mut self, op: &El) -> Option<Vec<String>> {
        let ok = |inner: String| format!("<m:R ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode>{inner}</m:R>");
        let err =
            |code: &str| format!("<m:R ResponseClass=\"Error\"><m:MessageText>{code}</m:MessageText><m:ResponseCode>{code}</m:ResponseCode></m:R>");
        let mut out = Vec::new();
        match op.name.as_str() {
            "GetInboxRules" => {
                if let Some(why) = &self.refuse_rules {
                    out.push(err(why));
                    return Some(out);
                }
                let list: String = if self.rules_raw.is_empty() {
                    self.rules
                        .iter()
                        .enumerate()
                        .map(|(i, (id, name))| {
                            let conditions = self.rule_conditions.iter().find(|(r, _)| r == id).map_or("", |(_, c)| c.as_str());
                            format!(
                                "<t:Rule><t:RuleId Id=\"{}\"/><t:DisplayName>{}</t:DisplayName><t:Priority>{}</t:Priority><t:IsEnabled>true</t:IsEnabled>{conditions}</t:Rule>",
                                esc(id),
                                esc(name),
                                i + 1
                            )
                        })
                        .collect()
                } else {
                    self.rules_raw.iter().map(|r| format!("<t:Rule>{r}</t:Rule>")).collect()
                };
                out.push(ok(format!("<m:OutlookRuleBlobExists>{}</m:OutlookRuleBlobExists><m:InboxRules>{list}</m:InboxRules>", self.outlook_rules)));
            }
            "UpdateInboxRules" if self.outlook_rules && op.text_of("RemoveOutlookRuleBlob") != Some("true") => {
                out.push(err("ErrorOutlookRuleBlobExists"));
            }
            "UpdateInboxRules" => {
                self.outlook_rules = false;
                let mut problem = None;
                if let Some(ops) = op.child("Operations") {
                    for o in &ops.kids {
                        match o.name.as_str() {
                            "CreateRuleOperation" => {
                                let Some(rule) = o.child("Rule") else { continue };
                                let name = rule.text_of("DisplayName").unwrap_or_default().to_string();
                                let id = self.id("R");
                                self.keep_conditions(&id, rule);
                                self.rules.push((id, name));
                            }
                            "SetRuleOperation" => {
                                let Some(rule) = o.child("Rule") else { continue };
                                let id = rule.child("RuleId").and_then(|r| r.attr("Id")).unwrap_or_default().to_string();
                                let name = rule.text_of("DisplayName").unwrap_or_default().to_string();
                                match self.rules.iter_mut().find(|(i, _)| *i == id) {
                                    Some(r) => r.1 = name,
                                    None => problem = Some("ErrorRuleNotFound"),
                                }
                                if problem.is_none() {
                                    self.keep_conditions(&id, rule);
                                }
                            }
                            "DeleteRuleOperation" => {
                                let id = o.child("RuleId").and_then(|r| r.attr("Id")).unwrap_or_default().to_string();
                                self.rules.retain(|(i, _)| *i != id);
                                self.rule_conditions.retain(|(i, _)| *i != id);
                            }
                            _ => {}
                        }
                    }
                }
                out.push(match problem {
                    Some(code) => err(code),
                    None => ok(String::new()),
                });
            }
            _ => return None,
        }
        Some(out)
    }

    /// A rule's conditions as written, listed with it from now on.
    fn keep_conditions(&mut self, id: &str, rule: &El) {
        self.rule_conditions.retain(|(i, _)| i != id);
        if let Some(c) = rule.child("Conditions") {
            self.rule_conditions.push((id.to_string(), xml(c)));
        }
    }
}
