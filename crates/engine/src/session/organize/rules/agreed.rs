// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the person agreed a rule may do by itself, kept with it on the disk: whom it sends to,
//! the template it answers with as it was then, deleting for good. A rule that would do more than
//! that is off, however it came to say so: a file changed by another hand, a template rewritten,
//! an address a server gave it.

use sha2::{Digest as _, Sha256};

use super::*;

/// The rules an earlier version of Quatrelle would lose, beside the ones it reads: it never
/// opens this one.
const WHOLE_DOC: &str = "rules-whole.json";

/// A short print of `parts`.
pub(super) fn print(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.len().to_le_bytes());
        h.update(p.as_bytes());
    }
    h.finalize().iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// Whether nothing but its name is left of a rule: what an earlier version wrote back of one it
/// couldn't read.
fn is_stub(r: &Rule) -> bool {
    !r.enabled && r.aside.is_none() && r.conditions.is_empty() && r.exceptions.is_empty() && r.actions.is_empty()
}

impl Session {
    /// What `r` does by itself that the person agrees to first, whether it's on or not.
    pub(super) fn acts_alone(&self, r: &Rule) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for a in &r.actions {
            match a {
                RuleAction::Reply(t) => {
                    let as_it_is = self.template(t).map_or_else(String::new, |t| print(&[&t.text, &t.html]));
                    out.insert(format!("reply:{}:{as_it_is}", t.trim().to_lowercase()));
                }
                // For good, which mail is what counts.
                RuleAction::DeleteForGood => {
                    let which = serde_json::to_string(&(&r.conditions, r.match_all, &r.exceptions)).unwrap_or_default();
                    out.insert(format!("gone:{}", print(&[&which])));
                }
                a => out.extend(
                    a.recipients().iter().map(|to| format!("to:{}", asked::address(to).unwrap_or_else(|| to.trim().to_string()).to_lowercase())),
                ),
            }
        }
        out
    }

    /// Whether the person agreed to all `r` does by itself.
    pub(super) fn agreed_to(&self, r: &Rule) -> bool {
        self.acts_alone(r).is_subset(&r.agreed)
    }

    /// Whether they agreed to it for a rule there is, for the same mail: an address already sent
    /// to isn't new because another went, or because the rule's name changed.
    pub(super) fn agreed_before(&self, r: &Rule, before: &[Rule]) -> bool {
        let does = self.acts_alone(r);
        before.iter().any(|k| k.enabled && (k.account.is_none() || k.account == r.account) && does.is_subset(&k.agreed))
    }

    /// The rules in force here: those on, that do nothing the person didn't agree to (a server's
    /// own aside: it runs whatever is said here).
    pub(super) fn rules_in_force(&self) -> Vec<Rule> {
        self.rules.iter().filter(|r| self.runs_there(r) || self.agreed_to(r)).cloned().collect()
    }

    /// Turn off the rules that would do more by themselves than was agreed to, and say which.
    /// One its server has already is left as the server has it. Whether any was.
    pub(crate) fn turn_off_unagreed(&mut self) -> bool {
        let off: Vec<usize> = self
            .rules
            .iter()
            .enumerate()
            .filter(|(_, r)| r.enabled && r.aside.is_none() && !(r.server && r.remote_id.is_some()) && !self.agreed_to(r))
            .map(|(i, _)| i)
            .collect();
        let mut names: Vec<String> = Vec::new();
        for i in off {
            if let Some(r) = self.rules.get_mut(i) {
                r.enabled = false;
                r.agreed.clear();
                names.push(r.name.clone());
            }
        }
        if !names.is_empty() {
            self.notice_with(
                "These rules are off: what they'd do by themselves isn't what you agreed to. Turn them on again to see it: {rules}",
                &[("rules", &names.join(", "))],
                true,
            );
        }
        !names.is_empty()
    }

    /// Write the rules down: those an earlier version would lose whole in a document of their own
    /// first.
    pub(crate) fn store_rules(&self) -> Result<(), String> {
        let Some(store) = &self.store else { return Ok(()) };
        let kept: Vec<Rule> = quatrelle_model::organize::kept_whole(&self.rules)
            .into_iter()
            .zip(&self.rules)
            .filter(|(whole, _)| *whole)
            .map(|(_, r)| r.clone())
            .collect();
        let before: KeptRules = store.load_doc(WHOLE_DOC).unwrap_or_default();
        if before.0 != kept {
            store.save_doc(WHOLE_DOC, &KeptRules(kept)).map_err(|e| e.to_string())?;
        }
        store.save_doc(RULES_DOC, &KeptRules(self.rules.clone())).map_err(|e| e.to_string())
    }

    /// The rules just read, those an earlier version left only the name of made whole again.
    pub(crate) fn rules_made_whole(&self, rules: Vec<Rule>) -> Vec<Rule> {
        if !rules.iter().any(is_stub) {
            return rules;
        }
        let mut whole = self.store.as_ref().map(|s| s.load_doc::<KeptRules>(WHOLE_DOC).unwrap_or_default().0).unwrap_or_default();
        rules
            .into_iter()
            .map(|r| match whole.iter().position(|w| is_stub(&r) && w.name == r.name && w.account == r.account) {
                Some(i) => whole.remove(i),
                None => r,
            })
            .collect()
    }
}
