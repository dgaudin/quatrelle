// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Catalog tests: what refuses an answer given in someone else's name, or says why nothing is
//! known of whom a request came for, whichever layer says it. The phrases are read in the code
//! itself, so that a new one can't come to the screen in English.

use super::*;

/// The code whose every phrase may be shown: a command's refusal, or a notice's reason.
const SAYS: [(&str, &str); 4] = [
    ("the model's answering.rs", include_str!("../../../../model/src/job/permissions/answering.rs")),
    ("the network's answering.rs", include_str!("../../../../net/src/exchange/ews_sharing/answering.rs")),
    ("the worker's answering.rs", include_str!("../../../../net/src/worker/changes/permissions/answering.rs")),
    ("the engine's for_someone.rs", include_str!("../../../../engine/src/session/invite/exchange/for_someone.rs")),
];

/// Said in the log alone.
const LOGGED: [&str; 5] = [
    "given, not in their calendar",
    "there already, nothing sent",
    "not as it was shown, nothing sent",
    "in their calendar, then refused",
    "not confirmed",
];

/// The string literals of `source` that are phrases: words apart, from a small letter on (a notice
/// begins with a capital, and `notice_wordings` has it), comments, tests and log lines left out.
fn phrases(source: &str) -> Vec<String> {
    let source = source.replace("\r\n", "\n");
    let code = source.split("\n#[cfg(test)]\nmod tests").next().unwrap_or_default();
    let kept: Vec<&str> = code.lines().filter(|l| !l.trim_start().starts_with("//") && !l.contains("log::")).collect();
    let mut out = Vec::new();
    let text = kept.join("\n");
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '"' {
            continue;
        }
        let mut said = String::new();
        while let Some(c) = chars.next() {
            match c {
                '"' => break,
                '\\' => match chars.next() {
                    // Carried over to the next line.
                    Some('\n') => while chars.next_if(|c| c.is_whitespace()).is_some() {},
                    Some(e) => said.push(e),
                    None => break,
                },
                c => said.push(c),
            }
        }
        if said.contains(' ') && !said.contains('<') && said.starts_with(|c: char| c.is_ascii_lowercase()) {
            out.push(said);
        }
    }
    out
}

/// Every refusal is said in the interface's language: its wording is one the catalogs can have (a
/// value only at its end), and every one of them has it.
#[test]
fn what_refuses_an_answer_in_someones_name_is_translated() {
    let mut wordings = BTreeSet::new();
    let mut logged = BTreeSet::new();
    for (from, source) in SAYS {
        let found = phrases(source);
        assert!(found.len() >= 3, "{from}: {found:?}");
        for said in found {
            if LOGGED.contains(&said.as_str()) {
                logged.insert(said);
                continue;
            }
            let wording = error_wording(&said).unwrap_or_else(|| panic!("{from}: a value in the middle can't be translated: {said:?}"));
            wordings.insert(wording);
        }
    }
    assert_eq!(logged.len(), LOGGED.len(), "not in the code any more: {logged:?}");
    // The code is read as it's written: some known to be there.
    for known in ["their calendar couldn't be looked at: {error}", "the meeting isn't in their calendar", "wait for the server's answer"] {
        assert!(wordings.contains(known), "{known}: {wordings:?}");
    }
    let mut missing = Vec::new();
    for l in Lang::all().skip(1) {
        missing.extend(wordings.iter().filter(|w| l.0.catalog().get(w.as_str()).is_none()).map(|w| format!("{}: {w}", l.code())));
    }
    assert!(missing.is_empty(), "{} untranslated: {:#?}", missing.len(), missing.iter().take(40).collect::<Vec<_>>());
}

/// A refusal that names whom it was received for is said in French, their name and address as they
/// came.
#[test]
fn a_refusal_that_names_someone_keeps_their_name() {
    set_current(Lang::from_code("fr").unwrap_or(Lang::EN));
    let who = "Claire Roy <claire@studio.example>";
    let said = error(&format!("this was received for someone else, and only an answer in their name is given from it: {who}"));
    let unread = error("their calendar couldn't be looked at: the account is offline");
    set_current(Lang::EN);
    assert!(said.contains("quelqu’un d’autre") && said.ends_with(who), "{said}");
    assert_eq!(unread, "impossible de regarder son calendrier : le compte est hors connexion");
}
