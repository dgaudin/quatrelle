// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Mail moved between two mailboxes of one Microsoft 365 account (its own and a shared one, or
//! two shared ones). Graph moves within one mailbox only: asked to move a message into another
//! mailbox's folder, it finds no such folder in the message's. So each one is copied there,
//! checked there, and only then removed where it was.

use super::*;

/// Whether two folders' owners (`None`: the account's own mailbox) are one mailbox.
pub(super) fn one_mailbox(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        _ => false,
    }
}

/// Messages (each its id, with its folder here) moved into `to`, a folder of another mailbox
/// than theirs: each read where it is, filed in `to` as mail received, found there and given its
/// read state back, and only then removed where it was. One whose copy can't be filed, found in
/// `to` or given its read state stays where it was, and only there (the copy filed is taken
/// away again: asked for again, the move would file another), and the change fails. One whose
/// removal fails keeps its copy: one too many, never none.
pub(super) fn move_between(c: &Client, st: &State, moved: &[(String, String)], to: &str) -> Result<()> {
    let dest = st.mailbox(to)?.to_string();
    let there = who(st.owner(to));
    for (id, from) in moved {
        let here = who(st.owner(from));
        let read = c.get_item(&format!("{here}/messages/{}?$select=isRead", seg(id)))?.get("isRead").and_then(Value::as_bool).unwrap_or(true);
        let raw = c.download(id, st.owner(from))?;
        let made = c.import_received(&raw, &dest, st.owner(to))?;
        if let Err(e) = checked(c, &there, &made, &dest, read) {
            if let Err(again) = c.delete_item(&format!("{there}/messages/{}", seg(&made))) {
                log::warn!(
                    "a message's copy filed in another mailbox couldn't be taken away: {}",
                    quatrelle_model::job::refusal_for_log(&again.to_string())
                );
            }
            return Err(e);
        }
        match c.delete_item(&format!("{here}/messages/{}", seg(id))) {
            Ok(_) | Err(NetError::Gone(_)) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// The copy `made` is in the folder `dest` of the mailbox at `there`, read or unread as `read`.
fn checked(c: &Client, there: &str, made: &str, dest: &str, read: bool) -> Result<()> {
    let found = c.get_item(&format!("{there}/messages/{}?$select=parentFolderId,isRead", seg(made)))?;
    if found.get("parentFolderId").and_then(Value::as_str) != Some(dest) {
        return Err(NetError::No("Graph: the message's copy isn't in the folder it was filed in".into()));
    }
    if found.get("isRead").and_then(Value::as_bool) != Some(read) {
        let change = serde_json::to_vec(&json!({"isRead": read})).map_err(|e| NetError::Protocol(e.to_string()))?;
        c.patch_item(&format!("{there}/messages/{}", seg(made)), change)?;
    }
    Ok(())
}
