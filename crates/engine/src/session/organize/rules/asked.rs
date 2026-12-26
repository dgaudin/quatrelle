// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is asked before a rule may send mail by itself. Whoever reads a mailbox through a
//! forwarding rule reads it for months: one is only ever kept after the person was shown each
//! address in full. The command answers `{"ask": …}` instead of doing it, and does it once it's
//! run again `confirmed`; an agent can't say that for them. What was agreed to is kept with the
//! rule (`agreed.rs`). A rule from a file comes in turned off, and turning it on asks. Deleting for
//! good is asked about the same way.

use super::*;

/// A rule that would send by itself, as it's asked about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleSends {
    pub rule: String,
    /// Each address in full.
    pub to: Vec<String>,
    /// The template it answers each sender with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    /// It then deletes the message here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deletes: bool,
    /// It deletes for good.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub for_good: bool,
}

/// What running rules now on mail already there would send, or delete for good.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunAsk {
    /// At most this many messages would go…
    pub sends: usize,
    /// …to these addresses,
    pub to: Vec<String>,
    /// and to the senders.
    pub replies: bool,
    /// At most this many would be deleted for good.
    pub deletes: usize,
    /// How many of the messages have to be read first to know.
    pub unread: usize,
}

/// `text` as the one address it is, bare.
pub(super) fn address(text: &str) -> Option<String> {
    let list = quatrelle_model::addr::parse_list(text).ok()?;
    let [one] = list.as_slice() else { return None };
    let a = one.email.trim();
    let (name, domain) = a.rsplit_once('@')?;
    (!name.is_empty() && !domain.is_empty() && !a.contains(|c: char| c.is_whitespace() || c.is_control())).then(|| a.to_string())
}

/// Why a rule can't delete for good by the person's absence ([`Rule::loses_by_absence`]).
pub(super) const LOSES_BY_ABSENCE: &str = "it can't delete for good what isn't sent to you, or only to you, as Quatrelle may not know all your addresses; have it Delete instead (Deleted Items)";

impl RuleSends {
    pub(crate) fn of(r: &Rule) -> RuleSends {
        let templates: Vec<&str> = r.actions.iter().filter_map(|a| if let RuleAction::Reply(t) = a { Some(t.as_str()) } else { None }).collect();
        RuleSends {
            rule: r.name.clone(),
            to: r.recipients().iter().map(|a| address(a).unwrap_or_else(|| a.clone())).collect(),
            reply: Some(templates.join(", ")).filter(|t| !t.is_empty()),
            deletes: r.actions.iter().any(|a| matches!(a, RuleAction::Delete | RuleAction::DeleteForGood)),
            for_good: r.actions.contains(&RuleAction::DeleteForGood),
        }
    }
}

impl Session {
    /// Why rule `r` can't be kept as it is, if it can't: what it sends to, what it answers with,
    /// and what only a server does.
    pub(super) fn sending_refusal(&self, r: &Rule) -> Result<(), CmdError> {
        for a in r.recipients() {
            let Some(bare) = address(&a) else { return Err(CmdError::Params(format!("rule {}: not an email address: {a}", r.name))) };
            let own = r.account.as_deref().map(|id| self.addresses_of(id)).unwrap_or_else(|| self.my_addresses());
            if own.iter().any(|o| quatrelle_model::organize::same_person(o, &bare)) {
                return Err(CmdError::Params(format!("rule {}: it would send mail back to its own account: {bare}", r.name)));
            }
        }
        for a in &r.actions {
            if let RuleAction::Forward(to) | RuleAction::ForwardAsAttachment(to) | RuleAction::Redirect(to) = a
                && to.is_empty()
            {
                return Err(CmdError::Params(format!("rule {}: say whom it sends mail to", r.name)));
            }
            if let RuleAction::Reply(t) = a
                && self.template(t).is_none()
            {
                return Err(CmdError::Params(format!("rule {}: there is no such template: {t}", r.name)));
            }
        }
        Ok(())
    }

    /// Why `r` can't delete for good, if it can't: it goes by the person not being among those a
    /// message is for, or being alone, and only an Exchange server knows all their addresses.
    pub(super) fn absence_refusal(&self, r: &Rule) -> Result<(), CmdError> {
        let knows =
            |r: &Rule| r.server && r.account.as_deref().and_then(|a| self.server_kind(a)).is_some_and(|k| k.is_exchange() && r.server_ready_for(k));
        if r.aside.is_none() && r.loses_by_absence() && !knows(r) {
            return Err(CmdError::Disabled(format!("rule {}: {LOSES_BY_ABSENCE}", r.name)));
        }
        Ok(())
    }

    /// [`Session::absence_refusal`] for the rule's window, before it's saved.
    pub fn rule_loses_by_absence(&self, r: &Rule) -> bool {
        self.absence_refusal(r).is_err()
    }

    /// Why this computer can't do what `r` says, if it can't: a server alone redirects an
    /// Exchange account's mail, and changes a message's importance.
    pub(super) fn runs_here_refusal(&self, r: &Rule) -> Result<(), CmdError> {
        if r.actions.iter().any(|a| matches!(a, RuleAction::SetImportance(_))) {
            return Err(CmdError::Disabled(format!("rule {}: only a rule on the server changes the importance", r.name)));
        }
        let exchange = |a: &AccountState| a.config.ews.is_some() || a.config.graph.is_some();
        let there = self.accounts.iter().any(|a| exchange(a) && r.account.as_ref().is_none_or(|id| *id == a.config.id));
        if there && r.actions.iter().any(|a| matches!(a, RuleAction::Redirect(_))) {
            return Err(CmdError::Disabled(format!("rule {}: only a rule on the server redirects an Exchange account's mail", r.name)));
        }
        if r.loses_by_absence() {
            return Err(CmdError::Disabled(format!("rule {}: {LOSES_BY_ABSENCE}", r.name)));
        }
        if r.recipients().iter().any(|a| address(a).is_none()) {
            return Err(CmdError::Disabled(format!("rule {}: it sends to someone the server alone knows the address of", r.name)));
        }
        Ok(())
    }

    /// Those of `rules` that send, or delete for good, in a way none of `before` was agreed to.
    pub(super) fn new_acts(&self, before: &[Rule], rules: &[Rule]) -> Vec<RuleSends> {
        let new = |r: &&Rule| r.enabled && !self.acts_alone(r).is_empty() && !self.agreed_before(r, before);
        rules.iter().filter(new).map(RuleSends::of).collect()
    }

    /// Keep these rules as [`Session::set_rules`], once the person has seen whom any new one
    /// sends to.
    pub fn set_rules_asking(&mut self, rules: Vec<Rule>, confirmed: bool) -> CmdResult {
        for r in &rules {
            self.sending_refusal(r)?;
            // One kept turned off keeps no other from being changed.
            if r.enabled
                || !self.rules.iter().any(|k| !k.enabled && k.conditions == r.conditions && k.exceptions == r.exceptions && k.actions == r.actions)
            {
                self.absence_refusal(r)?;
            }
        }
        let asks = self.new_acts(&self.rules, &rules);
        if !confirmed && !asks.is_empty() {
            return Ok(serde_json::json!({ "ask": asks }));
        }
        self.set_rules_agreed(rules, confirmed)
    }

    /// Whom the rules an agent asks to keep send to, those kept as they are aside: every address,
    /// and "each sender" for an answer.
    pub(crate) fn rules_write_to(&self, rules: &[Rule]) -> Vec<String> {
        whom(rules.iter().filter(|r| !self.rules.iter().any(|k| Rule { agreed: BTreeSet::new(), ..k.clone() } == **r)))
    }

    /// Whom running rules now (or one) may send to.
    pub(crate) fn rules_run_writes_to(&self, only: Option<usize>) -> Vec<String> {
        whom(self.rules.iter().enumerate().filter(|(i, r)| only.map_or(r.enabled, |o| o == *i) && !r.sent).map(|(_, r)| r))
    }

    /// Whether a rule the account's server keeps deletes for good, as far as the server says.
    pub(super) fn server_rule_deletes_for_good(&self, account: &str, id: &str) -> bool {
        let gone = |p: &quatrelle_model::organize::RulePart| *p == quatrelle_model::organize::RulePart::Does(RuleAction::DeleteForGood);
        self.foreign_rules
            .iter()
            .filter(|r| r.account == account && r.id == id)
            .any(|f| f.summary.then.iter().any(gone) || f.rule.as_ref().is_some_and(|r| r.actions.contains(&RuleAction::DeleteForGood)))
    }

    /// Whom a rule the account's server keeps sends to, as far as the server says.
    pub(crate) fn server_rule_writes_to(&self, account: &str, id: &str) -> Vec<String> {
        let Some(f) = self.foreign_rules.iter().find(|r| r.account == account && r.id == id) else { return Vec::new() };
        let does = f.summary.then.iter().filter_map(|p| match p {
            quatrelle_model::organize::RulePart::Does(a) => Some(a.clone()),
            _ => None,
        });
        let actions = f.rule.iter().flat_map(|r| r.actions.iter().cloned()).chain(does).collect();
        whom(std::iter::once(&Rule { actions, ..Default::default() }))
    }
}

/// How a rule's answer to whoever writes is named among those a command writes to.
const EVERY_SENDER: &str = "each sender";

fn whom<'r>(rules: impl Iterator<Item = &'r Rule>) -> Vec<String> {
    let answer = |a: &RuleAction| matches!(a, RuleAction::Reply(_)).then(|| EVERY_SENDER.to_string());
    rules.flat_map(|r| r.recipients().into_iter().chain(r.actions.iter().filter_map(answer))).collect()
}
