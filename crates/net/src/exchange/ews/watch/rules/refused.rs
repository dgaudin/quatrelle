// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Why a server refused an `UpdateInboxRules`: each operation it refused ([MS-OXWSRULES]
//! `RuleOperationErrors`), said with the rule it was about and what the server said of it.

use super::*;

/// The most refused operations said, and the most errors said of each.
const MOST_OPERATIONS: usize = 10;
const MOST_ERRORS: usize = 5;
/// The most characters said of any one value the server gave, and of all the operations.
const LONGEST_VALUE: usize = 200;
const LONGEST_DETAIL: usize = 2000;

/// The code of a refusal that says what was wrong with each operation.
const VALIDATION: &str = "ErrorInboxRulesValidationError";

/// An `UpdateInboxRules` answer checked ([`check_message`]). A validation refusal says too what
/// the server said of each operation it refused: the rule it was about (`names`: each
/// operation's, in the order sent; its place in the request when not known), then each error,
/// its field, code and words as the server gave them. Hostile like any answer: counts and lengths
/// capped, on one line, what is shaped like a secret masked ([`shown`]). Public for the fuzz
/// target.
pub fn rule_update_checked(doc: &El, names: &[String]) -> Result<()> {
    let messages = messages(doc);
    if messages.is_empty() {
        return checked(operation(doc, "UpdateInboxRulesResponse")?, names);
    }
    for m in messages {
        checked(m, names)?;
    }
    Ok(())
}

/// One response message of an `UpdateInboxRules` checked ([`rule_update_checked`]).
fn checked(m: &El, names: &[String]) -> Result<()> {
    match check_message(m) {
        Err(NetError::No(text)) if m.text_of("ResponseCode").map(str::trim) == Some(VALIDATION) => {
            let text = if text.contains(VALIDATION) { text } else { format!("{text} ({VALIDATION})") };
            let detail = operations_refused(m, names);
            Err(NetError::No(if detail.is_empty() { text } else { format!("{text}: {detail}") }))
        }
        r => r,
    }
}

/// What the server said of each operation it refused, one after the other: `"rule": field code
/// (words), …; …`, in the server's words, which no wording of Quatrelle's goes around.
fn operations_refused(m: &El, names: &[String]) -> String {
    let Some(list) = m.find("RuleOperationErrors") else { return String::new() };
    let mut said: Vec<String> = Vec::new();
    for op in list.children("RuleOperationError").take(MOST_OPERATIONS) {
        let index = op.text_of("OperationIndex").and_then(|i| i.trim().parse::<usize>().ok());
        let rule = match index.and_then(|i| names.get(i)).map(|n| value(n)).filter(|n| !n.is_empty()) {
            Some(name) => format!("\"{name}\""),
            None => index.map_or_else(|| "?".to_string(), |i| format!("#{}", i.saturating_add(1))),
        };
        let errors: Vec<String> =
            op.find("ValidationErrors").map(|v| v.children("Error").take(MOST_ERRORS).filter_map(error).collect()).unwrap_or_default();
        said.push(if errors.is_empty() { rule } else { format!("{rule}: {}", errors.join(", ")) });
    }
    let more = list.children("RuleOperationError").count().saturating_sub(MOST_OPERATIONS);
    if more > 0 {
        said.push(format!("+{more}"));
    }
    capped(&said.join("; "), LONGEST_DETAIL)
}

/// One validation error as it's said: `field code (words)`, each part the server gave.
fn error(e: &El) -> Option<String> {
    let part = |n: &str| e.text_of(n).map(value).filter(|v| !v.is_empty());
    let head: Vec<String> = [part("FieldURI"), part("ErrorCode")].into_iter().flatten().collect();
    match (head.is_empty(), part("ErrorMessage")) {
        (true, None) => None,
        (false, None) => Some(head.join(" ")),
        (true, Some(words)) => Some(words),
        (false, Some(words)) => Some(format!("{} ({words})", head.join(" "))),
    }
}

/// A value the server gave, as it's said: on one line, its spaces run together, what is shaped
/// like a secret masked, [`LONGEST_VALUE`] characters at most.
fn value(v: &str) -> String {
    capped(&shown(v).split_whitespace().collect::<Vec<_>>().join(" "), LONGEST_VALUE)
}

/// `s` cut to `most` characters, a cut one ending with an ellipsis.
fn capped(s: &str, most: usize) -> String {
    match s.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", s.get(..at).unwrap_or_default()),
        None => s.to_string(),
    }
}

#[cfg(test)]
mod tests;
