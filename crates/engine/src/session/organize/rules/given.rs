// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A rule as a command's params have it. What a person says of a rule is taken; what a server
//! gave it, and what Quatrelle notes with it, never comes from there: a command may only give it
//! back as it is here. So no field brings in a rule nobody was shown.

use super::*;

/// The fields of a rule a command names. The first are the person's; the last four are the
/// server's or Quatrelle's, given back as they were or left out.
const FIELDS: [&str; 14] = [
    "name",
    "enabled",
    "account",
    "conditions",
    "matchAll",
    "exceptions",
    "actions",
    "stop",
    "server",
    "sent",
    "remoteId",
    "priority",
    "refused",
    "aside",
];

/// The most rules taken off the list remembered, to be put back as they were (Undo).
const LET_GO_MAX: usize = 500;

fn read(given: &serde_json::Value) -> Result<Rule, CmdError> {
    if let Some(k) = given.as_object().and_then(|o| o.keys().find(|k| !FIELDS.contains(&k.as_str()))) {
        return Err(CmdError::Params(format!("rule: a rule has no `{}`", k.chars().take(60).collect::<String>())));
    }
    serde_json::from_value(given.clone()).map_err(|e| CmdError::Params(format!("rule: {e}")))
}

fn not_theirs(r: &Rule, field: &str) -> CmdError {
    CmdError::Params(format!("rule {}: `{field}` isn't given by a command: leave it out", r.name))
}

impl Session {
    /// The rules here, then those taken off the list this session.
    fn known_rules(&self) -> impl Iterator<Item = &Rule> {
        self.rules.iter().chain(&self.rules_work.let_go)
    }

    /// The rule a command gives.
    pub(crate) fn rule_given(&self, given: &serde_json::Value) -> Result<Rule, CmdError> {
        let mut r = read(given)?;
        if r.aside.is_some() {
            // One of a later version's: as it's kept here, in every part.
            let kept = self.known_rules().find(|k| Rule { agreed: BTreeSet::new(), ..(*k).clone() } == r);
            return kept.cloned().ok_or_else(|| not_theirs(&r, "aside"));
        }
        if let Some(id) = r.remote_id.clone() {
            match self.known_rules().find(|k| k.remote_id.as_ref() == Some(&id)) {
                Some(kept) if kept.account == r.account => r.priority = r.priority.or(kept.priority),
                // For another account's mail now: its server never knew it. Or an id nobody here knows: its rule was
                // deleted on the server while it was being changed. Either way a rule to make, over none that's there.
                _ => (r.remote_id, r.priority) = (None, None),
            }
        }
        if r.priority.is_some() && !self.known_rules().any(|k| k.priority == r.priority && k.remote_id == r.remote_id) {
            return Err(not_theirs(&r, "priority"));
        }
        if r.refused.is_some() && !self.known_rules().any(|k| k.refused == r.refused && k.account == r.account) {
            return Err(not_theirs(&r, "refused"));
        }
        Ok(r)
    }

    /// The rules a command gives (`rules.set`): each id a server gave, once.
    pub(crate) fn rules_given(&self, given: &serde_json::Value) -> Result<Vec<Rule>, CmdError> {
        let list = given.as_array().ok_or_else(|| CmdError::Params("`rules` is a list".into()))?;
        let rules = list.iter().map(|r| self.rule_given(r)).collect::<Result<Vec<_>, _>>()?;
        let mut ids = BTreeSet::new();
        for r in &rules {
            if r.remote_id.as_ref().is_some_and(|id| !ids.insert((r.account.clone(), id.clone()))) {
                return Err(not_theirs(r, "remoteId"));
            }
        }
        Ok(rules)
    }

    /// The rule a command gives for one the server keeps (`id`): what the server noted with it is
    /// as the server has it.
    pub(crate) fn server_rule_given(&self, account: &str, id: &str, given: &serde_json::Value) -> Result<Rule, CmdError> {
        let r = read(given)?;
        let there = self.foreign_rules.iter().find(|f| f.account == account && f.id == id).and_then(|f| f.rule.as_ref());
        for (field, bad) in [
            ("aside", r.aside.is_some()),
            ("refused", r.refused.is_some()),
            ("remoteId", r.remote_id.as_deref().is_some_and(|x| x != id)),
            ("priority", r.priority.is_some() && r.priority != there.and_then(|t| t.priority)),
        ] {
            if bad {
                return Err(not_theirs(&r, field));
            }
        }
        Ok(r)
    }

    /// Why an agent can't give these rules, if it can't: where a rule runs is the person's choice
    /// (on their server it acts while Quatrelle is closed), not theirs.
    pub(crate) fn agent_rules_refusal(&self, id: &str, params: &serde_json::Value) -> Option<String> {
        let given = match id {
            "rules.add" => std::slice::from_ref(params.get("rule")?),
            "rules.set" => params.get("rules")?.as_array()?.as_slice(),
            _ => return None,
        };
        let given: Vec<Rule> = given.iter().filter_map(|v| self.rule_given(v).ok()).filter(|r| r.server).collect();
        // Each of those there already is one of those given back, by its id, else by its name; one
        // more is new, whatever its name. `rules.add` gives none back.
        let mut there: Vec<&Rule> = self.rules.iter().filter(|k| k.server && id == "rules.set").collect();
        let mut back = |r: &Rule, same: fn(&Rule, &Rule) -> bool| {
            there.iter().position(|k| k.account == r.account && same(k, r)).map(|i| there.remove(i)).is_some()
        };
        let by_name: Vec<&Rule> = given.iter().filter(|r| !back(r, |k, r| k.remote_id.is_some() && k.remote_id == r.remote_id)).collect();
        let new = by_name.into_iter().find(|r| !back(r, |k, r| k.name == r.name))?;
        Some(format!("rule {}: only the user puts a rule on their server, from Quatrelle's window: leave `server` out", new.name))
    }

    /// Remember the rules taken off the list that a command couldn't give back otherwise.
    pub(super) fn let_go(&mut self, was: &[Rule]) {
        let gone =
            |r: &&Rule| (r.remote_id.is_some() || r.aside.is_some()) && !self.rules.iter().any(|k| k.remote_id == r.remote_id && k.aside == r.aside);
        let gone: Vec<Rule> = was.iter().filter(gone).cloned().collect();
        self.rules_work.let_go.extend(gone);
        let over = self.rules_work.let_go.len().saturating_sub(LET_GO_MAX);
        self.rules_work.let_go.drain(..over);
    }
}
