// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The Inbox rules over EWS, through the worker: Outlook's own copy of them told, and replaced
//! before a change once the user agreed (issue #214).

use super::*;

/// The account `a1` on the fake server at `url`, online.
fn start_at(url: &str, store: &Store) -> crate::worker::Pool {
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(url.to_string()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret(PASSWORD.into())) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    pool
}

fn turn_off(id: &str) -> Job {
    Job::SetServerRuleEnabled { account: "a1".into(), id: id.into(), enabled: false, ours: Vec::new(), categories: Vec::new() }
}

/// Issue #214: the list of the rules says whether Outlook keeps its own copy of them, so the
/// dialog asks before a change; a change is refused while it's there, and made once the user
/// agreed to the copy being replaced, its own request removing the copy; the list read back
/// says it's gone.
#[test]
fn outlooks_copy_of_the_rules_is_told_and_replaced_with_the_change() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.rules = vec![("R1".into(), "From Ben".into())];
    d.outlook_rules = true;
    let server = serve(d);
    let store = crate::fake::tests_store("ews-outlook-rules-copy");
    let mut pool = start_at(&server.url, &store);

    pool.submit(Job::GetServerRules { account: "a1".into(), ours: Vec::new(), categories: Vec::new() });
    until(&pool, "told the copy is there", |e| matches!(e, Event::OutlookRulesCopy { kept: true, .. }));

    // Not agreed: refused, nothing changed.
    pool.submit(turn_off("R1"));
    let seen = until(&pool, "refused", |e| matches!(e, Event::ServerRules { error: Some(_), .. }));
    let Some(Event::ServerRules { error: Some(why), .. }) = seen.last() else { panic!("{seen:?}") };
    assert!(why.contains("Outlook keeps its own copy"), "{why}");
    assert!(server.data.lock().unwrap().outlook_rules);

    // Agreed: the copy goes with the change, which is made.
    pool.submit(Job::ReplaceOutlookRules { account: "a1".into() });
    pool.submit(turn_off("R1"));
    let seen = until(&pool, "changed", |e| matches!(e, Event::ServerRules { error: None, .. }));
    assert!(seen.iter().any(|e| matches!(e, Event::OutlookRulesCopy { kept: false, .. })), "told it's gone: {seen:?}");
    assert!(!server.data.lock().unwrap().outlook_rules, "the copy removed");
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}
