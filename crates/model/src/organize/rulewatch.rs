// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Watching the mail rules a server keeps, for signs of a compromised mailbox.
//!
//! Pure, no I/O: the fetchers in `net` (EWS, Graph, Sieve) turn each rule the server lists
//! into a [`Rule`] — every rule, including the ones Quatrelle made itself and ones with no
//! name, since an attacker's rule must not hide among them — and the engine runs [`audit`]
//! over the list against the baseline the user accepted. Nothing here reads a message's
//! content, and no secret ever lands in a persisted document (see [`WatchDoc`]).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A rule as the server keeps it, reduced to what an audit needs. `unsupported` is the
/// server's own word for a rule it runs but won't describe (or that is in error): kept, and
/// it makes the watch partial.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    #[serde(default)]
    pub unsupported: bool,
    #[serde(default)]
    pub conditions: Vec<Condition>,
    #[serde(default)]
    pub actions: Vec<Action>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Condition {
    SubjectContains(Vec<String>),
    BodyContains(Vec<String>),
    FromContains(Vec<String>),
    Other(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    /// `ForwardToRecipients` / `ForwardAsAttachmentToRecipients` (EWS), `forwardTo` (Graph).
    Forward(Vec<String>),
    /// `RedirectToRecipients` (EWS), `redirect` (Sieve), `redirectTo` (Graph).
    Redirect(Vec<String>),
    Delete,
    PermanentDelete,
    MoveTo(String),
    MarkRead,
    StopProcessing,
    /// Anything the parser doesn't know: never taken as harmless, it makes the watch partial.
    Other(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    #[default]
    Info,
    Warning,
    Critical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Change {
    /// First audit ever: no baseline, the rule was already there.
    Existing,
    Added,
    Modified,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    ExternalForward {
        targets: Vec<String>,
    },
    Deletes,
    MovedToLowTrafficFolder {
        folder: String,
    },
    SilentMove,
    MatchesEverything,
    SensitiveKeywords {
        keywords: Vec<String>,
    },
    SuspiciousName,
    /// Anything else the audit wants to say (the fraud watch's findings, as their key).
    Other(String),
}

/// One rule worth telling the user about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub rule_id: String,
    pub rule_name: String,
    pub change: Change,
    pub severity: Severity,
    pub reasons: Vec<Reason>,
}

impl Finding {
    /// A stable fingerprint, so a finding still there at the next audit is notified only once.
    pub fn key(&self) -> String {
        format!("{}|{:?}|{:?}", self.rule_id, self.change, self.reasons)
    }
}

/// Whether the watch could see everything the server runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Coverage {
    #[default]
    Complete,
    /// Some rule (or action) the parser couldn't read: the server may be running more than
    /// what was seen — shown as partial, never as "all is well".
    Partial,
}

/// The watch's verdict on a list of rules: partial as soon as one rule is unsupported or has
/// an action the parser didn't know.
pub fn coverage(rules: &[Rule]) -> Coverage {
    let partial = rules.iter().any(|r| r.unsupported || r.actions.iter().any(|a| matches!(a, Action::Other(_))));
    if partial { Coverage::Partial } else { Coverage::Complete }
}

/// The account's own domains: its address's and its login's (when that is an address), plus
/// the ones the user added as trusted.
pub fn own_domains(email: &str, username: &str, trusted: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for a in [email, username] {
        if let Some(d) = domain_of(a)
            && !out.contains(&d)
        {
            out.push(d);
        }
    }
    for d in trusted {
        let d = d.trim().trim_start_matches('@').trim_end_matches('.').to_lowercase();
        if !d.is_empty() && !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

/// The state of the watch on one account, as kept in its document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WatchState {
    #[default]
    NeverRun,
    Complete,
    Partial,
    /// The server's rules couldn't be read (EWS disabled, server down…): never read as "no
    /// rules", and the baseline is left alone.
    Unavailable,
}

/// The per-account document `rulewatch.json`: the baseline the user accepted, the last list
/// the server gave, the findings of the last audit and what was already notified. No message
/// content, no secret.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchDoc {
    #[serde(default = "watch_schema")]
    pub schema_version: u32,
    /// The rules accepted as they are (« this is me »): the audit compares the server's list
    /// to this one. Advanced only by `security.rules.accept`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline: Option<Vec<Rule>>,
    /// The last list the server gave.
    #[serde(default)]
    pub last_rules: Vec<Rule>,
    #[serde(default)]
    pub state: WatchState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    /// When the last audit ran, in seconds since the epoch.
    #[serde(default)]
    pub last_audit: i64,
    /// How often the watch reads the rules again, in seconds.
    #[serde(default = "default_interval")]
    pub interval_secs: u64,
    /// Extra domains of the organisation, added by `security.rules.trustedDomains`.
    #[serde(default)]
    pub trusted_domains: Vec<String>,
    /// Fingerprints of the findings already notified.
    #[serde(default)]
    pub notified: Vec<String>,
    /// The findings of the last audit.
    #[serde(default)]
    pub findings: Vec<Finding>,
    /// The other signals (auto-replies, delegates, permissions, folders): the baseline the user
    /// accepted, the last read, and the per-signal state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline_signals: Option<signals::Signals>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_signals: Option<signals::Signals>,
    #[serde(default)]
    pub signal_states: signals::SignalStates,
    /// The findings of the last signals audit.
    #[serde(default)]
    pub signal_findings: Vec<signals::SignalFinding>,
    /// Experimental: read the Inbox's associated `IPM.Rule.*` items too (MFCMAPI-style hidden
    /// rules). Off by default.
    #[serde(default)]
    pub experimental_associated_rules: bool,
    /// The delegates the user made here, which the watch doesn't tell of as someone else's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub own_delegates: Vec<signals::OwnDelegate>,
}

impl Default for WatchDoc {
    fn default() -> Self {
        // The same defaults an empty document reads with.
        Self {
            schema_version: WATCH_SCHEMA,
            baseline: None,
            last_rules: Vec::new(),
            state: WatchState::NeverRun,
            last_error: None,
            last_audit: 0,
            interval_secs: DEFAULT_INTERVAL_SECS,
            trusted_domains: Vec::new(),
            notified: Vec::new(),
            findings: Vec::new(),
            baseline_signals: None,
            last_signals: None,
            signal_states: Default::default(),
            signal_findings: Vec::new(),
            experimental_associated_rules: false,
            own_delegates: Vec::new(),
        }
    }
}

/// One line of the per-account audit journal `rulewatch-journal.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JournalEntry {
    /// When, in seconds since the epoch.
    pub at: i64,
    pub rule_id: String,
    pub rule_name: String,
    pub change: Change,
    pub severity: Severity,
    #[serde(default)]
    pub reasons: Vec<Reason>,
    pub coverage: Coverage,
    /// Set when the entry is about a signal, not a rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal: Option<signals::SignalKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal_reason: Option<signals::SignalReason>,
}

/// The per-account audit journal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Journal {
    #[serde(default = "watch_schema")]
    pub schema_version: u32,
    #[serde(default)]
    pub entries: Vec<JournalEntry>,
}

impl Default for Journal {
    fn default() -> Self {
        Self { schema_version: WATCH_SCHEMA, entries: Vec::new() }
    }
}

pub const WATCH_DOC: &str = "rulewatch.json";
pub const WATCH_JOURNAL: &str = "rulewatch-journal.json";
pub const WATCH_SCHEMA: u32 = 1;
/// The journal is capped: a hostile server listing thousands of rules must not grow it forever.
pub const MAX_JOURNAL_ENTRIES: usize = 500;
pub const MAX_NOTIFIED: usize = 1000;
/// Kept of the delegates the user made here.
pub const MAX_OWN_DELEGATES: usize = 200;
pub const DEFAULT_INTERVAL_SECS: u64 = 600;

fn watch_schema() -> u32 {
    WATCH_SCHEMA
}

fn default_interval() -> u64 {
    DEFAULT_INTERVAL_SECS
}

/// A rule as a foreign rule holds it (Graph, Sieve): when the server rule is fully known
/// (`runnable`), its conditions and actions are mapped; anything else becomes `Other` — so a
/// source whose parser is lossy reports a partial watch rather than missing a rule.
pub fn from_foreign(f: &crate::organize::ForeignRule) -> Rule {
    use crate::organize::RuleAction as A;
    let (conditions, actions) = match &f.rule {
        Some(r) => parts(r),
        // Whom it sends mail to is known all the same, when it's said.
        None => {
            let sends = f.summary.then.iter().filter_map(|p| match p {
                crate::organize::RulePart::Does(A::Forward(to) | A::ForwardAsAttachment(to)) => Some(Action::Forward(to.clone())),
                crate::organize::RulePart::Does(A::Redirect(to)) => Some(Action::Redirect(to.clone())),
                _ => None,
            });
            (Vec::new(), sends.chain([Action::Other("the server wouldn't say what it does".into())]).collect())
        }
    };
    Rule { id: f.id.clone(), name: f.name.clone(), enabled: f.enabled, unsupported: !f.runnable && f.rule.is_none(), conditions, actions }
}

/// The conditions and the actions of a rule in Quatrelle's terms, as the watch looks at them.
fn parts(r: &crate::organize::Rule) -> (Vec<Condition>, Vec<Action>) {
    use crate::organize::{Condition as C, RuleAction as A};
    let conditions = r.conditions.iter().map(|c| match c {
        C::From(t) => Condition::FromContains(vec![t.clone()]),
        C::FromAny(t) => Condition::FromContains(t.clone()),
        C::Subject(t) => Condition::SubjectContains(vec![t.clone()]),
        C::SubjectAny(t) => Condition::SubjectContains(t.clone()),
        C::AnyText(t) => Condition::BodyContains(vec![t.clone()]),
        C::Body(t) | C::SubjectOrBody(t) => Condition::BodyContains(t.clone()),
        other => Condition::Other(format!("{other:?}")),
    });
    // An exception narrows a rule: said, so that a change to it is one the watch sees.
    let exceptions = r.exceptions.iter().map(|c| Condition::Other(format!("except {c:?}")));
    let actions = r.actions.iter().map(|a| match a {
        A::MoveTo(path) => Action::MoveTo(path.clone()),
        A::MoveToRole(role) => Action::MoveTo(role.code().to_string()),
        A::MarkRead => Action::MarkRead,
        A::Delete => Action::Delete,
        A::DeleteForGood => Action::PermanentDelete,
        A::Forward(to) | A::ForwardAsAttachment(to) => Action::Forward(to.clone()),
        A::Redirect(to) => Action::Redirect(to.clone()),
        other => Action::Other(format!("{other:?}")),
    });
    (conditions.chain(exceptions).collect(), actions.collect())
}

/// What the id of a rule run on this computer starts with, in the watch's list.
pub const HERE: &str = "here:";

/// A rule this computer runs, for the watch: one that forwards mail from here is as telling as
/// one the server runs. Known by its name (it has no other id), and what the watch has no word
/// for is known all the same: it doesn't make the watch partial.
pub fn from_here(r: &crate::organize::Rule) -> Rule {
    let (conditions, mut actions) = parts(r);
    actions.retain(|a| !matches!(a, Action::Other(_)));
    Rule { id: format!("{HERE}{}", r.name), name: r.name.clone(), enabled: r.enabled, unsupported: false, conditions, actions }
}

const SENSITIVE_KEYWORDS: &[&str] =
    &["invoice", "facture", "payment", "paiement", "virement", "iban", "wire", "password", "mot de passe", "security", "sécurité", "bank", "banque"];

/// Folders where a message leaves the user's sight.
const DISPOSAL_FOLDERS: &[&str] = &["deleted", "éléments supprimés", "trash", "corbeille", "junk", "courrier indésirable", "spam"];

/// Folders one almost never looks at.
const LOW_TRAFFIC_FOLDERS: &[&str] = &["rss", "archive", "conversation history", "historique des conversations"];

/// The domain of an address, lowercased, `Name <a@b.c>` included; `None` when it isn't one.
pub fn domain_of(addr: &str) -> Option<String> {
    let inner = addr.rsplit('<').next().unwrap_or(addr);
    let inner = inner.trim_end_matches('>').trim();
    let (_, domain) = inner.rsplit_once('@')?;
    let domain = domain.trim().trim_end_matches('.').to_lowercase();
    if domain.is_empty() || domain.contains(char::is_whitespace) { None } else { Some(domain) }
}

fn is_internal(addr: &str, own_domains: &[String]) -> bool {
    let Some(domain) = domain_of(addr) else {
        return false; // an unreadable address is treated as external
    };
    own_domains.iter().any(|own| {
        let own = own.trim().trim_start_matches('@').to_lowercase();
        !own.is_empty() && (domain == own || domain.ends_with(&format!(".{own}")))
    })
}

fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| haystack.contains(n))
}

fn suspicious_name(name: &str) -> bool {
    let name = name.trim();
    name.chars().count() <= 1 || name.chars().all(|c| !c.is_alphanumeric())
}

fn severity_of(reason: &Reason) -> Severity {
    match reason {
        Reason::ExternalForward { .. } | Reason::Deletes => Severity::Critical,
        Reason::MovedToLowTrafficFolder { .. }
        | Reason::SilentMove
        | Reason::MatchesEverything
        | Reason::SensitiveKeywords { .. }
        | Reason::SuspiciousName => Severity::Warning,
        // Set by the caller for its own findings (the fraud watch's): kept as it came.
        Reason::Other(_) => Severity::Warning,
    }
}

fn analyse(rule: &Rule, own_domains: &[String]) -> Vec<Reason> {
    let mut external: Vec<String> = Vec::new();
    let mut deletes = false;
    let mut mark_read = false;
    let mut moved = false;
    let mut low_traffic: Option<String> = None;

    for action in &rule.actions {
        match action {
            Action::Forward(targets) | Action::Redirect(targets) => {
                for target in targets {
                    if !is_internal(target, own_domains) {
                        external.push(target.clone());
                    }
                }
            }
            Action::Delete | Action::PermanentDelete => deletes = true,
            Action::MoveTo(folder) => {
                moved = true;
                let f = folder.to_lowercase();
                if contains_any(&f, DISPOSAL_FOLDERS) {
                    deletes = true;
                } else if contains_any(&f, LOW_TRAFFIC_FOLDERS) {
                    low_traffic = Some(folder.clone());
                }
            }
            Action::MarkRead => mark_read = true,
            Action::StopProcessing | Action::Other(_) => {}
        }
    }

    let mut keywords: Vec<String> = Vec::new();
    for cond in &rule.conditions {
        let terms = match cond {
            Condition::SubjectContains(t) | Condition::BodyContains(t) | Condition::FromContains(t) => t,
            Condition::Other(_) => continue,
        };
        for term in terms {
            let term = term.to_lowercase();
            for kw in SENSITIVE_KEYWORDS {
                if term.contains(kw) && !keywords.iter().any(|k| k == kw) {
                    keywords.push((*kw).to_string());
                }
            }
        }
    }
    keywords.sort();

    let mut reasons = Vec::new();
    if !external.is_empty() {
        reasons.push(Reason::ExternalForward { targets: external });
    }
    if deletes {
        reasons.push(Reason::Deletes);
    }
    if let Some(folder) = low_traffic {
        reasons.push(Reason::MovedToLowTrafficFolder { folder });
    }
    if mark_read && (moved || deletes) {
        reasons.push(Reason::SilentMove);
    }
    if rule.conditions.is_empty() && !rule.actions.is_empty() {
        reasons.push(Reason::MatchesEverything);
    }
    if !keywords.is_empty() {
        reasons.push(Reason::SensitiveKeywords { keywords });
    }
    if suspicious_name(&rule.name) {
        reasons.push(Reason::SuspiciousName);
    }
    reasons
}

/// Compares the current list to the baseline (`None` at the very first audit) and returns the
/// rules worth reporting, most severe first.
///
/// Only enabled rules are examined. A rule the baseline doesn't hold is `Added`, one that
/// changed is `Modified`, one there at the first audit is `Existing`; a rule that disappeared
/// is not reported, and a rule turned off is not reported either (a reactivated one is
/// `Modified`, since the baseline holds it disabled). The audit never looks at whether
/// Quatrelle could run the rule itself: an unknown action is `Other`, never harmless.
pub fn audit(own_domains: &[String], previous: Option<&[Rule]>, current: &[Rule]) -> Vec<Finding> {
    let old: HashMap<&str, &Rule> = previous.unwrap_or(&[]).iter().map(|r| (r.id.as_str(), r)).collect();

    let mut findings = Vec::new();
    for rule in current {
        if !rule.enabled {
            continue;
        }
        let change = match (previous, old.get(rule.id.as_str())) {
            (None, _) => Change::Existing,
            (Some(_), None) => Change::Added,
            (Some(_), Some(prev)) if **prev == *rule => continue,
            (Some(_), Some(_)) => Change::Modified,
        };

        let reasons = analyse(rule, own_domains);
        if reasons.is_empty() {
            continue;
        }

        let mut severity = reasons.iter().map(severity_of).max().unwrap_or(Severity::Info);
        // Sensitive keywords on top of a risky action: one step up.
        let has_keywords = reasons.iter().any(|r| matches!(r, Reason::SensitiveKeywords { .. }));
        let has_risky_action =
            reasons.iter().any(|r| matches!(r, Reason::ExternalForward { .. } | Reason::Deletes | Reason::MovedToLowTrafficFolder { .. }));
        if has_keywords && has_risky_action {
            severity = Severity::Critical;
        }

        findings.push(Finding { rule_id: rule.id.clone(), rule_name: rule.name.clone(), change, severity, reasons });
    }

    findings.sort_by(|a, b| b.severity.cmp(&a.severity).then_with(|| a.rule_id.cmp(&b.rule_id)));
    findings
}

pub mod signals;

#[cfg(test)]
mod tests;
