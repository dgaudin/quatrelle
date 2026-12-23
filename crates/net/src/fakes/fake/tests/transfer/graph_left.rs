// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What an unfinished message leaves in Microsoft 365: what the user put among the deleted
//! messages is never taken for it.

use super::graph_large::{bytes, rig, with_files};
use super::*;
use quatrelle_model::job::transfer::TransferState;

/// The copy of a large message, thrown away by the user, then the same message copied again and
/// cut: what that began is taken away, the user's isn't.
#[test]
fn a_copy_thrown_away_is_the_users() {
    // One to a step.
    let raw = with_files("thrown", &[bytes(12_000_000, 1)]);
    let (mut r, data) = rig("thrown", &[raw.clone(), raw]);
    r.file();
    assert!(matches!(&r.states()[..], [TransferState::Filed { .. }, TransferState::Staged]), "{:?}", r.states());
    let first = {
        let mut d = data.lock().unwrap();
        let deleted = d.folders.iter().find(|f| f.name == "Deleted Items").unwrap().id.clone();
        d.files_cut = 1;
        d.messages[0].folder = deleted;
        d.messages[0].id.clone()
    };
    r.file_all();
    assert!(r.all_filed(), "{:?}", r.states());
    assert_eq!((r.there().len(), r.to.held(&r.store, "Deleted Items").len()), (1, 1));
    assert!(data.lock().unwrap().messages.iter().any(|m| m.id == first), "the user's own was deleted");
    r.end();
}
