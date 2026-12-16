// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: Nextcloud's Client Push as the worker reports it. Its state is kept for each
//! account the worker runs for, and gone with it; the files said to have changed are counted for
//! each account.

use quatrelle_model::pim::talk::PushState;

use super::*;

fn push(s: &mut Session, account: &str, state: PushState) {
    s.apply(event(talk::Event::Push { account: account.into(), state }));
}

#[test]
fn talk_push_state_follows_the_worker_per_account() {
    let mut s = started("talk-push-1");
    assert_eq!(s.talk_push("sample"), None, "nothing said yet");
    push(&mut s, "sample", PushState::Connected);
    assert_eq!(s.talk_push("sample"), Some(PushState::Connected));
    push(&mut s, "sample", PushState::Reconnecting);
    assert_eq!(s.talk_push("sample"), Some(PushState::Reconnecting));
    push(&mut s, "sample", PushState::Refused);
    assert_eq!(s.talk_push("sample"), Some(PushState::Refused));
    assert_eq!(s.talk_push("b"), None);
    // An account the worker isn't run for isn't obeyed.
    push(&mut s, "b", PushState::Connected);
    assert_eq!(s.talk_push("b"), None);
    // Talk stops for the account: its state goes.
    push(&mut s, "sample", PushState::Connected);
    nextcloud(&mut s, "sample", false);
    assert_eq!(s.talk_push("sample"), None);
}

#[test]
fn talk_push_state_goes_with_the_account() {
    let mut s = started("talk-push-2");
    let b = s.run("account.add", &json!({"email": "b@example.org", "local": true})).unwrap()["account"].as_str().unwrap().to_string();
    nextcloud(&mut s, &b, true);
    push(&mut s, &b, PushState::Connected);
    assert_eq!(s.talk_push(&b), Some(PushState::Connected));
    s.run("account.remove", &json!({"account": b})).unwrap();
    assert_eq!(s.talk_push(&b), None);
}

#[test]
fn files_changed_counts_per_account() {
    let mut s = started("talk-push-3");
    let b = s.run("account.add", &json!({"email": "b@example.org", "local": true})).unwrap()["account"].as_str().unwrap().to_string();
    nextcloud(&mut s, &b, true);
    assert_eq!((s.cloud_changes("sample"), s.cloud_changes(&b)), (0, 0));
    for _ in 0..2 {
        s.apply(event(talk::Event::FilesChanged { account: "sample".into() }));
    }
    assert_eq!((s.cloud_changes("sample"), s.cloud_changes(&b)), (2, 0));
    // Not obeyed for an account Talk isn't run for.
    s.apply(event(talk::Event::FilesChanged { account: "nobody".into() }));
    assert_eq!(s.cloud_changes("nobody"), 0);
}
