// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! EWS: a search by files' names (`attachment:`), what the server found checked against the names
//! of the files ([`NameCheck`]): asked a batch of messages at a time (`GetItem`'s
//! `item:Attachments`, names and never the files), a further page of finds read while too few
//! stay.

use std::collections::HashSet;

use super::*;
use crate::exchange::file_names::{Checked, lines};

/// The most finds a page asks of a folder.
const PAGE: usize = 200;

/// [`super::search`] of a query that asks about files' names: `page` gives the finds of the
/// folders it's given from a place on. The newest `limit` that stay, and the names told.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn search(
    c: &Client,
    st: &mut State,
    store: &Store,
    account: &str,
    known: &[(String, String)],
    asked: &Search,
    limit: usize,
    page: &mut dyn FnMut(&mut State, &[(String, String)], usize) -> Result<Answer<Summary>>,
) -> Result<(Vec<Summary>, Checked)> {
    let mut check = NameCheck::new(asked);
    let mut out: Vec<Summary> = Vec::new();
    let mut seen: HashSet<u32> = HashSet::new();
    let mut left = known.to_vec();
    let mut offset = 0;
    while out.len() < limit && !left.is_empty() && check.next_page() {
        let Some((mut finds, full)) = given(page(st, &left, offset), offset)? else {
            check.page_refused();
            break;
        };
        offset = offset.saturating_add(limit);
        left = full.iter().filter_map(|n| left.get(*n).cloned()).collect();
        // A server that gives the same page again has no more.
        finds.retain(|m| seen.insert(m.key.uid));
        if finds.is_empty() {
            break;
        }
        let keys: Vec<MessageKey> = finds.iter().map(|m| m.key.clone()).collect();
        let stay = checked(c, st, store, &mut check, &keys, limit - out.len())?;
        out.extend(finds.into_iter().filter(|m| stay.contains(&m.key.uid)));
    }
    out.sort_by_key(|m| std::cmp::Reverse(m.received));
    out.truncate(limit);
    Ok((out, check.done(account)))
}

/// One folder's finds for a query that asks about files' names ([`super::find_on_server`]): the
/// ids of the newest `cap` that stay, and the names told.
#[allow(clippy::too_many_arguments)]
pub(super) fn find(
    c: &Client,
    st: &mut State,
    store: &Store,
    (account, path): (&str, &str),
    folder: &str,
    query: &WordQuery,
    asked: &Search,
    cap: usize,
) -> Result<(Vec<String>, Checked)> {
    let mut check = NameCheck::new(asked);
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<u32> = HashSet::new();
    let mut offset = 0;
    while out.len() < cap && check.next_page() {
        let Some((ids, full)) = given(c.find(folder, query, Page { offset, size: PAGE }), offset)? else {
            check.page_refused();
            break;
        };
        offset = offset.saturating_add(PAGE);
        let mut finds: Vec<(String, MessageKey)> = Vec::new();
        for id in ids {
            let uid = st.number(&id)?;
            if seen.insert(uid) {
                finds.push((id, MessageKey { account: account.to_string(), folder: path.to_string(), validity: VALIDITY, uid }));
            }
        }
        let keys: Vec<MessageKey> = finds.iter().map(|(_, k)| k.clone()).collect();
        let stay = checked(c, st, store, &mut check, &keys, cap - out.len())?;
        out.extend(finds.into_iter().filter(|(_, k)| stay.contains(&k.uid)).map(|(id, _)| id));
        // (A page of nothing new isn't the last one when the marks alone let its finds go.)
        if full.is_empty() {
            break;
        }
    }
    Ok((out, check.done(account)))
}

/// What a page gave, and the folders with more; `None` for a further one that's refused: what the
/// pages before gave stays. (Not said why in the log: a refusal may quote what was searched.)
#[allow(clippy::type_complexity)]
fn given<T>(answer: Result<Answer<T>>, offset: usize) -> Result<Option<(Vec<T>, Vec<usize>)>> {
    let answer = answer.and_then(|mut a| {
        let full = std::mem::take(&mut a.full);
        a.into_result().map(|found| (found, full))
    });
    match answer {
        Err(e) if offset > 0 && !e.is_fatal() && !e.is_refused_sign_in() => {
            log::info!("ews: a further page of a search was refused");
            Ok(None)
        }
        other => other.map(Some),
    }
}

/// Of a page's finds (the newest first), the numbers of those that stay by their files' names,
/// `room` of them at most. One whose source is here isn't asked about: in its folder's list, it's
/// the index's to find ([`NameCheck::admits_here`]).
fn checked(c: &Client, st: &State, store: &Store, check: &mut NameCheck<'_>, keys: &[MessageKey], room: usize) -> Result<HashSet<u32>> {
    let mut stay = HashSet::new();
    check.given(keys.len());
    for batch in keys.chunks(BATCH) {
        if stay.len() >= room || check.spent() {
            break;
        }
        let mut away: Vec<(&MessageKey, String)> = Vec::new();
        for k in batch {
            if store.has_body(k) {
                if check.admits_here(store, k) {
                    stay.insert(k.uid);
                }
            } else if let Some(id) = st.id(k.uid) {
                away.push((k, id));
            }
        }
        if away.is_empty() {
            continue;
        }
        let ids: Vec<&str> = away.iter().map(|(_, id)| id.as_str()).collect();
        let told = match c.file_names(&ids) {
            Ok(t) => t,
            Err(e) if e.is_fatal() || e.is_refused_sign_in() => return Err(e),
            Err(e) => {
                log::info!("ews: the names of the files found weren't told: {e}");
                Vec::new()
            }
        };
        let mut told = told.into_iter();
        for (k, _) in away {
            if check.admits(k, told.next().flatten()) {
                stay.insert(k.uid);
            }
        }
    }
    Ok(stay)
}

impl Client {
    /// The names of the files of each of these messages, a line each, in the order asked
    /// (`None`: the server wouldn't say for that one).
    fn file_names(&self, ids: &[&str]) -> Result<Vec<Option<String>>> {
        let list: String = ids.iter().map(|id| format!("<t:ItemId Id=\"{}\"/>", esc(id))).collect();
        let doc = self.call(&format!(
            "<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties><t:FieldURI FieldURI=\"item:Attachments\"/>\
             </t:AdditionalProperties></m:ItemShape><m:ItemIds>{list}</m:ItemIds></m:GetItem>"
        ))?;
        let answers = messages(&doc);
        if answers.len() != ids.len() {
            return Err(NetError::No(format!("{} answers for {} messages", answers.len(), ids.len())));
        }
        Ok(answers.into_iter().map(|m| check_message(m).ok().and(m.find("Items")?.kids.first()).map(files_named)).collect())
    }
}

/// The names of an item's files, a line each, as the index here names a message's: an attached
/// message by its subject (`….eml`), never a picture its text shows, nor what signs or encrypts
/// it. Read as hostile XML, and bounded. For the fuzz target too.
#[doc(hidden)]
pub fn files_named(it: &El) -> String {
    let kids = it.child("Attachments").map(|l| l.kids.as_slice()).unwrap_or_default();
    lines(kids.iter().filter_map(|a| {
        let name = a.text_of("Name").unwrap_or_default().trim();
        if a.name == "ItemAttachment" {
            return Some(crate::exchange::file_names::message_name(name));
        }
        let shown = a.text_of("IsInline").is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
            && a.text_of("ContentId").is_some_and(|c| !c.trim().is_empty());
        let sealed = mime::smime::is_smime_part(a.text_of("ContentType").unwrap_or_default(), name);
        (!shown && !sealed).then(|| name.to_string())
    }))
}

#[cfg(test)]
mod tests;
