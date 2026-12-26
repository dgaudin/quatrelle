// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A rule as Sieve statements (RFC 5228), with the extensions it takes: `fileinto`, `copy`
//! (RFC 3894, for a copy and for a redirection that keeps the message), `imap4flags` (RFC 5232),
//! `date` with `relational` (RFC 5260, 5231).

use quatrelle_model::organize::ServerKind;
use quatrelle_model::{Sensitivity, keyword_for};

use super::*;

/// The extensions these rules take, each with what is said when the server hasn't it.
pub(super) fn extensions(rules: &[Rule]) -> Vec<(&'static str, &'static str)> {
    let does = |f: fn(&RuleAction) -> bool| rules.iter().any(|r| r.actions.iter().any(f));
    let looks = |f: fn(&Condition) -> bool| rules.iter().any(|r| r.conditions.iter().chain(&r.exceptions).any(f));
    let mut out = Vec::new();
    if does(|a| matches!(a, RuleAction::MoveTo(_) | RuleAction::CopyTo(_))) {
        out.push(("fileinto", "this server's Sieve can't file mail into folders (no fileinto)"));
    }
    if does(|a| matches!(a, RuleAction::CopyTo(_) | RuleAction::Redirect(_))) {
        out.push(("copy", "this server's Sieve can't copy or redirect mail and keep it (no copy)"));
    }
    if does(|a| matches!(a, RuleAction::MarkRead | RuleAction::Flag | RuleAction::Pin | RuleAction::Categorize(_))) {
        out.push(("imap4flags", "this server's Sieve can't mark mail (no imap4flags)"));
    }
    if looks(|c| matches!(c, Condition::Received { .. })) {
        out.push(("date", "this server's Sieve can't tell dates (no date)"));
        out.push(("relational", "this server's Sieve can't tell dates (no date)"));
    }
    out
}

/// Which way rules are written.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Written {
    /// The marks first: `fileinto` gives the copy it files the flags set before it (RFC 5232 §5),
    /// not those set after.
    Now,
    /// In the rule's own order, as up to version 1.14: to know a script written so.
    Before,
}

/// A rule as Sieve statements: `""` for one that can never match, and for one with any part this
/// server can't do (without that part it would do something else, to other mail).
pub(super) fn rule_script(r: &Rule, categories: &[(String, String)], me: &[String], how: Written) -> String {
    if !r.is_complete() || !r.within_bounds() || !r.server_ready_for(ServerKind::Sieve) {
        return String::new();
    }
    let mut tests: Vec<String> = Vec::new();
    for c in &r.conditions {
        match condition_test(c, me) {
            Some(t) => tests.push(t),
            // It holds for no mail: nor does the rule, unless another one is enough.
            None if r.match_all => return String::new(),
            None => {}
        }
    }
    if tests.is_empty() && !r.conditions.is_empty() {
        return String::new();
    }
    let combined = match tests.len() {
        0 => "true".to_string(),
        1 => tests.remove(0),
        _ if r.match_all => format!("allof({})", tests.join(", ")),
        _ => format!("anyof({})", tests.join(", ")),
    };
    let mut unless = Vec::new();
    for c in &r.exceptions {
        match condition_test(c, me) {
            Some(t) => unless.push(t),
            // It says nothing, or one's own address isn't known: without it, the rule would reach
            // more mail than it reads.
            None => return String::new(),
        }
    }
    let test = match unless.len() {
        0 => combined,
        1 => format!("allof({combined}, not {})", unless.remove(0)),
        _ => format!("allof({combined}, not anyof({}))", unless.join(", ")),
    };
    let mut lines: Vec<String> = r.actions.iter().flat_map(|a| action_lines(a, categories)).collect();
    if how == Written::Now {
        // (A stable sort: the rest in the rule's order.)
        lines.sort_by_key(|l| !l.starts_with("addflag "));
    }
    let mut actions: String = lines.iter().map(|l| format!("    {l}\r\n")).collect();
    if actions.is_empty() {
        return String::new();
    }
    if r.stop {
        actions.push_str("    stop;\r\n");
    }
    format!("if {test} {{\r\n{actions}}}\r\n")
}

/// Strings as a Sieve list, the empty ones left out (`None`: nothing left).
fn list(v: &[String]) -> Option<String> {
    let items: Vec<String> = v.iter().map(|t| t.trim()).filter(|t| !t.is_empty()).map(sieve_str).collect();
    (!items.is_empty()).then(|| format!("[{}]", items.join(", ")))
}

/// `text` in a `:matches` pattern, for itself (RFC 5228 §2.7.1).
fn literal(text: &str) -> String {
    text.chars().flat_map(|c| matches!(c, '*' | '?' | '\\').then_some('\\').into_iter().chain([c])).collect()
}

/// A condition as a Sieve test (`None`: it can't be one, or an empty text matches nothing).
fn condition_test(c: &Condition, me: &[String]) -> Option<String> {
    let text = |t: &str| {
        let t = t.trim();
        (!t.is_empty()).then(|| sieve_str(t))
    };
    // Each of the person's addresses, and the same with a detail after a `+` (RFC 5233).
    let sent_to_me = |fields: &str| {
        let detailed: Vec<String> =
            me.iter().filter_map(|a| a.trim().rsplit_once('@')).map(|(n, d)| format!("{}+*@{}", literal(n), literal(d))).collect();
        let is = format!("address :is {fields} {}", list(me)?);
        Some(list(&detailed).map_or(is.clone(), |d| format!("anyof({is}, address :matches {fields} {d})")))
    };
    Some(match c {
        Condition::From(t) => format!("header :contains \"from\" {}", text(t)?),
        Condition::To(t) => format!("header :contains [\"to\", \"cc\"] {}", text(t)?),
        Condition::Subject(t) => format!("header :contains \"subject\" {}", text(t)?),
        Condition::AnyText(t) => format!("header :contains [\"subject\", \"from\", \"to\", \"cc\"] {}", text(t)?),
        Condition::ListId(t) => format!("header :contains \"list-id\" {}", text(t)?),
        Condition::HasAttachment | Condition::Bulk => return None,
        Condition::Body(_) | Condition::SubjectOrBody(_) | Condition::Category(_) | Condition::OnlyToMe | Condition::MeetingRequest => return None,
        // A list of values, any of which matches (`header :contains "from" ["a", "b"]`).
        Condition::FromAny(v) => format!("header :contains \"from\" {}", list(v)?),
        Condition::ToAny(v) => format!("header :contains [\"to\", \"cc\"] {}", list(v)?),
        Condition::SubjectAny(v) => format!("header :contains \"subject\" {}", list(v)?),
        Condition::Header { name, any } => {
            let name = name.trim().trim_end_matches(':');
            if !quatrelle_model::organize::is_header_name(name) {
                return None;
            }
            format!("header :contains {} {}", sieve_str(name), list(any)?)
        }
        // As Quatrelle reads them (`Importance`, else `X-Priority`).
        Condition::Importance(i) => {
            let marked = |word: &str, numbers: &str| {
                format!(
                    "anyof(header :is \"importance\" \"{word}\", allof(not header :is \"importance\" [\"high\", \"low\", \"normal\"], header :matches \"x-priority\" {numbers}))"
                )
            };
            let (high, low) = (marked("high", "[\"1*\", \"2*\"]"), marked("low", "[\"4*\", \"5*\"]"));
            match i.signum() {
                1 => high,
                -1 => low,
                _ => format!("not anyof({high}, {low})"),
            }
        }
        Condition::Sensitivity(s) => match s.header() {
            Some(word) => format!("header :is \"sensitivity\" {}", sieve_str(word)),
            None => {
                let words: Vec<String> = Sensitivity::ALL.iter().filter_map(|s| s.header()).map(str::to_string).collect();
                format!("not header :is \"sensitivity\" {}", list(&words)?)
            }
        },
        Condition::Size { min, max } => {
            // `:over` and `:under` leave the size itself out (RFC 5228 §5.9).
            let mut tests = Vec::new();
            if let Some(min) = min {
                tests.push(format!("not size :under {}", bytes(*min)));
            }
            if let Some(max) = max {
                tests.push(format!("not size :over {}", bytes(*max)));
            }
            both(tests)?
        }
        Condition::Received { after, before } => {
            // The script runs as the message is received: now.
            let mut tests = Vec::new();
            if let Some(t) = after {
                tests.push(reply::moment_test(*t, true));
            }
            if let Some(t) = before {
                tests.push(reply::moment_test(t.saturating_add(1), false));
            }
            both(tests)?
        }
        Condition::ToMe => sent_to_me("\"to\"")?,
        Condition::CcMe => sent_to_me("\"cc\"")?,
        Condition::ToOrCcMe => sent_to_me("[\"to\", \"cc\"]")?,
        Condition::NotToMe => format!("not {}", sent_to_me("\"to\"")?),
    })
}

/// A size in kilobytes as a Sieve number of bytes, within the 31 bits a server must take
/// (RFC 5228 §2.4.1).
fn bytes(kb: u32) -> u32 {
    kb.saturating_mul(1024).min(i32::MAX as u32)
}

fn both(mut tests: Vec<String>) -> Option<String> {
    match tests.len() {
        0 => None,
        1 => tests.pop(),
        _ => Some(format!("allof({})", tests.join(", "))),
    }
}

/// What an action runs as in Sieve (nothing when only the caller can resolve it: a folder).
fn action_lines(a: &RuleAction, categories: &[(String, String)]) -> Vec<String> {
    let folder = |path: &str| sieve_str(&utf7::decode(path));
    let line = match a {
        RuleAction::MoveTo(path) => format!("fileinto {};", folder(path)),
        RuleAction::CopyTo(path) => format!("fileinto :copy {};", folder(path)),
        // Kept here too, as Outlook's rules do; without `:copy` it would only leave.
        RuleAction::Redirect(to) => {
            return to.iter().filter(|a| !a.trim().is_empty()).map(|a| format!("redirect :copy {};", sieve_str(a.trim()))).collect();
        }
        RuleAction::DeleteForGood => "discard;".into(),
        RuleAction::MoveToRole(_) | RuleAction::Delete => return Vec::new(),
        // Never written: a server files mail in its own mailbox alone, and Sieve sends nothing but
        // the message itself (`rule_script`).
        RuleAction::MoveToAccount { .. }
        | RuleAction::Forward(_)
        | RuleAction::ForwardAsAttachment(_)
        | RuleAction::Reply(_)
        | RuleAction::SetImportance(_)
        | RuleAction::Notify(_) => return Vec::new(),
        RuleAction::MarkRead => "addflag \"\\\\Seen\";".into(),
        RuleAction::Flag => "addflag \"\\\\Flagged\";".into(),
        RuleAction::Pin => format!("addflag {};", sieve_str(PINNED)),
        // A category's keyword is the account's (its default "Work" is `$label2`); one made
        // since is the hash of its name.
        RuleAction::Categorize(name) => {
            let keyword = categories.iter().find(|(n, _)| n == name).map(|(_, k)| k.clone()).unwrap_or_else(|| keyword_for(name));
            format!("addflag {};", sieve_str(&keyword))
        }
    };
    vec![line]
}

#[cfg(test)]
mod tests;
