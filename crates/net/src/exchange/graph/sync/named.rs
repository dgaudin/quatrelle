// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Graph: a search by files' names (`attachment:`), what the server found checked against the
//! names of the files ([`NameCheck`]): listed with each page of finds, or asked message by
//! message where the server doesn't give them with a search; a further page read while too few
//! stay.

use quatrelle_model::search::Query as Search;

use super::*;
use crate::exchange::file_names::{Checked, NameCheck, lines, message_name};
use crate::exchange::graph::text_first::FILE_FIELDS;

/// Finds in a page, each with the list of its files.
const PAGE: usize = 50;
/// Messages whose files are asked about between two looks at the time a search takes.
const ASKED_TOGETHER: usize = 20;

/// The folder's finds for a query that asks about files' names (`list`: its listing, as
/// [`super::find_on_server`] asks it): the first `cap` that stay, and the names told.
pub(super) fn find(
    c: &Client,
    st: &mut State,
    store: &Store,
    (account, folder): (&str, &str),
    list: &str,
    query: &WordQuery,
    asked: &Search,
    cap: usize,
) -> Result<(Vec<Value>, Checked)> {
    let mut check = NameCheck::new(asked);
    let mut out: Vec<Value> = Vec::new();
    let mut seen: HashSet<u32> = HashSet::new();
    let plain = format!("{}{list}&$top={PAGE}", c.base);
    let mut next = Some(format!("{plain}&{FILE_FIELDS}"));
    let mut first = true;
    while let Some(url) = next.take().filter(|_| out.len() < cap && check.next_page()) {
        let (items, more) = match c.page(&url) {
            Ok(p) => p,
            // The files aren't listed with a search there: asked of each message. (Not said why
            // in the log: a refusal quotes what was searched.)
            Err(NetError::No(_)) if first => {
                log::info!("graph: a search with the list of files was refused: asked without");
                c.page(&plain)?
            }
            // What the pages before gave stays.
            Err(e) if !first && !e.is_fatal() && !e.is_refused_sign_in() => {
                log::info!("graph: a further page of a search was refused");
                check.page_refused();
                break;
            }
            Err(e) => return Err(e),
        };
        (first, next) = (false, more);
        let mut finds: Vec<(MessageKey, Value)> = Vec::new();
        for m in items {
            let Some(id) = m.get("id").and_then(Value::as_str) else { continue };
            if !query.admits(&flags(&m), m.get("hasAttachments").and_then(Value::as_bool).unwrap_or(false)) {
                continue;
            }
            let uid = st.number(id)?;
            if seen.insert(uid) {
                finds.push((MessageKey { account: account.to_string(), folder: folder.to_string(), validity: VALIDITY, uid }, m));
            }
        }
        check.given(finds.len());
        for batch in finds.chunks(ASKED_TOGETHER) {
            if out.len() >= cap || check.spent() {
                break;
            }
            // One whose source is here isn't asked about: in its folder's list, it's the index's to
            // find.
            let (here, away): (Vec<&(MessageKey, Value)>, Vec<_>) = batch.iter().partition(|(k, _)| store.has_body(k));
            out.extend(here.into_iter().filter(|(k, _)| check.admits_here(store, k)).map(|(_, m)| m.clone()));
            let told = told(c, st.owner(folder), &away)?;
            for ((k, m), names) in away.into_iter().zip(told) {
                if check.admits(k, names) {
                    out.push(m.clone());
                }
            }
        }
    }
    out.truncate(cap);
    Ok((out, check.done(account)))
}

/// The names of the files of each of these finds: in what came with it, else asked (`None`: the
/// server wouldn't say).
fn told(c: &Client, owner: Option<&str>, finds: &[&(MessageKey, Value)]) -> Result<Vec<Option<String>>> {
    let listed = |v: &Value| v.get("attachments").and_then(Value::as_array).map(|l| files_named(l));
    let mut out: Vec<Option<String>> = finds.iter().map(|(_, m)| listed(m)).collect();
    let (places, asks): (Vec<usize>, Vec<(&str, String, Option<Value>)>) = finds
        .iter()
        .zip(&out)
        .enumerate()
        .filter(|(_, (_, names))| names.is_none())
        .filter_map(|(at, ((_, m), _))| {
            let id = m.get("id").and_then(Value::as_str)?;
            Some((at, ("GET", format!("{}/messages/{}?$select=id&{FILE_FIELDS}", who(owner), seg(id)), None)))
        })
        .unzip();
    if asks.is_empty() {
        return Ok(out);
    }
    for (at, (status, body)) in places.into_iter().zip(c.batch(&asks)?) {
        if let Some(names) = out.get_mut(at)
            && status == 200
        {
            *names = listed(&body);
        }
    }
    Ok(out)
}

/// The names in a list of files, a line each, as the index here names a message's: an attached
/// message by its subject (`….eml`), never a picture its text shows, nor what signs or encrypts
/// it. Read as hostile JSON, and bounded. For the fuzz target too.
#[doc(hidden)]
pub fn files_named(files: &[Value]) -> String {
    let text = |v: &Value, field: &str| v.get(field).and_then(Value::as_str).unwrap_or_default().trim().to_string();
    lines(files.iter().filter_map(|a| {
        let (name, kind) = (text(a, "name"), text(a, "contentType"));
        if text(a, "@odata.type").to_ascii_lowercase().ends_with("itemattachment") {
            return Some(message_name(&name));
        }
        // (`contentId` isn't told: a file of another kind marked inline is still one.)
        let shown = a.get("isInline").and_then(Value::as_bool).unwrap_or(false) && kind.to_ascii_lowercase().starts_with("image/");
        (!shown && !mime::smime::is_smime_part(&kind, &name)).then_some(name)
    }))
}

#[cfg(test)]
mod tests;
