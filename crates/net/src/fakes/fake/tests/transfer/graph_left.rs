// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What an unfinished message leaves in Microsoft 365: nothing, whenever it can be taken away; it
//! is said when it can't; and what the user put among the deleted messages is never taken for it.

use super::deposit::{Rig, kept};
use super::graph_large::{bytes, nothing_left, rig, server, with_files};
use super::*;
use crate::fakes::fake_graph::Put;
use quatrelle_model::job::transfer::{TRANSFER_GRAPH_LEFT, TRANSFER_UNCONFIRMED, TransferState};

/// The copy of a large message, thrown away by the user, then the same message copied again and
/// cut: what that began is taken away, the user's isn't.
#[test]
fn a_copy_thrown_away_is_the_users() {
    // One to a step.
    let raw = with_files("thrown", &[bytes(12_000_000, 1)]);
    let (mut r, data) = rig("thrown", &[raw.clone(), raw]);
    // A slow computer takes more than a step for the first.
    while r.states()[0] == TransferState::Staged {
        r.file();
    }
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

/// A server that answers the search for what was begun with everything there: the user's own, one
/// begun for another message, are left alone.
#[test]
fn a_search_that_answers_too_much_deletes_nothing_else() {
    let (raw, other) = (with_files("loose", &[bytes(4_000_000, 1)]), with_files("other", &[bytes(4_000_000, 2)]));
    let to = Peer::new(Kind::Graph, "a2");
    to.deliver(&Store::memory(), "Deleted Items", &raw, true);
    let mut r = Rig::new("loose", to, &[other, raw]);
    let data = server(&r.to);
    {
        let mut d = data.lock().unwrap();
        // The first one is begun, its answer lost, and never taken away.
        d.filing.search_loose = true;
        d.forbid.push("DELETE /me/messages".into());
        d.files_cut = 1;
    }
    let transfer::Event::Filed { more: true, .. } = r.file() else { panic!("begun") };
    assert_eq!(r.to.held(&r.store, "Deleted Items").len(), 2, "the user's own, and what was begun");
    r.store.update_transfer_lot("a1", 1, |l| l.entries[0].keep("cancelled")).unwrap();
    data.lock().unwrap().forbid.clear();
    until(&r.pool, "online again", |e| matches!(e, Event::Status { account, status: SyncStatus::Online { .. } } if account == "a2"));
    r.file_all();
    assert_eq!(subjects(&r.there()), ["loose"]);
    assert_eq!(r.to.held(&r.store, "Deleted Items").len(), 2, "both are there still");
    r.end();
}

/// A server that made the message and says it can't for now: it is there once, and nothing is
/// left of it elsewhere.
#[test]
fn a_message_made_and_said_not_is_there_once() {
    for raw in [with_files("busy", &[bytes(4_000_000, 1)]), mail("busy", "busy")] {
        let (mut r, data) = rig("made-503", &[raw]);
        data.lock().unwrap().filing.made_503 = 1;
        r.file_all();
        assert!(r.all_filed(), "{:?}", r.states());
        assert!(nothing_left(&r), "left behind");
        assert_eq!(r.there().len(), 1);
        r.end();
    }
}

/// The last try is cut too: what it began goes all the same.
#[test]
fn the_last_try_leaves_nothing_either() {
    let (mut r, data) = rig("last", &[with_files("last", &[bytes(4_000_000, 1)])]);
    data.lock().unwrap().files_cut = 3;
    r.file_all();
    assert_eq!(r.states(), [kept(TRANSFER_UNCONFIRMED)]);
    assert!(nothing_left(&r), "left behind");
    r.end();
}

/// A server that lets nothing be deleted: the original stays, and where to look is said.
#[test]
fn one_that_cant_be_taken_away_is_said() {
    let (mut r, data) = rig("stuck", &[with_files("stuck", &[bytes(4_000_000, 1)]), mail("one", "one")]);
    {
        let mut d = data.lock().unwrap();
        d.forbid.push("DELETE /me/messages".into());
        d.filing.then = Some(Put::Status(400));
    }
    r.file_all();
    assert_eq!(r.states()[0], kept(TRANSFER_GRAPH_LEFT));
    assert_eq!(subjects(&r.there()), ["one"], "the next one goes");
    assert_eq!(r.to.held(&r.store, "Deleted Items").len(), 1, "one, not one at each try");
    r.end();
}
