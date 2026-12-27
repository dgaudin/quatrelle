// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session: the rule watch — auditing the mail rules the account's server keeps, for signs
//! of a compromised mailbox (a rule that forwards outside and deletes, made over the web).
//!
//! The network layer reads every rule the server lists into [`rulewatch::Rule`]s and sends them
//! with `Event::ServerRules`; here each read is audited against the baseline the user accepted
//! (`security.rules.accept` is the only thing that moves it), the findings go to the account's
//! journal, and a `Warning` or `Critical` one is notified once. The per-account documents are
//! `rulewatch.json` (baseline, state, last list, findings, what was notified) and
//! `rulewatch-journal.json`; no message content, no secret ever lands in them. A read that fails
//! (EWS disabled, server down) sets the state to Unavailable and changes nothing else: an error
//! is never read as « no rules ».

use super::*;
use quatrelle_model::organize::{Rule, rulewatch as rw};

mod delegates;

/// The watch's per-account state in memory (the documents are loaded on first use, like the
/// scam check's).
#[derive(Default)]
pub(crate) struct WatchState {
    docs: HashMap<String, rw::WatchDoc>,
    journals: HashMap<String, rw::Journal>,
    /// When each account's next scheduled read is due (unix seconds); an account not yet in it
    /// is due now.
    due: HashMap<String, i64>,
    /// The accounts whose automatic replies Quatrelle has just changed: the server's answer
    /// moves the baseline (the user's own change is no finding).
    own_vacation: HashSet<String>,
    /// The changes to the accounts' delegates on their way to the server (`delegates.rs`).
    changing: HashMap<String, delegates::Changing>,
    /// Counts the times a document or a journal was taken to be changed ([`Session::watch_revision`]).
    revision: u64,
}

/// How many trusted domains one account may list.
const MAX_TRUSTED_DOMAINS: usize = 50;

impl Session {
    /// The account's rule-watch document, read from `rulewatch.json` the first time.
    pub(crate) fn watch_doc(&mut self, account: &str) -> &mut rw::WatchDoc {
        self.watch.revision = self.watch.revision.wrapping_add(1);
        if !self.watch.docs.contains_key(account) {
            let doc = match self.store.as_ref().map(|s| s.load_account_doc::<rw::WatchDoc>(account, rw::WATCH_DOC)) {
                Some(Ok(doc)) => doc,
                Some(Err(e)) => {
                    log::warn!("{account}: the rule watch's document couldn't be read, starting empty: {e}");
                    rw::WatchDoc::default()
                }
                None => rw::WatchDoc::default(),
            };
            self.watch.docs.insert(account.to_string(), doc);
        }
        self.watch.docs.entry(account.to_string()).or_default()
    }

    /// The account's audit journal, read from `rulewatch-journal.json` the first time.
    pub(crate) fn watch_journal(&mut self, account: &str) -> &mut rw::Journal {
        self.watch.revision = self.watch.revision.wrapping_add(1);
        if !self.watch.journals.contains_key(account) {
            let journal = match self.store.as_ref().map(|s| s.load_account_doc::<rw::Journal>(account, rw::WATCH_JOURNAL)) {
                Some(Ok(j)) => j,
                Some(Err(e)) => {
                    log::warn!("{account}: the rule watch's journal couldn't be read, starting empty: {e}");
                    rw::Journal::default()
                }
                None => rw::Journal::default(),
            };
            self.watch.journals.insert(account.to_string(), journal);
        }
        self.watch.journals.entry(account.to_string()).or_default()
    }

    fn save_watch(&mut self, account: &str) {
        let Some(store) = &self.store else { return };
        if let Some(doc) = self.watch.docs.get(account)
            && let Err(e) = store.save_account_doc(account, rw::WATCH_DOC, doc)
        {
            log::warn!("{account}: the rule watch's document couldn't be kept: {e}");
        }
        if let Some(journal) = self.watch.journals.get(account)
            && let Err(e) = store.save_account_doc(account, rw::WATCH_JOURNAL, journal)
        {
            log::warn!("{account}: the rule watch's journal couldn't be kept: {e}");
        }
    }

    /// Queue the watch's read of one account's rules (`Job::AuditRules`: every answer is an
    /// event, a failure included).
    pub(crate) fn queue_rule_audit(&mut self, account: &str) {
        let ours: Vec<String> = self.rules.iter().filter(|r| r.account.as_deref() == Some(account)).filter_map(|r| r.remote_id.clone()).collect();
        self.jobs.push(quatrelle_model::Job::AuditRules { account: account.to_string(), ours, categories: self.rule_keywords() });
        let associated = self.watch_doc(account).experimental_associated_rules;
        self.jobs.push(quatrelle_model::Job::AuditSignals { account: account.to_string(), associated_rules: associated });
    }

    /// The watch's periodic pass: every account whose read is due is asked again. Called from
    /// `Session::tick`.
    pub(crate) fn watch_tick(&mut self) {
        // Off in the settings: no periodic read (an explicit `security.rules.audit` still works).
        if !self.prefs.watch_server_rules {
            return;
        }
        let now = self.clock.now;
        let mut due: Vec<String> = Vec::new();
        for a in self.accounts.iter().map(|a| a.config.id.clone()) {
            // Only a connected account is read (at the connection, after the sync): one that
            // never signed in has no server to ask.
            let connected = self.account(&a).is_some_and(|x| matches!(x.status, SyncStatus::Online { .. } | SyncStatus::Syncing { .. }));
            if !connected {
                continue;
            }
            match self.watch.due.get(&a) {
                Some(&t) if t > now => {}
                _ => due.push(a),
            }
        }
        for a in due {
            self.queue_rule_audit(&a);
            let interval = self.watch_doc(&a).interval_secs.max(60) as i64;
            self.watch.due.insert(a, now + interval);
        }
    }

    /// Audit one account's rules from a `ServerRules` event: `watch` is every rule the server
    /// listed; `error` means the read failed.
    pub(crate) fn rulewatch_audit(&mut self, account: &str, watch: Vec<rw::Rule>, error: Option<String>) {
        let now = self.clock.now;
        // And those run here that send this account's mail on, as a server's would: there alone
        // on an account whose server keeps no rules (JMAP, POP), whose read is no failure then.
        let mut watch = watch;
        let sends = |r: &&Rule| r.sends() && !(r.server && r.remote_id.is_some()) && r.account.as_deref().is_none_or(|a| a == account);
        let error = error.filter(|_| self.server_kind(account).is_some() || !self.rules.iter().any(|r| sends(&r)));
        if error.is_none() {
            watch.extend(self.rules.iter().filter(sends).map(rw::from_here));
        }
        let trusted = self.watch_doc(account).trusted_domains.clone();
        let own: Vec<String> = match self.account(account) {
            Some(a) => rw::own_domains(&a.config.email, &a.config.username, &trusted),
            None => trusted,
        };
        let mut before: HashSet<String> = HashSet::new();
        let (findings, coverage) = match &error {
            Some(e) => {
                // Unavailable — never « no rules », and the baseline is left alone.
                let doc = self.watch_doc(account);
                doc.state = rw::WatchState::Unavailable;
                doc.last_error = Some(e.clone());
                doc.last_audit = now;
                (Vec::new(), rw::coverage(&watch))
            }
            None => {
                let doc = self.watch_doc(account);
                // What the last audit found already: journaled then, not again at every read.
                before = doc.findings.iter().map(rw::Finding::key).collect();
                doc.last_rules = watch.clone();
                doc.last_audit = now;
                doc.last_error = None;
                let cov = rw::coverage(&watch);
                doc.state = match cov {
                    rw::Coverage::Complete => rw::WatchState::Complete,
                    rw::Coverage::Partial => rw::WatchState::Partial,
                };
                let baseline = doc.baseline.clone();
                let findings = rw::audit(&own, baseline.as_deref(), &watch);
                doc.findings = findings.clone();
                (findings, cov)
            }
        };
        for f in findings.iter().filter(|f| !before.contains(&f.key())) {
            let journal = self.watch_journal(account);
            journal.entries.push(rw::JournalEntry {
                at: now,
                rule_id: f.rule_id.clone(),
                rule_name: f.rule_name.clone(),
                change: f.change,
                severity: f.severity,
                reasons: f.reasons.clone(),
                coverage,
                signal: None,
                signal_reason: None,
            });
            if journal.entries.len() > rw::MAX_JOURNAL_ENTRIES {
                let drop = journal.entries.len() - rw::MAX_JOURNAL_ENTRIES;
                journal.entries.drain(..drop);
            }
            if f.severity >= rw::Severity::Warning {
                let key = f.key();
                let fresh = {
                    let doc = self.watch_doc(account);
                    if doc.notified.contains(&key) {
                        false
                    } else {
                        doc.notified.push(key);
                        if doc.notified.len() > rw::MAX_NOTIFIED {
                            let drop = doc.notified.len() - rw::MAX_NOTIFIED;
                            doc.notified.drain(..drop);
                        }
                        true
                    }
                };
                if fresh {
                    match f.severity {
                        rw::Severity::Critical => {
                            self.notice_with(
                                "A rule on this account looks like an intruder's — it forwards mail outside or deletes it: {rule}",
                                &[("rule", f.rule_name.as_str())],
                                true,
                            );
                            self.mark_critical();
                        }
                        _ => self.notice_with("A rule on this account looks suspicious: {rule}", &[("rule", f.rule_name.as_str())], true),
                    }
                }
            }
        }
        self.save_watch(account);
        log::info!("{account}: rule watch: {} findings, state {:?}", findings.len(), self.watch.docs.get(account).map(|d| d.state));
    }

    /// The state one signal reads as: error → Unavailable, value → Complete, neither → NeverRun.
    fn maybe_state<T>(m: &rw::signals::Maybe<T>) -> rw::WatchState {
        if m.error.is_some() {
            rw::WatchState::Unavailable
        } else if m.ok.is_some() {
            rw::WatchState::Complete
        } else {
            rw::WatchState::NeverRun
        }
    }

    /// Audit the watch's other signals from a `SignalsFetched` event: per-signal states, findings
    /// against the accepted baseline, journal, one notice per finding.
    pub(crate) fn rulewatch_signals_audit(&mut self, account: &str, signals: rw::signals::Signals) {
        use rw::signals::{SignalKind, SignalReason};
        let now = self.clock.now;
        self.own_delegates_seen(account, &signals);
        let findings = {
            let doc = self.watch_doc(account);
            doc.last_signals = Some(signals.clone());
            doc.signal_states.oof = Self::maybe_state(&signals.oof);
            doc.signal_states.delegates = Self::maybe_state(&signals.delegates);
            doc.signal_states.permissions = Self::maybe_state(&signals.permissions);
            doc.signal_states.folders = Self::maybe_state(&signals.hidden_folders);
            doc.signal_states.associated_rules = Self::maybe_state(&signals.associated_rules);
            let baseline = doc.baseline_signals.clone();
            let f = rw::signals::audit_signals(baseline.as_ref(), &signals);
            let f = self.not_own(account, f);
            self.watch_doc(account).signal_findings = f.clone();
            f
        };
        for f in &findings {
            // Information (what an ordinary mailbox has) shows on the audit page only; a warning
            // or worse is journaled and notified once, not at every read.
            if f.severity < rw::Severity::Warning {
                continue;
            }
            let key = f.key();
            let fresh = {
                let doc = self.watch_doc(account);
                if doc.notified.contains(&key) {
                    false
                } else {
                    doc.notified.push(key);
                    if doc.notified.len() > rw::MAX_NOTIFIED {
                        let drop = doc.notified.len() - rw::MAX_NOTIFIED;
                        doc.notified.drain(..drop);
                    }
                    true
                }
            };
            if !fresh {
                continue;
            }
            // Journaled once; said only when it changed since what was accepted, or opens the
            // Inbox to all: a delegate already there at the first audit isn't "added".
            let said = f.change != rw::Change::Existing || f.severity == rw::Severity::Critical;
            let journal = self.watch_journal(account);
            journal.entries.push(rw::JournalEntry {
                at: now,
                rule_id: String::new(),
                rule_name: f.signal.code().to_string(),
                change: f.change,
                severity: f.severity,
                reasons: Vec::new(),
                coverage: rw::Coverage::Complete,
                signal: Some(f.signal),
                signal_reason: Some(f.reason.clone()),
            });
            if journal.entries.len() > rw::MAX_JOURNAL_ENTRIES {
                let drop = journal.entries.len() - rw::MAX_JOURNAL_ENTRIES;
                journal.entries.drain(..drop);
            }
            if !said {
                continue;
            }
            match f.signal {
                SignalKind::Oof => match f.reason {
                    SignalReason::OofToEveryoneOutside => {
                        self.notice_with("Automatic replies on this account now go to every outside sender", &[], true)
                    }
                    _ => self.notice_with("The automatic replies on this account changed", &[], true),
                },
                SignalKind::Delegates => {
                    let who = match &f.reason {
                        SignalReason::NewDelegate(a) => a.as_str(),
                        _ => "",
                    };
                    self.notice_with("A delegate was added on this account: {who}", &[("who", who)], true)
                }
                SignalKind::Permissions => {
                    let (who, level) = match &f.reason {
                        SignalReason::OpenPermission { level, .. } => ("Default", level.as_str()),
                        SignalReason::NewPermission { user, level, .. } => (user.as_str(), level.as_str()),
                        _ => ("", ""),
                    };
                    self.notice_with("This account's Inbox grants access to {who} ({level})", &[("who", who), ("level", level)], true)
                }
                SignalKind::Folders => {
                    let name = match &f.reason {
                        SignalReason::HiddenFolder(n) | SignalReason::NewHiddenFolder(n) => n.as_str(),
                        _ => "",
                    };
                    self.notice_with("A hidden folder was found on this account: {name}", &[("name", name)], true)
                }
                SignalKind::AssociatedRules => {
                    let id = match &f.reason {
                        SignalReason::AssociatedRule(id) => id.as_str(),
                        _ => "",
                    };
                    self.notice_with("A hidden rule item was found in this account's Inbox: {id}", &[("id", id)], true)
                }
            }
            if f.severity == rw::Severity::Critical {
                self.mark_critical();
            }
        }
        self.save_watch(account);
        log::info!("{account}: rule watch signals: {} findings", findings.len());
    }

    /// Quatrelle is changing the account's automatic replies: the server's answer will be the
    /// user's own change.
    pub(crate) fn watch_own_vacation(&mut self, account: &str) {
        self.watch.own_vacation.insert(account.to_string());
    }

    /// The server's automatic replies, read: after Quatrelle's own change (`ok`), they become the
    /// baseline's, and what the watch said of them before goes.
    pub(crate) fn watch_vacation_read(&mut self, account: &str, vacation: Option<&quatrelle_model::job::Vacation>, ok: bool) {
        if !self.watch.own_vacation.remove(account) {
            return;
        }
        let Some(v) = vacation.filter(|_| ok) else { return };
        let oof = rw::signals::OofSignal::of(v);
        let doc = self.watch_doc(account);
        if let Some(base) = doc.baseline_signals.as_mut() {
            base.oof = rw::signals::Maybe::ok(oof.clone());
        }
        if let Some(last) = doc.last_signals.as_mut() {
            last.oof = rw::signals::Maybe::ok(oof);
        }
        doc.signal_findings.retain(|f| f.signal != rw::signals::SignalKind::Oof);
        self.save_watch(account);
    }

    /// `security.rules.accept`: the rules as last read become the baseline (« this is me »).
    pub(crate) fn watch_accept(&mut self, account: &str) -> CmdResult {
        let (last, trusted) = {
            let doc = self.watch_doc(account);
            (doc.last_rules.clone(), doc.trusted_domains.clone())
        };
        let own: Vec<String> = match self.account(account) {
            Some(a) => rw::own_domains(&a.config.email, &a.config.username, &trusted),
            None => trusted,
        };
        let (n_findings, n_signals) = {
            let doc = self.watch_doc(account);
            doc.baseline = Some(last.clone());
            doc.findings = rw::audit(&own, Some(&last), &last);
            let n = doc.findings.len();
            if let Some(signals) = doc.last_signals.clone() {
                doc.baseline_signals = Some(signals.clone());
                doc.signal_findings = rw::signals::audit_signals(Some(&signals), &signals);
            }
            // What was said of the findings accepted goes with them: one that comes back after
            // this (a rule put back, a delegate added again) is said, and journaled, again, once.
            // What is still found against the new baseline stays said.
            doc.notified = doc.findings.iter().map(rw::Finding::key).chain(doc.signal_findings.iter().map(|f| f.key())).collect();
            (n, doc.signal_findings.len())
        };
        // The fraud watch's findings are acknowledged too (the journal keeps them), and what was
        // said of them.
        self.fraud_accepted(account);
        self.save_watch(account);
        Ok(serde_json::json!({ "account": account, "accepted": last.len(), "findings": n_findings, "signalFindings": n_signals }))
    }

    /// `security.rules.trustedDomains`: the account's extra trusted domains (stored in its
    /// rule-watch document).
    pub(crate) fn watch_set_trusted(&mut self, account: &str, domains: Vec<String>) -> CmdResult {
        let mut kept: Vec<String> = Vec::new();
        for d in domains {
            if kept.len() >= MAX_TRUSTED_DOMAINS {
                break;
            }
            if let Some(d) = rw::domain_of(&format!("x@{d}"))
                && !kept.contains(&d)
            {
                kept.push(d);
            }
        }
        let n = kept.len();
        self.watch_doc(account).trusted_domains = kept;
        self.save_watch(account);
        Ok(serde_json::json!({ "account": account, "trustedDomains": n }))
    }

    /// `security.rules.audit`'s answer: the state and findings of the last audit, and a fresh
    /// read queued.
    pub(crate) fn watch_report(&mut self, account: &str) -> CmdResult {
        self.queue_rule_audit(account);
        let doc = self.watch_doc(account);
        Ok(serde_json::json!({
            "account": account,
            "state": serde_json::to_value(doc.state).unwrap_or_default(),
            "lastError": doc.last_error,
            "lastAudit": doc.last_audit,
            "intervalSecs": doc.interval_secs,
            "trustedDomains": doc.trusted_domains,
            "rules": doc.last_rules.len(),
            "findings": doc.findings,
            "signalStates": doc.signal_states,
            "signalFindings": doc.signal_findings,
            "experimentalAssociatedRules": doc.experimental_associated_rules,
        }))
    }

    /// Changes as the watch's documents or journals, or the fraud watch's, may have: the interface
    /// works out its report again only then ([`Session::security_snapshot`]).
    pub fn watch_revision(&self) -> u64 {
        self.watch.revision.wrapping_add(self.fraud_revision())
    }

    /// The watch's state for the interface, read-only: nothing is queued, nothing is written.
    pub fn watch_snapshot(&self, account: &str) -> serde_json::Value {
        match self.watch.docs.get(account) {
            Some(doc) => serde_json::json!({
                "account": account,
                "state": doc.state,
                "lastError": doc.last_error,
                "lastAudit": doc.last_audit,
                "rules": doc.last_rules.len(),
                "findings": doc.findings,
                "signalStates": doc.signal_states,
                "signalFindings": doc.signal_findings,
                "trustedDomains": doc.trusted_domains,
                "experimentalAssociatedRules": doc.experimental_associated_rules,
            }),
            None => serde_json::json!({
                "account": account,
                "state": rw::WatchState::NeverRun,
                "lastError": serde_json::Value::Null,
                "lastAudit": serde_json::Value::Null,
                "rules": 0,
                "findings": [],
                "signalStates": rw::signals::SignalStates::default(),
                "signalFindings": [],
                "trustedDomains": [],
                "experimentalAssociatedRules": false,
            }),
        }
    }

    /// The account's journal for the interface, read-only.
    pub fn watch_journal_snapshot(&self, account: &str) -> serde_json::Value {
        match self.watch.journals.get(account) {
            Some(journal) => serde_json::json!({ "account": account, "entries": journal.entries }),
            None => serde_json::json!({ "account": account, "entries": [] }),
        }
    }

    /// `security.rules.journal`: the account's audit journal.
    pub(crate) fn watch_journal_report(&mut self, account: &str) -> CmdResult {
        let journal = self.watch_journal(account);
        Ok(serde_json::json!({ "account": account, "entries": journal.entries }))
    }

    /// `security.watch.rules`: turn the periodic watch of the server's rules and the other
    /// signals on or off (on by default; the account documents are kept either way).
    pub fn set_watch_server_rules(&mut self, on: Option<bool>) -> CmdResult {
        if let Some(on) = on {
            self.prefs.watch_server_rules = on;
        }
        Ok(serde_json::json!({ "watchServerRules": self.prefs.watch_server_rules }))
    }

    /// `security.rules.associatedRules`: turn the experimental read of the Inbox's associated
    /// `IPM.Rule.*` items on or off for the account.
    pub(crate) fn watch_set_associated(&mut self, account: &str, on: bool) -> CmdResult {
        self.watch_doc(account).experimental_associated_rules = on;
        self.save_watch(account);
        Ok(serde_json::json!({ "account": account, "associatedRules": on }))
    }
}
