// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! EWS: messages copied by the server (`CopyItem`), and into another mailbox, where it won't
//! copy them itself, by a checked copy ([`between::copy_across`]). Asked once: an answer lost on
//! the way is said ([`NetError::Unconfirmed`]), never asked again blind.

use super::*;

/// Copy the items `copying` (each its id and its folder's id) into the folder `dest`: which were
/// seen to (copied, or gone from the server), and why the others weren't.
pub(super) fn copy_items(c: &Client, copying: &[(String, String)], dest: &str) -> (Vec<bool>, Result<()>) {
    let mut done = vec![false; copying.len()];
    let wanted: Vec<String> = copying.iter().map(|(id, _)| id.clone()).collect();
    // On a connection of its own: one the server closed meanwhile isn't an answer lost.
    *c.conn.borrow_mut() = None;
    c.once.set(true);
    let answer = c.call(&format!(
        "<m:CopyItem><m:ToFolderId>{}</m:ToFolderId><m:ItemIds>{}</m:ItemIds></m:CopyItem>",
        folder_ref(Some(dest)),
        item_ids(&wanted)
    ));
    c.once.set(false);
    let doc = match answer {
        Ok(doc) => doc,
        Err(e) if c.lost.get() => return (done, Err(NetError::Unconfirmed(e.to_string()))),
        Err(e) => return (done, Err(e)),
    };
    let answers = messages(&doc);
    if answers.len() != copying.len() {
        // Which ones it copied can't be told.
        let refused = answers.iter().try_for_each(|m| check_message(m));
        return (done, refused.and(Err(NetError::Unconfirmed("the server answered for other messages than those copied".into()))));
    }
    let mut refused = Ok(());
    for ((d, m), (id, from)) in done.iter_mut().zip(&answers).zip(copying) {
        let r = if between::crosses(m) {
            between::copy_across(c, id, from, dest).map(drop)
        } else if between::gone(m) {
            Ok(())
        } else {
            check_message(m)
        };
        match r {
            Ok(()) => *d = true,
            Err(e) => {
                let stops = e.is_fatal() || e.is_refused_sign_in();
                refused = Err(e);
                if stops {
                    break;
                }
            }
        }
    }
    (done, refused)
}
