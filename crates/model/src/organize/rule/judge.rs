// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Whether a rule holds for a message. The answer has three values: yes, no, and not known yet
//! (the text of a message only its headers came of, the account's own address when it has none).
//! What isn't known is never taken for a yes, nor for a no: "except if the text says X" would
//! then act on the very mail it was to leave alone.

use super::{Condition, MAX_RULE_PARTS, MAX_RULE_TEXT, MAX_RULE_VALUES, Rule, RuleAction};
use crate::organize::Category;
use crate::{EmailAddress, FolderRole, MessageKind, Summary, keyword_for};

/// What a message's source says that its summary doesn't.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Source {
    /// The text of the message, in lower case; `None` when it can't be read (encrypted, say).
    body: Option<String>,
    /// Its headers, name and value, decoded, in lower case.
    headers: Vec<(String, String)>,
    kind: MessageKind,
    /// There are more headers than were read: one not found may be among those.
    cut: bool,
    /// Whether it carries files, when that was looked at.
    files: Option<bool>,
}

impl Source {
    pub fn new(body: Option<&str>, headers: &[(String, String)], kind: MessageKind) -> Source {
        Source {
            body: body.map(str::to_lowercase),
            headers: headers.iter().map(|(n, v)| (n.trim().to_lowercase(), v.trim().to_lowercase())).collect(),
            kind,
            cut: false,
            files: None,
        }
    }

    /// The same, of which not all the headers were read (`cut`), and whether it carries `files`.
    pub fn with(self, cut: bool, files: Option<bool>) -> Source {
        Source { cut, files, ..self }
    }
}

/// Whether `address` is `own`, or `own` with a detail after a `+` (RFC 5233).
pub fn same_person(own: &str, address: &str) -> bool {
    let (own, address) = (own.trim(), address.trim());
    let plain = || {
        let (name, domain) = address.rsplit_once('@')?;
        let (name, _) = name.split_once('+').filter(|(n, _)| !n.is_empty())?;
        let (own_name, own_domain) = own.rsplit_once('@')?;
        Some(own_name.eq_ignore_ascii_case(name) && own_domain.eq_ignore_ascii_case(domain))
    };
    !own.is_empty() && (own.eq_ignore_ascii_case(address) || plain().unwrap_or(false))
}

/// A message as a rule looks at it.
#[derive(Clone, Copy, Debug)]
pub struct Seen<'a> {
    pub summary: &'a Summary,
    /// Its source, once it has been read.
    pub source: Option<&'a Source>,
    /// The account's own addresses.
    pub me: &'a [String],
    pub categories: &'a [Category],
    /// The summary was made from the headers alone: whether files came with the message is a guess
    /// there, which is no ground to delete it or send it on.
    pub guessed: bool,
}

impl<'a> Seen<'a> {
    /// A message of which only the summary is known.
    pub fn of(summary: &'a Summary) -> Seen<'a> {
        Seen { summary, source: None, me: &[], categories: &[], guessed: false }
    }

    fn is_me(&self, a: &EmailAddress) -> bool {
        self.me.iter().any(|m| same_person(m, &a.email))
    }

    /// `f`, when the account's own addresses are known.
    fn about_me(&self, f: impl Fn(&Self) -> bool) -> Option<bool> {
        self.me.iter().any(|m| !m.trim().is_empty()).then(|| f(self))
    }
}

/// One of `answers` is a yes; no when all of them are.
fn any(answers: impl Iterator<Item = Option<bool>>) -> Option<bool> {
    let mut known = true;
    for a in answers {
        match a {
            Some(true) => return Some(true),
            Some(false) => {}
            None => known = false,
        }
    }
    known.then_some(false)
}

/// All `answers` are a yes; no as soon as one is.
fn all(answers: impl Iterator<Item = Option<bool>>) -> Option<bool> {
    any(answers.map(|a| a.map(|b| !b))).map(|b| !b)
}

/// Whether `hay` contains `needle`, case aside; an empty needle is found nowhere.
fn has(hay: &str, needle: &str) -> bool {
    let needle = needle.trim();
    !needle.is_empty() && hay.to_lowercase().contains(&needle.to_lowercase())
}

/// The same in a text already in lower case.
fn has_lower(hay: &str, needles: &[String]) -> bool {
    needles.iter().map(|n| n.trim().to_lowercase()).any(|n| !n.is_empty() && hay.contains(&n))
}

fn addr(a: &EmailAddress) -> String {
    format!("{} {}", a.name, a.email)
}

impl Condition {
    /// Whether it holds for a message; `None` when what is known of it can't tell.
    pub fn judge(&self, seen: &Seen) -> Option<bool> {
        let m = seen.summary;
        let to_or_cc = |t: &str| m.to.iter().chain(&m.cc).any(|a| has(&addr(a), t));
        Some(match self {
            Condition::From(t) => has(&addr(&m.from), t),
            Condition::To(t) => to_or_cc(t),
            Condition::Subject(t) => has(&m.subject, t),
            Condition::AnyText(t) => has(&m.subject, t) || has(&addr(&m.from), t) || to_or_cc(t),
            Condition::HasAttachment => match seen.source.and_then(|s| s.files) {
                Some(files) if seen.guessed => files,
                None if seen.guessed => return None,
                _ => m.has_attachments,
            },
            Condition::Bulk => m.bulk,
            Condition::ListId(t) => has(&m.list_id, t),
            Condition::FromAny(any) => any.iter().any(|t| has(&addr(&m.from), t)),
            Condition::ToAny(any) => any.iter().any(|t| to_or_cc(t)),
            Condition::SubjectAny(any) => any.iter().any(|t| has(&m.subject, t)),
            Condition::Body(any) => return seen.source?.body.as_deref().map(|b| has_lower(b, any)),
            Condition::SubjectOrBody(words) => {
                let body = seen.source.and_then(|s| s.body.as_deref()).map(|b| has_lower(b, words));
                return any([Some(words.iter().any(|t| has(&m.subject, t))), body].into_iter());
            }
            Condition::Header { name, any } => {
                let name = name.trim().trim_end_matches(':').to_lowercase();
                let source = seen.source?;
                let headers = &source.headers;
                let found = if name.is_empty() {
                    headers.iter().any(|(n, v)| has_lower(&format!("{n}: {v}"), any))
                } else {
                    headers.iter().any(|(n, v)| *n == name && has_lower(v, any))
                };
                if source.cut && !found {
                    return None;
                }
                found
            }
            Condition::Importance(i) => m.importance.signum() == i.signum(),
            Condition::Sensitivity(s) => m.sensitivity == *s,
            Condition::Category(name) => {
                let name = name.trim();
                let known = seen.categories.iter().find(|c| c.name.trim().eq_ignore_ascii_case(name));
                !name.is_empty() && known.map_or_else(|| m.flags.has(&keyword_for(name)), |c| c.marks(&m.flags))
            }
            Condition::Size { min, max } => {
                if m.size == 0 {
                    return None;
                }
                let size = u64::from(m.size);
                let bytes = |kb: &u32| u64::from(*kb) * 1024;
                (min.is_some() || max.is_some()) && min.as_ref().is_none_or(|k| size >= bytes(k)) && max.as_ref().is_none_or(|k| size <= bytes(k))
            }
            Condition::Received { after, before } => {
                let at = m.received_at();
                if at == 0 {
                    return None;
                }
                (after.is_some() || before.is_some()) && after.is_none_or(|t| at >= t) && before.is_none_or(|t| at <= t)
            }
            Condition::OnlyToMe => return seen.about_me(|s| !m.to.is_empty() && m.to.iter().all(|a| s.is_me(a))),
            Condition::ToMe => return seen.about_me(|s| m.to.iter().any(|a| s.is_me(a))),
            Condition::CcMe => return seen.about_me(|s| m.cc.iter().any(|a| s.is_me(a))),
            Condition::ToOrCcMe => return seen.about_me(|s| m.to.iter().chain(&m.cc).any(|a| s.is_me(a))),
            Condition::NotToMe => return seen.about_me(|s| !m.to.iter().any(|a| s.is_me(a))),
            Condition::MeetingRequest => {
                let kind = if m.kind.is_unknown() { seen.source?.kind } else { m.kind };
                kind == MessageKind::MeetingRequest
            }
        })
    }

    /// Whether the summary alone says that it holds.
    pub fn matches(&self, m: &Summary) -> bool {
        self.judge(&Seen::of(m)) == Some(true)
    }

    /// The words it looks for, for the conditions that look for any one of several.
    pub fn values(&self) -> &[String] {
        match self {
            Condition::FromAny(v) | Condition::ToAny(v) | Condition::SubjectAny(v) | Condition::Body(v) | Condition::SubjectOrBody(v) => v,
            Condition::Header { any, .. } => any,
            _ => &[],
        }
    }

    /// Whether it names nothing to look for: a server would leave it out, and run the rule on all
    /// the mail it was to tell apart.
    pub fn says_nothing(&self) -> bool {
        match self {
            Condition::From(t) | Condition::To(t) | Condition::Subject(t) | Condition::AnyText(t) | Condition::ListId(t) | Condition::Category(t) => {
                t.trim().is_empty()
            }
            Condition::FromAny(_)
            | Condition::ToAny(_)
            | Condition::SubjectAny(_)
            | Condition::Body(_)
            | Condition::SubjectOrBody(_)
            | Condition::Header { .. } => self.values().iter().all(|t| t.trim().is_empty()),
            Condition::Size { min, max } => min.is_none() && max.is_none(),
            Condition::Received { after, before } => after.is_none() && before.is_none(),
            Condition::HasAttachment
            | Condition::Bulk
            | Condition::Importance(_)
            | Condition::Sensitivity(_)
            | Condition::OnlyToMe
            | Condition::ToMe
            | Condition::CcMe
            | Condition::ToOrCcMe
            | Condition::NotToMe
            | Condition::MeetingRequest => false,
        }
    }

    /// Whether it looks for the account's own address.
    pub fn about_me(&self) -> bool {
        matches!(self, Condition::OnlyToMe | Condition::ToMe | Condition::CcMe | Condition::ToOrCcMe | Condition::NotToMe)
    }

    fn within_bounds(&self) -> bool {
        let v = self.values();
        v.len() <= MAX_RULE_VALUES && v.iter().all(|t| t.len() <= MAX_RULE_TEXT)
    }
}

impl Rule {
    /// Whether what it holds is of a size a rule can be: a damaged file, or a server, may say
    /// anything. One that isn't does nothing.
    pub fn within_bounds(&self) -> bool {
        let few = [self.conditions.len(), self.exceptions.len(), self.actions.len()].iter().all(|n| *n <= MAX_RULE_PARTS);
        few && self.conditions.iter().chain(&self.exceptions).all(Condition::within_bounds) && self.actions.iter().all(RuleAction::within_bounds)
    }

    /// Whether it looks at anything and does something: one with neither a condition nor an
    /// exception was never finished, and holds for no mail.
    pub fn is_complete(&self) -> bool {
        (!self.conditions.is_empty() || !self.exceptions.is_empty()) && !self.actions.is_empty() && self.aside.is_none()
    }

    /// Whether it's complete and each of its tests says something: what may go to a server, or be
    /// kept, without reaching more mail than it reads.
    pub fn is_whole(&self) -> bool {
        self.is_complete() && !self.conditions.iter().chain(&self.exceptions).any(Condition::says_nothing)
    }

    /// Whether one of its tests looks for the account's own address.
    pub fn about_me(&self) -> bool {
        self.conditions.iter().chain(&self.exceptions).any(Condition::about_me)
    }

    /// Whether it deletes for good by the person not being, or being alone, among those a message is
    /// for. An address of theirs that isn't known makes it hold for mail that is theirs: only a
    /// server that knows them all may run it.
    pub fn loses_by_absence(&self) -> bool {
        let absent = |c: &Condition| matches!(c, Condition::NotToMe | Condition::OnlyToMe);
        let unless = |c: &Condition| matches!(c, Condition::ToMe | Condition::CcMe | Condition::ToOrCcMe | Condition::OnlyToMe);
        self.actions.contains(&RuleAction::DeleteForGood) && (self.conditions.iter().any(absent) || self.exceptions.iter().any(unless))
    }

    /// Whether what it does can't be taken back, or has to be looked for: it sends, or deletes.
    pub fn is_grave(&self) -> bool {
        let deletes = |a: &RuleAction| matches!(a, RuleAction::Delete | RuleAction::DeleteForGood | RuleAction::MoveToRole(FolderRole::Trash));
        self.sends() || self.actions.iter().any(deletes)
    }

    /// Whether it holds for a message (turned on, for its account, its conditions met and none of
    /// its exceptions); `None` when what is known of the message can't tell.
    pub fn judge(&self, seen: &Seen) -> Option<bool> {
        if !self.enabled || !self.is_complete() || !self.within_bounds() || self.account.as_ref().is_some_and(|a| *a != seen.summary.key.account) {
            return Some(false);
        }
        let seen = &Seen { guessed: seen.guessed && self.is_grave(), ..*seen };
        let conditions = if self.match_all || self.conditions.is_empty() {
            all(self.conditions.iter().map(|c| c.judge(seen)))
        } else {
            any(self.conditions.iter().map(|c| c.judge(seen)))
        };
        let excepted = any(self.exceptions.iter().map(|c| c.judge(seen)));
        all([conditions, excepted.map(|b| !b)].into_iter())
    }

    /// Whether the summary alone says that it holds.
    pub fn matches(&self, m: &Summary) -> bool {
        self.judge(&Seen::of(m)) == Some(true)
    }

    /// The addresses its actions send to, each once.
    pub fn recipients(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for a in self.actions.iter().flat_map(|a| a.recipients()) {
            if !out.iter().any(|o| o.eq_ignore_ascii_case(a)) {
                out.push(a.clone());
            }
        }
        out
    }

    /// Whether it makes messages leave by itself.
    pub fn sends(&self) -> bool {
        self.actions.iter().any(RuleAction::sends)
    }
}

/// The rules that hold for a message, in their order, up to the first that says to stop there.
/// `None` when one can't be told yet: its order counts, so nothing is done before it is. With
/// `settled` nothing more will be known of the message: a rule that can't be told does nothing,
/// and when it says to stop, the rules after it (which it may have been there to keep away)
/// aren't run either.
pub fn rules_for<'r>(rules: impl IntoIterator<Item = &'r Rule>, seen: &Seen, settled: bool) -> Option<Vec<&'r Rule>> {
    let mut out = Vec::new();
    for r in rules {
        match r.judge(seen) {
            Some(true) => out.push(r),
            Some(false) => continue,
            None if settled => {}
            None => return None,
        }
        if r.stop {
            break;
        }
    }
    Some(out)
}

/// The actions of every enabled rule that matches `m`, in rule order.
pub fn actions_for(rules: &[Rule], m: &Summary) -> Vec<RuleAction> {
    rules_for(rules, &Seen::of(m), true).unwrap_or_default().into_iter().flat_map(|r| r.actions.iter().cloned()).collect()
}
