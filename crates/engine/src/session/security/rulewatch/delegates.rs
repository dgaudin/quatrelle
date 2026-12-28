// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The mailbox watch and the delegates the user makes here (`delegates.save`): theirs, so not
//! told as an intruder's, and written in the journal. Only once the server lists them, only that
//! person, only with the right on the Inbox given here: anyone else, the same one with more, or
//! the same one come back after they were taken off, is told as before.

use quatrelle_model::job::{DELEGATES_CHANGED, DelegateChange, DelegateFolder, DelegateLevel, Delegates, DelegatesAnswer, delegate_changes};
use quatrelle_model::organize::rulewatch::signals::{OwnDelegate, PermSignal, SignalFinding, SignalKind, SignalReason, Signals};

use super::*;

/// A change to an account's delegates on its way to the server.
pub(super) struct Changing {
    ask: u64,
    before: Delegates,
    wanted: Delegates,
    /// The server's answer came without the list: the watch's own next read says what was done.
    answered: bool,
}

/// What the watch says of a delegate, or of someone reading the Inbox.
fn about(reason: &SignalReason) -> Option<&str> {
    match reason {
        SignalReason::NewDelegate(who) | SignalReason::NewPermission { user: who, .. } => Some(who),
        _ => None,
    }
}

impl Session {
    /// The user is changing the account's delegates here: the server's answer will be theirs.
    pub(in crate::session) fn watch_own_delegates(&mut self, account: &str, ask: u64, before: &Delegates, wanted: &Delegates) {
        let changing = Changing { ask, before: before.clone(), wanted: wanted.clone(), answered: false };
        self.watch.changing.insert(account.to_string(), changing);
    }

    /// The server's answer to it: what was done of the change is the user's own; not what the
    /// server refused, nor anything when it wrote nothing (someone listed then was made one by
    /// someone else).
    pub(in crate::session) fn watch_delegates_read(&mut self, account: &str, ask: u64, answer: &DelegatesAnswer) {
        let Some(c) = self.watch.changing.get_mut(account).filter(|c| c.ask == ask) else { return };
        if !answer.wrote && answer.error.as_deref() == Some(DELEGATES_CHANGED) {
            self.watch.changing.remove(account);
            return;
        }
        for who in answer.refused.iter().filter_map(|r| r.who.as_ref()) {
            // Left as they were, whatever was asked of them.
            let key = who.key();
            c.wanted.people.retain(|d| d.key() != key);
            c.wanted.people.extend(c.before.get(&key).cloned());
        }
        let Some(read) = &answer.read else {
            c.answered = true;
            return;
        };
        let Some(c) = self.watch.changing.remove(account) else { return };
        self.own_delegates_done(account, &c, |key| read.get(key).map(|d| (d.address.clone(), Some(d.levels.inbox))));
    }

    /// What the watch itself read, before it's audited: a change whose answer came without the
    /// list is looked for in this one; and those made here that are gone since are nobody's any
    /// more.
    pub(super) fn own_delegates_seen(&mut self, account: &str, signals: &Signals) {
        let Some(list) = &signals.delegates.ok else { return };
        if self.watch.changing.get(account).is_some_and(|c| c.answered)
            && let Some(c) = self.watch.changing.remove(account)
        {
            let there = |key: &str| {
                let address = list.iter().find(|a| format!("address:{}", a.to_ascii_lowercase()) == key)?;
                // Their level on the Inbox isn't in this list, but among its permissions: not read,
                // nothing there is taken for given here.
                let entry = signals.permissions.ok.iter().flatten().find(|p| p.user.eq_ignore_ascii_case(address));
                Some((address.clone(), entry.map(|p| DelegateLevel::from_ews(&p.level))))
            };
            self.own_delegates_done(account, &c, there);
        }
        self.watch_doc(account).own_delegates.retain(|o| list.iter().any(|a| a.eq_ignore_ascii_case(&o.address)));
    }

    /// The findings an audit made, without those of the delegates the user made here, or is
    /// making now (the server's list read before its answer came).
    pub(super) fn not_own(&mut self, account: &str, findings: Vec<SignalFinding>) -> Vec<SignalFinding> {
        let mut own = self.watch_doc(account).own_delegates.clone();
        if let Some(c) = self.watch.changing.get(account) {
            for change in delegate_changes(&c.before, &c.wanted) {
                let (who, added) = match change {
                    DelegateChange::Added { who } => (who, true),
                    DelegateChange::Changed { who, .. } => (who, false),
                    _ => continue,
                };
                own.push(OwnDelegate { address: who.address, added, inbox: Some(who.levels.inbox.ews().to_string()) });
            }
        }
        let theirs = |f: &SignalFinding| match &f.reason {
            SignalReason::NewDelegate(who) => own.iter().any(|o| o.added && o.address.eq_ignore_ascii_case(who)),
            SignalReason::NewPermission { user, level, .. } => {
                own.iter().any(|o| o.address.eq_ignore_ascii_case(user) && o.inbox.as_deref() == Some(level.as_str()))
            }
            _ => false,
        };
        findings.into_iter().filter(|f| !theirs(f)).collect()
    }

    /// Of the change `c`, what the server did (`now`: someone it lists, by their key, and their
    /// level on the Inbox) is kept as the user's own, said in the journal, and what was said of
    /// those people goes, so that one of them come back later is told again.
    fn own_delegates_done(&mut self, account: &str, c: &Changing, now: impl Fn(&str) -> Option<(String, Option<DelegateLevel>)>) {
        let at = self.clock.now;
        let mut said: Vec<SignalReason> = Vec::new();
        let doc = self.watch_doc(account);
        for change in delegate_changes(&c.before, &c.wanted) {
            let (who, was, wanted) = match change {
                DelegateChange::Added { who } => (who.clone(), None, Some(who)),
                DelegateChange::Changed { who, was } => (was.clone(), Some(was), Some(who)),
                DelegateChange::Removed { who } => (who.clone(), Some(who), None),
                DelegateChange::Delivery { .. } => continue,
            };
            if who.address.is_empty() {
                continue;
            }
            let there = now(&who.key());
            // Not done (refused, or not yet): nothing of it is the user's.
            if there.is_some() != wanted.is_some() {
                continue;
            }
            let same = |a: &str| a.eq_ignore_ascii_case(&who.address);
            let kept = doc.own_delegates.iter().find(|o| same(&o.address)).cloned();
            let made_here = wanted.is_some() && (was.is_none() || kept.as_ref().is_some_and(|k| k.added));
            let touched = |f: DelegateFolder| was.as_ref().map(|d| d.levels.get(f)) != wanted.as_ref().map(|d| d.levels.get(f));
            let inbox = match (&wanted, &there) {
                (Some(w), Some((_, got))) if touched(DelegateFolder::Inbox) => {
                    (*got == Some(w.levels.inbox) && w.levels.inbox != DelegateLevel::None).then(|| w.levels.inbox.ews().to_string())
                }
                (Some(_), _) => kept.and_then(|k| k.inbox),
                (None, _) => None,
            };
            doc.own_delegates.retain(|o| !same(&o.address));
            if let Some((address, _)) = there {
                if made_here || inbox.is_some() {
                    doc.own_delegates.push(OwnDelegate { address: address.clone(), added: made_here, inbox });
                }
                if was.is_none() {
                    said.push(SignalReason::DelegateMadeHere(address));
                }
            } else {
                // Accepted once, they'd be let back in without a word.
                for signals in [doc.baseline_signals.as_mut(), doc.last_signals.as_mut()].into_iter().flatten() {
                    if let Some(list) = signals.delegates.ok.as_mut() {
                        list.retain(|a| !same(a));
                    }
                    if let Some(list) = signals.permissions.ok.as_mut() {
                        list.retain(|p: &PermSignal| !same(&p.user));
                    }
                }
                said.push(SignalReason::DelegateTakenOffHere(who.address.clone()));
            }
            if was.is_none() || wanted.is_none() {
                doc.signal_findings.retain(|f| about(&f.reason).is_none_or(|a| !same(a)));
                let theirs = |key: &String| {
                    [rw::Change::Existing, rw::Change::Added, rw::Change::Modified].into_iter().any(|change| {
                        let reason = SignalReason::NewDelegate(who.address.clone());
                        *key == SignalFinding { signal: SignalKind::Delegates, change, severity: rw::Severity::Info, reason }.key()
                    })
                };
                doc.notified.retain(|key| !theirs(key));
            }
        }
        if doc.own_delegates.len() > rw::MAX_OWN_DELEGATES {
            let drop = doc.own_delegates.len() - rw::MAX_OWN_DELEGATES;
            doc.own_delegates.drain(..drop);
        }
        for reason in said {
            let journal = self.watch_journal(account);
            journal.entries.push(rw::JournalEntry {
                at,
                rule_id: String::new(),
                rule_name: SignalKind::Delegates.code().to_string(),
                change: rw::Change::Modified,
                severity: rw::Severity::Info,
                reasons: Vec::new(),
                coverage: rw::Coverage::Complete,
                signal: Some(SignalKind::Delegates),
                signal_reason: Some(reason),
            });
            if journal.entries.len() > rw::MAX_JOURNAL_ENTRIES {
                let drop = journal.entries.len() - rw::MAX_JOURNAL_ENTRIES;
                journal.entries.drain(..drop);
            }
        }
        self.save_watch(account);
    }
}
