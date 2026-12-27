// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The rule watch's other signals, all read from the server (EWS for now): the automatic
//! replies, the delegates, the Inbox's permissions, hidden or new folders, and — behind a flag —
//! the associated `IPM.Rule.*` items. Pure: `net` fills a [`Signals`], the engine runs
//! [`audit_signals`] against the baseline. No message content is kept anywhere: the auto-reply's
//! text only as a hash, and everything else as names and flags.

use serde::{Deserialize, Serialize};

use super::{Change, Severity};

/// Which signal a finding is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SignalKind {
    Oof,
    Delegates,
    Permissions,
    Folders,
    AssociatedRules,
}

impl SignalKind {
    pub fn code(self) -> &'static str {
        match self {
            SignalKind::Oof => "oof",
            SignalKind::Delegates => "delegates",
            SignalKind::Permissions => "permissions",
            SignalKind::Folders => "folders",
            SignalKind::AssociatedRules => "associatedRules",
        }
    }
}

/// A signal that could be read, or why it couldn't.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Maybe<T> {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<T>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl<T> Maybe<T> {
    pub fn ok(v: T) -> Self {
        Self { ok: Some(v), error: None }
    }
    pub fn err(e: impl Into<String>) -> Self {
        Self { ok: None, error: Some(e.into()) }
    }
}

/// The automatic replies, reduced to flags plus a hash of the text (never the text itself).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OofSignal {
    pub enabled: bool,
    /// Replies go to every outside sender, not only known contacts.
    pub outside_all: bool,
    /// An external reply text exists, different from the internal one.
    pub external_reply: bool,
    /// A hash of the reply text, so a change is seen without keeping it.
    pub text_hash: u64,
}

impl OofSignal {
    /// The signal of automatic replies as the server keeps them (the same whoever reads them: the
    /// watch, or Quatrelle's own change read back).
    pub fn of(v: &crate::job::Vacation) -> OofSignal {
        OofSignal {
            enabled: v.enabled,
            // `outside` empty is Exchange's "All": every outside sender gets a reply.
            outside_all: v.outside.is_empty(),
            external_reply: v.external.is_some(),
            text_hash: fnv(&format!("{}\u{1}{}", v.text, v.external.as_deref().unwrap_or_default())),
        }
    }
}

/// FNV-1a: stable across builds, and the account document's schema versions it anyway.
fn fnv(text: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in text.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// One permission on the Inbox: who has it (`Default`, `Anonymous`, or an address) and how much.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermSignal {
    pub folder: String,
    pub user: String,
    pub level: String,
}

/// Someone whose rights on this mailbox the user gave here, once the server listed them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnDelegate {
    pub address: String,
    /// Made a delegate here; else a delegate already, given something on the Inbox here.
    #[serde(default)]
    pub added: bool,
    /// The level given on the Inbox here, as the server names it: more than that is told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inbox: Option<String>,
}

/// Everything the watch read from the server this round, each signal with its own error.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Signals {
    #[serde(default)]
    pub oof: Maybe<OofSignal>,
    #[serde(default)]
    pub delegates: Maybe<Vec<String>>,
    #[serde(default)]
    pub permissions: Maybe<Vec<PermSignal>>,
    #[serde(default)]
    pub hidden_folders: Maybe<Vec<String>>,
    /// Experimental: the `IPM.Rule.*` items associated with the Inbox (MFCMAPI-style hidden
    /// rules), read only when the account's document says so.
    #[serde(default)]
    pub associated_rules: Maybe<Vec<String>>,
}

/// What a signal finding says, as data (the interface translates it), never free text from the
/// server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SignalReason {
    /// Automatic replies on, sent to every outside sender.
    OofToEveryoneOutside,
    /// An external reply text exists, and outside senders get it.
    OofExternalReply,
    /// The automatic replies changed since the accepted baseline.
    OofChanged,
    /// A delegate was added (their address).
    NewDelegate(String),
    /// The Inbox grants `Default` or `Anonymous` something (folder, level).
    OpenPermission {
        folder: String,
        level: String,
    },
    /// A new user was granted something on the Inbox.
    NewPermission {
        folder: String,
        user: String,
        level: String,
    },
    /// A hidden folder (its name).
    HiddenFolder(String),
    /// A folder became hidden since the baseline.
    NewHiddenFolder(String),
    /// An associated rule item (its subject/entry id).
    AssociatedRule(String),
    /// The user made someone a delegate here, or took them off (their address): in the journal
    /// alone, never a finding.
    DelegateMadeHere(String),
    DelegateTakenOffHere(String),
}

/// One signal worth telling the user about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignalFinding {
    pub signal: SignalKind,
    pub change: Change,
    pub severity: Severity,
    pub reason: SignalReason,
}

impl SignalFinding {
    /// A stable fingerprint, so a finding still there at the next audit is notified only once.
    pub fn key(&self) -> String {
        format!("{}|{:?}|{:?}", self.signal.code(), self.change, self.reason)
    }
}

/// How much a finding weighs. `first`: no baseline accepted yet, so what is there was there
/// before the watch — a mailbox's ordinary state (an assistant delegated for years, automatic
/// replies for a leave, the folders the server hides itself) is said without alarm; only an open
/// door is critical whenever it's seen.
fn severity_of(reason: &SignalReason, first: bool) -> Severity {
    match reason {
        // Everyone in the organisation, or anyone not signed in, may read the Inbox.
        SignalReason::OpenPermission { .. } => Severity::Critical,
        SignalReason::NewDelegate(_) if first => Severity::Warning,
        SignalReason::NewDelegate(_) => Severity::Critical,
        SignalReason::NewPermission { .. } | SignalReason::NewHiddenFolder(_) | SignalReason::AssociatedRule(_) => Severity::Warning,
        // Automatic replies going to every outside sender, changed elsewhere since the baseline:
        // a warning (a leave, as often as not, but also where an intruder writes); already on at
        // the first audit, or any other change (turned off), information.
        SignalReason::OofToEveryoneOutside if !first => Severity::Warning,
        SignalReason::OofToEveryoneOutside | SignalReason::OofExternalReply | SignalReason::OofChanged => Severity::Info,
        // A folder already hidden at the first audit: the server hides some of its own.
        SignalReason::HiddenFolder(_) => Severity::Info,
        // The user's own doing.
        SignalReason::DelegateMadeHere(_) | SignalReason::DelegateTakenOffHere(_) => Severity::Info,
    }
}

fn diff<T: PartialEq + Clone>(prev: Option<&[T]>, cur: &[T]) -> (Change, Vec<T>, bool) {
    // (change, new entries, anything removed)
    match prev {
        None => (Change::Existing, cur.to_vec(), false),
        Some(p) => {
            let added: Vec<T> = cur.iter().filter(|c| !p.contains(c)).cloned().collect();
            let removed = p.iter().any(|p| !cur.contains(p));
            if added.is_empty() && !removed && p == cur {
                (Change::Existing, Vec::new(), false) // unchanged: caller skips
            } else {
                (Change::Modified, added, removed)
            }
        }
    }
}

/// Compares the signals to the baseline (`None` at the first audit) and returns what is worth
/// reporting. A signal that couldn't be read produces no finding (its state says unavailable);
/// a signal the baseline didn't have yet reports its dangerous parts as `Existing`.
pub fn audit_signals(prev: Option<&Signals>, cur: &Signals) -> Vec<SignalFinding> {
    let mut out = Vec::new();
    let prev_oof = prev.and_then(|p| p.oof.ok.as_ref());
    let prev_del = prev.and_then(|p| p.delegates.ok.as_ref());
    let prev_perm = prev.and_then(|p| p.permissions.ok.as_ref());
    let prev_hidden = prev.and_then(|p| p.hidden_folders.ok.as_ref());
    let prev_assoc = prev.and_then(|p| p.associated_rules.ok.as_ref());

    if let Some(oof) = &cur.oof.ok {
        let outside = oof.enabled && oof.outside_all;
        // First audit ever (or the baseline couldn't read them): on for every outside sender is
        // said, as information. Once accepted, an unchanged auto-reply is quiet; a change is one
        // finding: a warning when it now goes to every outside sender.
        let said = match (prev, prev_oof) {
            (None, _) => outside.then_some((Change::Existing, SignalReason::OofToEveryoneOutside, true)),
            (Some(_), None) => outside.then_some((Change::Added, SignalReason::OofToEveryoneOutside, true)),
            (Some(_), Some(p)) if p == oof => None,
            (Some(_), Some(_)) if outside => Some((Change::Modified, SignalReason::OofToEveryoneOutside, false)),
            (Some(_), Some(_)) => Some((Change::Modified, SignalReason::OofChanged, false)),
        };
        if let Some((change, reason, first)) = said {
            out.push(SignalFinding { signal: SignalKind::Oof, change, severity: severity_of(&reason, first), reason });
        }
    }

    if let Some(del) = &cur.delegates.ok {
        let (change, added, _removed) = diff(prev_del.map(Vec::as_slice), del.as_slice());
        if change == Change::Modified || prev.is_none() {
            for a in &added {
                let reason = SignalReason::NewDelegate(a.clone());
                out.push(SignalFinding { signal: SignalKind::Delegates, change, severity: severity_of(&reason, prev.is_none()), reason });
            }
        }
    }

    if let Some(perms) = &cur.permissions.ok {
        let (change, added, _removed) = diff(prev_perm.map(Vec::as_slice), perms.as_slice());
        if change == Change::Modified || prev.is_none() {
            for p in &added {
                let reason = if p.user.eq_ignore_ascii_case("default") || p.user.eq_ignore_ascii_case("anonymous") {
                    SignalReason::OpenPermission { folder: p.folder.clone(), level: p.level.clone() }
                } else {
                    SignalReason::NewPermission { folder: p.folder.clone(), user: p.user.clone(), level: p.level.clone() }
                };
                out.push(SignalFinding { signal: SignalKind::Permissions, change, severity: severity_of(&reason, prev.is_none()), reason });
            }
        }
        // Even unchanged, an open Inbox permission is always worth saying (it can predate the
        // watch): reported as Existing at the first audit, then only when it changes.
        if prev.is_none() {
            for p in perms.iter().filter(|p| p.user.eq_ignore_ascii_case("default") || p.user.eq_ignore_ascii_case("anonymous")) {
                let reason = SignalReason::OpenPermission { folder: p.folder.clone(), level: p.level.clone() };
                if !out.iter().any(|f| f.signal == SignalKind::Permissions && f.reason == reason) {
                    out.push(SignalFinding {
                        signal: SignalKind::Permissions,
                        change: Change::Existing,
                        severity: severity_of(&reason, true),
                        reason,
                    });
                }
            }
        }
    }

    if let Some(hidden) = &cur.hidden_folders.ok {
        let (change, added, _removed) = diff(prev_hidden.map(Vec::as_slice), hidden.as_slice());
        if change == Change::Modified || prev.is_none() {
            for name in &added {
                let reason = if prev.is_none() { SignalReason::HiddenFolder(name.clone()) } else { SignalReason::NewHiddenFolder(name.clone()) };
                out.push(SignalFinding { signal: SignalKind::Folders, change, severity: severity_of(&reason, prev.is_none()), reason });
            }
        }
    }

    if let Some(assoc) = &cur.associated_rules.ok {
        let (change, added, _removed) = diff(prev_assoc.map(Vec::as_slice), assoc.as_slice());
        if change == Change::Modified || prev.is_none() {
            for id in &added {
                out.push(SignalFinding {
                    signal: SignalKind::AssociatedRules,
                    change,
                    severity: Severity::Warning,
                    reason: SignalReason::AssociatedRule(id.clone()),
                });
            }
        }
    }

    out.sort_by(|a, b| b.severity.cmp(&a.severity).then_with(|| a.signal.cmp(&b.signal)));
    out
}

/// The per-signal state kept in the account's document (rules keeps its own `state` field).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignalStates {
    #[serde(default)]
    pub oof: super::WatchState,
    #[serde(default)]
    pub delegates: super::WatchState,
    #[serde(default)]
    pub permissions: super::WatchState,
    #[serde(default)]
    pub folders: super::WatchState,
    #[serde(default)]
    pub associated_rules: super::WatchState,
}

impl SignalStates {
    pub fn get(&self, kind: SignalKind) -> super::WatchState {
        match kind {
            SignalKind::Oof => self.oof,
            SignalKind::Delegates => self.delegates,
            SignalKind::Permissions => self.permissions,
            SignalKind::Folders => self.folders,
            SignalKind::AssociatedRules => self.associated_rules,
        }
    }
    pub fn set(&mut self, kind: SignalKind, st: super::WatchState) {
        match kind {
            SignalKind::Oof => self.oof = st,
            SignalKind::Delegates => self.delegates = st,
            SignalKind::Permissions => self.permissions = st,
            SignalKind::Folders => self.folders = st,
            SignalKind::AssociatedRules => self.associated_rules = st,
        }
    }
}

#[cfg(test)]
mod tests;
