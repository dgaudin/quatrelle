// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Graph: where messages are now, by the ids they keep wherever they're moved. What is asked here
//! decides what is deleted for good, so only an answer about the message itself counts: a server
//! that is busy, or says something else, leaves nothing known.

use super::*;

/// Past this many messages of one folder, its list is read first: a page says it of a thousand,
/// a batch of four.
const MANY: usize = 100;

/// Where each of these messages of one mailbox (`owner`: another one opened in the account) is
/// now: its folder's id, `None` for one Graph says it no longer has. `folder`: the one they were
/// listed in. An error when Graph doesn't say it of one of them: nothing is known then.
pub(crate) fn whereabouts(c: &Client, folder: &str, ids: &[String], owner: Option<&str>) -> Result<Vec<(String, Option<String>)>> {
    let me = who(owner);
    let still = if ids.len() > MANY && !folder.is_empty() { listed(c, &me, folder, ids)? } else { HashSet::new() };
    let (here, rest): (Vec<String>, Vec<String>) = ids.iter().cloned().partition(|id| still.contains(id));
    let reqs: Vec<(&str, String, Option<Value>)> =
        rest.iter().map(|id| ("GET", format!("{me}/messages/{}?$select=id,parentFolderId", seg(id)), None)).collect();
    let mut out: Vec<(String, Option<String>)> = here.into_iter().map(|id| (id, Some(folder.to_string()))).collect();
    for (id, (status, body)) in rest.into_iter().zip(c.batch(&reqs)?) {
        match body.get("parentFolderId").and_then(Value::as_str) {
            Some(at) if status == 200 => out.push((id, Some(at.to_string()))),
            _ if not_there(status, &body) => out.push((id, None)),
            _ => return Err(untold(status, &body)),
        }
    }
    Ok(out)
}

/// Of these messages, those the folder's list says it has. The pages read cost less than asking
/// for each message; what they don't say is asked, as is all of it when the list is refused (the
/// folder gone, say).
fn listed(c: &Client, me: &str, folder: &str, ids: &[String]) -> Result<HashSet<String>> {
    let wanted: HashSet<&str> = ids.iter().map(String::as_str).collect();
    let mut found = HashSet::new();
    let mut next = Some(format!("{}{me}/mailFolders/{}/messages?$top=1000&$select=id", c.base, seg(folder)));
    for _ in 0..ids.len() / MANY {
        let Some(url) = next.take().filter(|_| found.len() < wanted.len()) else { break };
        let (page, after) = match c.page(&url) {
            Err(NetError::No(_)) => break,
            r => r?,
        };
        found.extend(page.iter().filter_map(|m| m.get("id")?.as_str()).filter(|id| wanted.contains(id)).map(str::to_string));
        next = after;
    }
    Ok(found)
}

/// Whether an answer about a message says the server no longer has it: the message, not its
/// mailbox or its folder.
pub(super) fn not_there(status: u16, body: &Value) -> bool {
    let code = body.pointer("/error/code").and_then(Value::as_str).unwrap_or_default();
    matches!(status, 404 | 410) && (code.eq_ignore_ascii_case("ErrorItemNotFound") || code.eq_ignore_ascii_case("itemNotFound"))
}

/// Why an answer about a message says nothing of it. Busy, or its own trouble, is this message's
/// alone: the connection has nothing to do with it.
pub(super) fn untold(status: u16, body: &Value) -> NetError {
    match status {
        429 | 500..=599 => NetError::Later(format!("HTTP {status}")),
        _ => status_error_of(status, Some(body)).err().unwrap_or_else(|| NetError::Later(jmap::UNSAID.into())),
    }
}
