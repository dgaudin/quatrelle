// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: a rule made ready for its server, and what Quatrelle's own script there
//! really runs.

use quatrelle_model::organize::{Rule, RuleAction, ServerKind, rulewatch};

use super::*;

impl Worker {
    /// The kind of rules the connection's server runs.
    pub(super) fn rules_kind(&self) -> ServerKind {
        match self.conn {
            Some(Conn::Graph(_)) => ServerKind::Graph,
            Some(Conn::Ews(_)) => ServerKind::Exchange,
            _ => ServerKind::Sieve,
        }
    }

    /// A rule with its folders by the ids the server knows them by: the one it moves mail to
    /// beside it, the one it copies mail to in it (`id:…`). An error when one isn't there: the
    /// rule isn't sent without it.
    pub(super) fn with_folder_ids(&self, rule: &Rule) -> Result<(Rule, Option<String>)> {
        let id = |path: &str| match path.strip_prefix("id:") {
            Some(id) => Ok(id.to_string()),
            None => self.jstate.mailbox(path).map(str::to_string),
        };
        let mut rule = rule.clone();
        let mut moves = None;
        for a in &mut rule.actions {
            match a {
                RuleAction::MoveTo(path) if moves.is_none() => moves = Some(id(path)?),
                RuleAction::MoveToRole(role) if moves.is_none() => {
                    let folder = self.folders.iter().find(|f| f.role == *role && f.mailbox.is_none());
                    let folder = folder.ok_or_else(|| NetError::No("the account has no such folder".into()))?;
                    moves = Some(id(&folder.path)?);
                }
                RuleAction::CopyTo(path) => *path = format!("id:{}", id(path)?),
                _ => {}
            }
        }
        Ok((rule, moves))
    }

    /// Write Quatrelle's own script again when it's one of version 1.14 or before whose marks came
    /// too late for the mail it files: the same rules, nothing asked. When that fails, the script
    /// there goes on as it did, and it's tried again at the next read.
    pub(super) fn write_again_if_outdated<S: std::io::Read + std::io::Write>(
        &self,
        s: &mut crate::sieve::Client<S>,
        body: &mut Option<String>,
        categories: &[(String, String)],
    ) {
        let own = self.own_addresses();
        let Some(rules) = body.as_deref().and_then(|b| crate::sieve::outdated_rules(b, &own, categories)) else { return };
        s.addresses = own;
        match s.set_rules(rules, categories.to_vec()).and_then(|()| s.get(crate::sieve::SCRIPT)) {
            Ok(now) => {
                log::info!("{}: the rules on the server were written again, the marks first", self.acc.id);
                *body = Some(now);
            }
            Err(e) => log::warn!("{}: the rules on the server couldn't be written again: {e}", self.acc.id),
        }
    }

    /// Quatrelle's own script as the watch reads it. While it's word for word what Quatrelle
    /// writes, its rules are those it names; once another program changed it, they're read from
    /// its statements, as anyone's.
    pub(super) fn watch_own_script(&self, body: Option<&str>, active: bool, categories: &[(String, String)]) -> Vec<rulewatch::Rule> {
        let Some(body) = body else { return Vec::new() };
        match crate::sieve::own_rules(body, &self.own_addresses(), categories) {
            Some(rules) => rules
                .iter()
                .enumerate()
                .map(|(n, r)| {
                    let id = format!("sieve:{}#{n}", crate::sieve::SCRIPT);
                    rulewatch::Rule { id, enabled: active && r.enabled, ..rulewatch::from_here(r) }
                })
                .collect(),
            None => foreign_script(&self.acc.id, crate::sieve::SCRIPT, Some(body), active, categories).iter().map(rulewatch::from_foreign).collect(),
        }
    }
}
