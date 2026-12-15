// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The fake IMAP server's `SEARCH`: a command's keys, and whether a message meets them.

use super::*;

/// A `SEARCH` command's keys and strings (quotes taken off).
pub(super) fn search_tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut quoted, mut escaped) = (false, false);
    for c in s.chars() {
        match c {
            _ if escaped => {
                cur.push(c);
                escaped = false;
            }
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            ' ' if !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Whether a `SEARCH`'s `UID` keys each have their set: RFC 3501's `sequence-set` holds at least
/// one number, and a real server answers `BAD` to `UID SEARCH DELETED NOT UID ` with none.
pub(super) fn search_well_formed(keys: &[String]) -> bool {
    keys.iter().enumerate().all(|(i, k)| {
        !k.eq_ignore_ascii_case("UID")
            || keys.get(i + 1).is_some_and(|set| !set.is_empty() && set.chars().all(|c| c.is_ascii_digit() || matches!(c, ':' | ',' | '*')))
    })
}

/// What a `SEARCH` key is checked against.
struct SearchCtx<'a> {
    m: &'a Msg,
    /// Its message number, and how many there are (`*` in a number set).
    seq: u32,
    exists: u32,
    raw: String,
    head: String,
    body: String,
    max: u32,
}

impl SearchCtx<'_> {
    fn header(&self, name: &str) -> String {
        self.head.lines().filter(|l| l.starts_with(&format!("{name}:"))).collect::<Vec<_>>().join("\n")
    }
}

/// Whether a message (`seq`, its message number) matches every key (RFC 3501 §6.4.4; strings as
/// substrings, any case; a sequence set is the message numbers').
pub(super) fn search_matches(m: &Msg, seq: u32, keys: &[String], max: u32, exists: u32) -> bool {
    let raw = String::from_utf8_lossy(&m.raw).to_lowercase();
    let (head, body) = match raw.split_once("\r\n\r\n") {
        Some((h, b)) => (h.to_string(), b.to_string()),
        None => (raw.clone(), String::new()),
    };
    let ctx = SearchCtx { m, seq, exists, raw, head, body, max };
    let mut i = 0;
    while i < keys.len() {
        let (ok, used) = search_key(&ctx, keys, i);
        if !ok {
            return false;
        }
        i += used.max(1);
    }
    true
}

/// One key at `i`: whether it holds, and how many tokens it took (`NOT` and `OR` take a key).
fn search_key(ctx: &SearchCtx<'_>, keys: &[String], i: usize) -> (bool, usize) {
    let Some(k) = keys.get(i) else { return (true, 1) };
    let arg = keys.get(i + 1).map(|a| a.to_lowercase()).unwrap_or_default();
    match k.to_ascii_uppercase().as_str() {
        "ALL" => (true, 1),
        "NOT" => {
            let (ok, used) = search_key(ctx, keys, i + 1);
            (!ok, used + 1)
        }
        "OR" => {
            let (one, used_one) = search_key(ctx, keys, i + 1);
            let (two, used_two) = search_key(ctx, keys, i + 1 + used_one);
            (one || two, used_one + used_two + 1)
        }
        "CHARSET" => (true, 2),
        "UNSEEN" => (!ctx.m.flags.iter().any(|f| f == "\\Seen"), 1),
        "SEEN" => (ctx.m.flags.iter().any(|f| f == "\\Seen"), 1),
        "FLAGGED" => (ctx.m.flags.iter().any(|f| f == "\\Flagged"), 1),
        "DELETED" => (ctx.m.flags.iter().any(|f| f == "\\Deleted"), 1),
        "UNFLAGGED" => (!ctx.m.flags.iter().any(|f| f == "\\Flagged"), 1),
        "UID" => (in_set(ctx.m.uid, &arg, ctx.max), 2),
        "TEXT" => (ctx.raw.contains(&arg), 2),
        "BODY" => (ctx.body.contains(&arg), 2),
        "SUBJECT" => (ctx.header("subject").contains(&arg), 2),
        "FROM" => (ctx.header("from").contains(&arg), 2),
        "TO" => (ctx.header("to").contains(&arg), 2),
        "CC" => (ctx.header("cc").contains(&arg), 2),
        // `HEADER field string`: the field holds the string.
        "HEADER" => {
            let value = keys.get(i + 2).map(|a| a.to_lowercase()).unwrap_or_default();
            (ctx.header(&arg).contains(&value), 3)
        }
        "KEYWORD" => (ctx.m.flags.iter().any(|f| f.eq_ignore_ascii_case(&arg)), 2),
        // Received on that day or later, the time of day disregarded (`23-Oct-2024`).
        "SINCE" => {
            let day = crate::imap::parse_internal_date(&format!("{arg} 00:00:00 +0000")).map(|t| t.div_euclid(86_400));
            (day.is_some_and(|d| ctx.m.received.div_euclid(86_400) >= d), 2)
        }
        set if set.starts_with(|c: char| c.is_ascii_digit() || c == '*') => (in_set(ctx.seq, set, ctx.exists), 1),
        _ => (false, 1),
    }
}

pub(super) fn in_set(uid: u32, set: &str, max: u32) -> bool {
    set.split(',').any(|part| {
        let val = |x: &str| if x == "*" { max } else { x.parse().unwrap_or(0) };
        match part.split_once(':') {
            Some((a, b)) => {
                let (a, b) = (val(a), val(b));
                (a.min(b)..=a.max(b)).contains(&uid)
            }
            None => val(part) == uid,
        }
    })
}
