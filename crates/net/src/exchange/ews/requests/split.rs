// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An NTLM answer the server refused (issue #372): which of the server's machines gave the
//! challenge and which refused the answer, as each names itself, for the log. A proxy that passes
//! a sign-in's two halves to different machines shows there. What a server sends in those headers
//! is kept short and on one line; nothing of the account (its address, its password) is said.

/// Most characters of a machine's name kept.
const NAME_MAX: usize = 64;

/// The value of the header `name` among `headers`, in any case.
fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

/// `said` kept short and on one line: no control character, [`NAME_MAX`] characters at most;
/// `None` when nothing is left.
fn short(said: &str) -> Option<String> {
    let kept: String = said.chars().filter(|c| !c.is_control()).take(NAME_MAX).collect();
    let kept = kept.trim();
    (!kept.is_empty()).then(|| kept.to_string())
}

/// Which machine sent an answer, where it says: Exchange's `X-FEServer`, else `Server` (a proxy's
/// own name, as often as not).
fn sent_by(headers: &[(String, String)]) -> String {
    header(headers, "X-FEServer")
        .and_then(short)
        .or_else(|| header(headers, "Server").and_then(short))
        .unwrap_or_else(|| "a server that doesn't say".to_string())
}

/// What the log says of an NTLM answer refused after the server's challenge: the machine that
/// sent the challenge (`challenge`, its answer's headers) and the one that refused the answer
/// (`refusal`'s), and whether the request named the mailbox (`X-AnchorMailbox`), which a proxy
/// may route by.
pub(crate) fn refusal_note(challenge: &[(String, String)], refusal: &[(String, String)], anchored: bool) -> String {
    let (from, to) = (sent_by(challenge), sent_by(refusal));
    let same = if from == to { "the same" } else { "another" };
    let anchored = if anchored { "named" } else { "not named" };
    format!("NTLM: the answer to the challenge from {from} was refused by {to} ({same}); the mailbox {anchored} for a proxy to route by")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(said: &[(&str, &str)]) -> Vec<(String, String)> {
        said.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// Issue #372: a refused NTLM answer is logged with the machine that sent the challenge and
    /// the one that refused it (Exchange's `X-FEServer`), so a proxy splitting the two shows;
    /// what a server sends there is kept short and on one line.
    #[test]
    fn a_refused_ntlm_answer_says_which_servers_took_part() {
        let split = refusal_note(&headers(&[("x-feserver", "EX01"), ("Server", "envoy")]), &headers(&[("X-FEServer", "EX02")]), true);
        assert!(split.contains("from EX01 was refused by EX02 (another)"), "{split}");
        assert!(split.contains("the mailbox named"), "{split}");
        let same = refusal_note(&headers(&[("X-FEServer", "EX01")]), &headers(&[("X-FEServer", "EX01")]), false);
        assert!(same.contains("by EX01 (the same)") && same.contains("not named"), "{same}");
        let proxy = refusal_note(&headers(&[("Server", "envoy")]), &headers(&[]), false);
        assert!(proxy.contains("from envoy was refused by a server that doesn't say"), "{proxy}");
        let odd = refusal_note(&headers(&[("X-FEServer", &format!("EX\n01{}", "x".repeat(200)))]), &headers(&[]), false);
        assert!(!odd.contains('\n') && odd.len() < 220, "{odd}");
        // A name of control characters alone says nothing: the next header is read.
        let blank = refusal_note(&headers(&[("X-FEServer", "\r\u{7}"), ("Server", "envoy")]), &headers(&[]), false);
        assert!(blank.contains("from envoy"), "{blank}");
    }
}
