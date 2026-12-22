// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The params a command takes, as its description names them. A command leaves aside what it
//! doesn't know, but the question the user answers shows what an agent sent: a `to` given to
//! Send, or an `occurrence` to a change of the whole series, read as what was about to be done.
//! So a param the command doesn't take is refused before the user is asked
//! ([`crate::Session::agent_may_run`]).

use std::collections::BTreeSet;

use crate::Registry;

/// The params `doc` names: each `"name":` or `"name"?:` of an object at the top (`{…} | {…}`),
/// not those inside another (`{"rights": {"edit": bool}}`), nor what the answer holds (after a
/// `→`), nor an example between parentheses.
fn named(doc: &str) -> Vec<&str> {
    let (mut braces, mut parens) = (0usize, 0usize);
    let mut out = Vec::new();
    let mut rest = doc;
    while let Some(c) = rest.chars().next() {
        rest = rest.get(c.len_utf8()..).unwrap_or_default();
        match c {
            '→' if braces == 0 && parens == 0 => break,
            '{' => braces += 1,
            '}' => braces = braces.saturating_sub(1),
            '(' => parens += 1,
            ')' => parens = parens.saturating_sub(1),
            '"' => {
                let Some((name, tail)) = rest.split_once('"') else { break };
                let typed = tail.strip_prefix('?').unwrap_or(tail).starts_with(':');
                if typed && (braces == 1 || (braces == 0 && parens == 0)) {
                    out.push(name);
                }
                rest = tail;
            }
            _ => {}
        }
    }
    out
}

/// The commands whose params `doc` takes as its own: `… the fields of event.create`,
/// `…account.add's params`, `… as talk.createMeeting`.
fn referred(doc: &str) -> impl Iterator<Item = &str> {
    doc.split('…').skip(1).filter_map(|after| {
        let after = after.trim_start();
        let after = after.strip_prefix("the fields of ").or_else(|| after.strip_prefix("as ")).unwrap_or(after);
        let id = after.split(|c: char| !c.is_ascii_alphanumeric() && c != '.').next().unwrap_or_default();
        id.contains('.').then_some(id)
    })
}

impl Registry {
    /// The params the command `id` takes, in order: those its description names, or has from the
    /// commands it refers to; `keys` for one that acts on the selection, and with a `uid`, whose
    /// copy it means (`account`, `calendar`), which every command is run with
    /// ([`crate::Session::run`]).
    pub fn params_of(&self, id: &str) -> BTreeSet<&'static str> {
        let Some(spec) = self.get(id) else { return BTreeSet::new() };
        let mut out: BTreeSet<&'static str> = named(spec.params).into_iter().collect();
        for other in referred(spec.params).filter_map(|id| self.get(id)) {
            out.extend(named(other.params));
        }
        if spec.on_selection {
            out.insert("keys");
        }
        if out.contains("uid") {
            out.extend(["account", "calendar"]);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_description_names_its_params() {
        let names = |doc: &str| named(doc).into_iter().map(str::to_string).collect::<Vec<_>>();
        assert_eq!(names(r#"{"uid": string, "to"?: "a"|"b" (one of "c": two), "rights"?: {"edit": bool}}"#), ["uid", "to", "c", "rights"]);
        assert_eq!(names(r#"{"path": string} | {"name": string}, "at"?: number (`"as": x`)"#), ["path", "name", "at"]);
        assert_eq!(names(r#"{"name": string} → {"ask": number} (then {"more": 1})"#), ["name"]);
        assert_eq!(names(r#"{"checked"?: bool (the answer is {"check": […]})}"#), ["checked"]);
        assert!(names("{}").is_empty() && names("").is_empty() && names(r#"(nothing) "unclosed"#).is_empty());
        let of = |doc: &str| referred(doc).map(str::to_string).collect::<Vec<_>>();
        assert_eq!(of(r#"{"uid": string, … the fields of event.create to change}"#), ["event.create"]);
        assert_eq!(of(r#"{…account.add's params} or {"account": string, …account.update's params}"#), ["account.add", "account.update"]);
        assert_eq!(of(r#"{"link": string, … as talk.createMeeting}, "end"?: …, and so on…"#), ["talk.createMeeting"]);
    }
}
