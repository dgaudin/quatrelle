// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What EWS and Microsoft Graph share of the Inbox rules: they are the same rules of the same
//! server, whose tests ([MS-OXWSRULES] 2.2.4.4, Graph's `messageRulePredicates`) and actions
//! (2.2.4.1, `messageRuleActions`) are each kept once, under other names.

use quatrelle_model::Sensitivity;
use quatrelle_model::organize::{Condition, Rule, RuleAction, RuleOrder, ServerKind};

use crate::{NetError, Result};

/// The tests of a rule, each kept once: the words of two of the same become one list, which
/// the server matches when any of it does (`Rule::server_blockers_for` keeps at home the rules
/// that would then mean something else).
#[derive(Debug, Default)]
pub(super) struct Tests {
    pub senders: Vec<String>,
    pub recipients: Vec<String>,
    pub subjects: Vec<String>,
    pub body: Vec<String>,
    pub subject_or_body: Vec<String>,
    pub headers: Vec<String>,
    pub categories: Vec<String>,
    pub attachments: bool,
    pub importance: Option<i8>,
    pub sensitivity: Option<Sensitivity>,
    /// From, to, in kilobytes (2.2.4.3).
    pub size: Option<(Option<u32>, Option<u32>)>,
    /// After, before, in Unix seconds.
    pub received: Option<(Option<i64>, Option<i64>)>,
    pub meeting: bool,
    pub only_to_me: bool,
    pub to_me: bool,
    pub cc_me: bool,
    pub to_or_cc_me: bool,
    pub not_to_me: bool,
}

impl Tests {
    pub fn of(tests: &[Condition]) -> Tests {
        let mut out = Tests::default();
        for c in tests {
            match c {
                Condition::From(t) => out.senders.push(t.clone()),
                Condition::To(t) => out.recipients.push(t.clone()),
                Condition::Subject(t) => out.subjects.push(t.clone()),
                Condition::FromAny(v) => out.senders.extend(v.iter().cloned()),
                Condition::ToAny(v) => out.recipients.extend(v.iter().cloned()),
                Condition::SubjectAny(v) => out.subjects.extend(v.iter().cloned()),
                Condition::Body(v) => out.body.extend(v.iter().cloned()),
                Condition::SubjectOrBody(v) => out.subject_or_body.extend(v.iter().cloned()),
                Condition::Header { any, .. } => out.headers.extend(any.iter().cloned()),
                Condition::Category(c) => out.categories.push(c.clone()),
                Condition::HasAttachment => out.attachments = true,
                Condition::Importance(i) => out.importance = Some(i.signum()),
                Condition::Sensitivity(s) => out.sensitivity = Some(*s),
                Condition::Size { min, max } => out.size = Some((*min, *max)),
                Condition::Received { after, before } => out.received = Some((*after, *before)),
                Condition::MeetingRequest => out.meeting = true,
                Condition::OnlyToMe => out.only_to_me = true,
                Condition::ToMe => out.to_me = true,
                Condition::CcMe => out.cc_me = true,
                Condition::ToOrCcMe => out.to_or_cc_me = true,
                Condition::NotToMe => out.not_to_me = true,
                // Exchange knows none of them: the rules with one stay at home.
                Condition::AnyText(_) | Condition::Bulk | Condition::ListId(_) => {}
            }
        }
        out
    }
}

/// Exchange's word for an importance (`ImportanceChoicesType`; Graph's in lower case).
pub(super) fn importance_word(i: i8) -> &'static str {
    match i.signum() {
        1 => "High",
        -1 => "Low",
        _ => "Normal",
    }
}

pub(super) fn importance_said(word: &str) -> Option<i8> {
    [1, 0, -1].into_iter().find(|i| importance_word(*i).eq_ignore_ascii_case(word.trim()))
}

pub(super) fn sensitivity_said(word: &str) -> Option<Sensitivity> {
    Sensitivity::ALL.into_iter().find(|s| s.exchange().eq_ignore_ascii_case(word.trim()))
}

/// A list of words as one test: the single one's own form, where there is one.
pub(super) fn words(mut v: Vec<String>, one: fn(String) -> Condition, any: fn(Vec<String>) -> Condition) -> Option<Condition> {
    match v.len() {
        0 => None,
        1 => v.pop().map(one),
        _ => Some(any(v)),
    }
}

/// Whether `t` can be a person a rule names or sends to: an address.
pub(super) fn is_address(t: &str) -> bool {
    let t = t.trim();
    t.split_once('@').is_some_and(|(user, domain)| !user.is_empty() && !domain.is_empty()) && !t.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// The person a rule sends mail to that can't be written, if any: neither an address nor one of
/// `named`, whom the server's own rule names already. Without that person, the rule would do
/// something else: it isn't sent.
pub(super) fn unreachable(r: &Rule, named: &[String]) -> Option<String> {
    r.recipients().into_iter().find(|t| !is_address(t) && !named.iter().any(|n| n == t.trim()))
}

/// Give the rules a change writes (`wanted`) their places on the server, which has rules of its own
/// among them (`listed`: each rule's id there and its place; `known`: the ids `wanted` are written
/// over). A new rule, or one moved here, comes after the one it follows in `order`; the first, where
/// the first of them is. One only changed stays where it is.
pub(super) fn put_in_place(wanted: &mut [(Rule, Option<String>)], known: &[Option<String>], order: &[RuleOrder], listed: &[(String, u32)]) {
    let there = |id: &str| listed.iter().find(|(i, _)| i == id).map(|(_, place)| *place);
    let first = order.iter().filter_map(|o| there(o.id.as_deref()?)).min().unwrap_or(1);
    let mut last: Option<u32> = None;
    for o in order {
        let id = o.sent.and_then(|i| known.get(i)?.as_deref()).or(o.id.as_deref().filter(|_| o.sent.is_none()));
        let stays = id.and_then(there).filter(|_| !o.moved && o.id.is_some());
        let Some(place) = stays.or_else(|| o.sent.map(|_| last.map_or(first, |l| l.saturating_add(1)))) else { continue };
        if let Some((r, _)) = o.sent.and_then(|i| wanted.get_mut(i)) {
            r.priority = Some(place);
        }
        last = Some(place);
    }
}

/// What is said of a rule with someone it sends to that is no address ([`unreachable`]).
pub(super) fn no_address(rule: &str, who: &str) -> String {
    format!("the rule “{rule}” isn't sent: “{who}” isn't an address it can send to")
}

/// Refuses `r` when any part of it would be lost in what `kind` is sent: without a test, the
/// server would run it on more mail than it reads.
pub(super) fn said_whole(r: &Rule, kind: ServerKind) -> Result<()> {
    if !r.is_whole() || !r.within_bounds() {
        return Err(NetError::No(format!("the rule “{}” has a test that says nothing: it isn't sent, as it would reach other mail", r.name)));
    }
    match r.server_blockers_for(kind).first() {
        Some(why) => Err(NetError::No(format!("the rule “{}” isn't sent: the server can't do all of it ({why})", r.name))),
        None => Ok(()),
    }
}

/// What is said when the server's rule has a part Quatrelle doesn't know: it isn't written over,
/// as that part would be lost.
pub(super) fn not_known_whole(name: &str) -> NetError {
    NetError::No(format!("the rule “{name}” was changed elsewhere, with a part Quatrelle doesn't know: change it there"))
}

/// The people the actions of a rule send to, one kind of sending at a time.
pub(super) fn sent_to(r: &Rule, of: fn(&RuleAction) -> Option<&Vec<String>>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in r.actions.iter().filter_map(of).flatten() {
        if !out.iter().any(|o| o.eq_ignore_ascii_case(t.trim())) {
            out.push(t.trim().to_string());
        }
    }
    out
}

pub(super) fn forwards(a: &RuleAction) -> Option<&Vec<String>> {
    if let RuleAction::Forward(to) = a { Some(to) } else { None }
}

pub(super) fn attaches(a: &RuleAction) -> Option<&Vec<String>> {
    if let RuleAction::ForwardAsAttachment(to) = a { Some(to) } else { None }
}

pub(super) fn redirects(a: &RuleAction) -> Option<&Vec<String>> {
    if let RuleAction::Redirect(to) = a { Some(to) } else { None }
}

/// The folder copies go to, by the id the server knows it by (`id:…`, put there by the worker).
pub(super) fn copy_folder(r: &Rule) -> Option<&str> {
    r.actions.iter().find_map(|a| if let RuleAction::CopyTo(path) = a { path.strip_prefix("id:") } else { None })
}

/// The same parts, whatever their order (the rule editor keeps its own).
pub(super) fn same_parts<T: std::fmt::Debug>(a: &[T], b: &[T]) -> bool {
    let said = |v: &[T]| {
        let mut v: Vec<String> = v.iter().map(|x| format!("{x:?}")).collect();
        v.sort();
        v
    };
    said(a) == said(b)
}

/// The actions of `r` with the folder moved to as the server names it, as a rule read from it
/// has them (`id:…`).
pub(super) fn actions_there(r: &Rule, folder: Option<&str>) -> Vec<RuleAction> {
    r.actions
        .iter()
        .map(|a| match (a, folder) {
            (RuleAction::MoveTo(_) | RuleAction::MoveToRole(_), Some(f)) => RuleAction::MoveTo(format!("id:{f}")),
            (a, _) => a.clone(),
        })
        .collect()
}
