// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Changes and searches sent to the server.

use super::*;

/// Search folders on the server (issue #4): JMAP's `Email/query`, the messages found brought
/// into their folders' lists and sent a folder at a time; stops when the search is no longer
/// wanted (a newer one, or the search box cleared).
pub(super) async fn search_server(sh: &Rcs, id: &str, folders: &[String], query: String, search: u64) {
    let answer = |keys, error, done| Event::ServerSearched { account: id.to_string(), query: query.clone(), keys, error, done };
    let Some(c) = client(sh, id) else {
        emit(sh, answer(Vec::new(), Some("the account isn't connected".into()), true));
        return;
    };
    let Some(filter) = quatrelle_jmap::search_filter(&query) else {
        emit(sh, answer(Vec::new(), None, true));
        return;
    };
    let store = store(sh);
    let mut st = state(sh, id);
    let (mut any, mut failed) = (false, None);
    for f in folders.iter().take(200) {
        if sh.borrow().search != search {
            break;
        }
        match quatrelle_jmap::find_on_server(&c, &mut st, &store, id, f, &filter, quatrelle_jmap::FOUND_MAX).await {
            Ok((found, new)) => {
                if new > 0 {
                    emit(sh, Event::FolderChanged { account: id.to_string(), folder: f.clone() });
                }
                if !found.is_empty() {
                    any = true;
                    emit(sh, answer(found, None, false));
                }
            }
            Err(e) => failed = Some(e.to_string()),
        }
    }
    put_state(sh, id, st);
    let error = if any { None } else { failed };
    emit(sh, answer(Vec::new(), error, true));
}

/// A change on the server (after the cache has it); then what it touched is shown afresh.
pub(super) async fn remote(sh: &Rcs, id: &str, op: Op) {
    let Some(c) = client(sh, id) else {
        if let Some(a) = sh.borrow_mut().accounts.get_mut(id) {
            a.ops.push(op);
        }
        return;
    };
    // A subject changed (adapted from upstream 8b0e7fa): a checked copy put in the message's
    // place (`quatrelle_jmap::set_subject`); the changes waiting after it, and the window, follow.
    if let Op::SetSubject { key, subject, was } = &op {
        let mut st = state(sh, id);
        let made = quatrelle_jmap::set_subject(&c, &mut st, &store(sh), key, subject).await;
        put_state(sh, id, st);
        match made {
            Ok(Some(r)) => {
                if let Some(a) = sh.borrow_mut().accounts.get_mut(id) {
                    a.ops.iter_mut().for_each(|o| o.rekey(key, &r.to));
                }
                emit(sh, Event::Replaced { from: key.clone(), to: r.to, kept: r.kept });
            }
            // Gone from the server, or the subject it has already: no copy is coming.
            Ok(None) => emit(sh, Event::Replaced { from: key.clone(), to: key.clone(), kept: None }),
            // Not answered (the connection lost, a sign-in asked): first in line again, tried once
            // connected, when the copy it may have put is found; the account said disconnected.
            Err(e) if e.is_retried() => {
                if let Some(a) = sh.borrow_mut().accounts.get_mut(id) {
                    a.ops.insert(0, op.clone());
                }
                if let Some(e) = account_failed(sh, id, e) {
                    log::warn!("{id}: {e}");
                }
                return;
            }
            // Refused: the subject the server has back in the list here; the message as it was.
            Err(e) => {
                let back = Op::SetSubject { key: key.clone(), subject: was.clone(), was: subject.clone() };
                if let Err(e) = store(sh).apply_op(id, &back) {
                    log::warn!("{id}: the subject it had isn't back in the list: {e}");
                }
                emit(sh, Event::OpFailed { account: id.to_string(), op: op.clone(), error: e.to_string() });
            }
        }
        sync_one(sh, id, &key.folder).await;
        return;
    }
    let st = state(sh, id);
    match quatrelle_jmap::apply_remote(&c, &st, &op).await {
        Ok(()) => {
            // The folders it touched, with the server's counts.
            let mut touched: Vec<String> = op.keys().iter().map(|k| k.folder.clone()).collect();
            match &op {
                Op::Move { to, .. } => touched.push(to.clone()),
                Op::EmptyFolder { path } => touched.push(path.clone()),
                Op::CreateFolder { .. } | Op::RenameFolder { .. } | Op::DeleteFolder { .. } => {
                    relist(sh, id).await;
                }
                Op::SetFlag { .. } | Op::SetKeyword { .. } | Op::SetFollowUp { .. } | Op::Expunge { .. } | Op::SetArchiveTag { .. } => {}
                // Made above, with its copy.
                Op::SetSubject { .. } => {}
                // Refused by JMAP: never here.
                Op::MoveToDeletedItems { .. }
                | Op::CreateCalendar { .. }
                | Op::RenameCalendar { .. }
                | Op::DeleteCalendar { .. }
                | Op::CreateCalendarGroup { .. }
                | Op::RenameCalendarGroup { .. }
                | Op::DeleteCalendarGroup { .. }
                | Op::MoveCalendarGroup { .. }
                | Op::MoveCalendarToGroup { .. } => {}
            }
            touched.sort();
            touched.dedup();
            for f in touched {
                sync_one(sh, id, &f).await;
            }
        }
        Err(e) => emit(sh, Event::OpFailed { account: id.to_string(), op, error: e.to_string() }),
    }
}
