// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An OAuth token Graph refuses: renewed from the refresh token, once for each refusal after the
//! server signed in with it; a refused refresh, or a fresh token refused as it signs in, asks to
//! sign in again.

use super::*;

/// The sign-in service of the provider `id`: it answers the token requests in turn, an access
/// token each (`Some`) or the refresh token refused (`None`), and hands back what was asked of it
/// once it has answered them all.
fn token_service(id: &str, answers: &[Option<&str>]) -> std::thread::JoinHandle<Vec<String>> {
    let answers = answers
        .iter()
        .map(|answer| {
            let (status, json) = match answer {
                Some(token) => ("200 OK", format!(r#"{{"access_token":"{token}","expires_in":3600}}"#)),
                None => ("400 Bad Request", r#"{"error":"invalid_grant"}"#.to_string()),
            };
            let mut reply = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nContent-Type: application/json\r\n\r\n", json.len()).into_bytes();
            reply.extend_from_slice(json.as_bytes());
            reply
        })
        .collect();
    let (oauth_base, token_requests) = crate::http::tests::serve(answers);
    let mut p = crate::oauth::tests::local(&format!("{oauth_base}/token"));
    p.id = id.into();
    crate::oauth::TEST_PROVIDERS.lock().unwrap().push(p);
    token_requests
}

/// Account `a1` of the provider `id` on `server`, started with the refresh token `r1`, online.
fn started(id: &str, server: &Server, store: &Store) -> crate::worker::Pool {
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "me@contoso.example".into(),
        graph: Some(server.base.clone()),
        oauth: Some(id.into()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret("r1".into())) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    pool
}

/// Signing in again asked for.
fn asked(e: &Event) -> bool {
    matches!(e, Event::Status { status: SyncStatus::NeedsPassword { .. }, .. })
}

/// An OAuth token Graph refuses (it ran out while the computer slept, say) is renewed from the
/// refresh token and the work done again; only a refused refresh asks to sign in again.
#[test]
fn a_refused_token_is_renewed_once_before_asking_to_sign_in() {
    // t1 at sign-in, t2 on the first renewal, and a refusal of the refresh token on the second.
    let token_requests = token_service("test-graph-renew", &[Some("t1"), Some("t2"), None]);
    // Sources come slowly: the list a sync saves is seen well before the sync ends.
    let mut d = Data { token: Some("t1".into()), source_delay: Duration::from_millis(300), ..Default::default() };
    let inbox = d.folder("Inbox", None, Some("inbox"));
    d.deliver(&inbox, &mail("Before", "m1"), true, "2024-05-06T09:00:00Z");
    let server = serve(d);
    let store = crate::fake::tests_store("graph-renew");
    let mut pool = started("test-graph-renew", &server, &store);

    // The server stops taking t1: the next sync gets t2 and goes on, without asking anything.
    {
        let mut d = server.data.lock().unwrap();
        d.token = Some("t2".into());
        d.deliver(&inbox, &mail("After", "m2"), false, "2024-05-06T10:00:00Z");
    }
    pool.submit(Job::SyncFolder { account: "a1".into(), folder: "INBOX".into() });
    // Waited for until the Inbox's sync with t2 has ended (its `FolderChanged` is said then), not
    // until "After" shows: the list is saved before the sources are asked for, and t2 refused
    // before the sync ended would take the refresh token's refusal meant for the next step.
    let seen = until(&pool, "the Inbox synced with the renewed token", |e| {
        asked(e) || matches!(e, Event::FolderChanged { folder, .. } | Event::FolderSynced { folder, .. } if folder == "INBOX")
    });
    assert!(!seen.iter().any(asked), "asked to sign in again: {seen:?}");
    let has = |s: &str| store.load_folder("a1", "INBOX").is_ok_and(|f| f.messages.iter().any(|m| m.subject == s));
    assert!(has("After"), "never synced with the renewed token");

    // Refused again, and the refresh token is refused too: now it's signing in again.
    server.data.lock().unwrap().token = Some("t3".into());
    pool.submit(Job::SyncFolder { account: "a1".into(), folder: "INBOX".into() });
    until(&pool, "sign in again", asked);
    let seen = token_requests.join().unwrap();
    assert_eq!(seen.len(), 3, "sign-in, then a renewal each time a token was refused: {seen:?}");
    assert!(seen.iter().all(|r| r.contains("grant_type=refresh_token&refresh_token=r1")), "{seen:?}");
    pool.submit(Job::Remove { account: "a1".into() });
    let _ = std::fs::remove_dir_all(store.root());
}

/// A renewed token the server signed in with, refused partway through the sync that came next,
/// is renewed again (the origin's 526d82a3, found by its tests under load). A renewal was cleared
/// only once a folder's sync was done: refused before then (here as the new message is
/// downloaded, its list written), the token the server had just signed in with was taken for a
/// fresh one refused, and the account asked to be signed in again, the refresh token never
/// tried. A fresh token refused as it signs in still asks to sign in again, with no other renewal.
#[test]
fn a_renewed_token_refused_after_signing_in_is_renewed_again() {
    let id = "test-graph-renew-signed-in";
    let token_requests = token_service(id, &[Some("t1"), Some("t2"), Some("t3"), Some("t4")]);
    let mut d = Data { token: Some("t1".into()), ..Default::default() };
    let inbox = d.folder("Inbox", None, Some("inbox"));
    d.deliver(&inbox, &mail("Before", "m1"), true, "2024-05-06T09:00:00Z");
    let server = serve(d);
    let store = crate::fake::tests_store("graph-renew-signed-in");
    let mut pool = started(id, &server, &store);

    // The server stops taking t1: the sync renews it, signs in with t2, lists the Inbox and is
    // held as it downloads the new message.
    let (hold, holding) = crate::fake::Hold::on("/$value");
    {
        let mut d = server.data.lock().unwrap();
        d.token = Some("t2".into());
        d.deliver(&inbox, &mail("After", "m2"), false, "2024-05-06T10:00:00Z");
        d.hold_on = Some(hold);
    }
    pool.submit(Job::SyncFolder { account: "a1".into(), folder: "INBOX".into() });
    holding.came();
    // t2 runs out there.
    server.data.lock().unwrap().token = Some("t3".into());
    holding.go();
    let downloaded =
        || store.load_folder("a1", "INBOX").is_ok_and(|f| f.messages.iter().any(|m| m.subject == "After" && store.read_body(&m.key).is_some()));
    let end = Instant::now() + Duration::from_secs(20);
    let mut seen = Vec::new();
    while !downloaded() {
        assert!(!seen.iter().any(asked), "asked to sign in again, t2 refused after the server signed in with it: {seen:?}");
        assert!(Instant::now() < end, "never downloaded with a token renewed again: {seen:?}");
        seen.extend(pool.wait(Duration::from_millis(50)));
    }

    // A fresh token refused as it signs in: signing in again, no other renewal.
    server.data.lock().unwrap().token = Some("t5".into());
    pool.submit(Job::SyncFolder { account: "a1".into(), folder: "INBOX".into() });
    until(&pool, "sign in again", asked);
    let requests = token_requests.join().unwrap();
    assert_eq!(requests.len(), 4, "sign-in, then a renewal for each token refused after signing in: {requests:?}");
    assert!(requests.iter().all(|r| r.contains("grant_type=refresh_token&refresh_token=r1")), "{requests:?}");
    pool.submit(Job::Remove { account: "a1".into() });
    let _ = std::fs::remove_dir_all(store.root());
}

/// Like [`token_service`], but the provider's scope asks for Microsoft To Do, as Graph's does.
fn graph_token_service(id: &str, answers: &[Option<&str>]) -> std::thread::JoinHandle<Vec<String>> {
    let requests = token_service(id, answers);
    crate::oauth::TEST_PROVIDERS.lock().unwrap().last_mut().unwrap().scope =
        "https://graph.microsoft.com/Mail.ReadWrite https://graph.microsoft.com/Tasks.ReadWrite offline_access".into();
    requests
}

/// After a refresh fell back to without Microsoft To Do's permission, the next renewals ask
/// without it at once: no request with the permission refused again at every renewal — until the
/// next sign-in.
#[test]
fn a_refresh_that_fell_back_without_to_do_keeps_asking_without_it() {
    let tasks = crate::http::pct("https://graph.microsoft.com/Tasks.ReadWrite");
    // The full scope refused once (no consent), then tokens.
    let token_requests = graph_token_service("test-graph-no-tasks", &[None, Some("t2"), Some("t3")]);
    let mut d = Data { token: Some("t2".into()), ..Default::default() };
    let inbox = d.folder("Inbox", None, Some("inbox"));
    d.deliver(&inbox, &mail("One", "m1"), true, "2024-05-06T09:00:00Z");
    let server = serve(d);
    let store = crate::fake::tests_store("graph-no-tasks");
    let mut pool = started("test-graph-no-tasks", &server, &store);

    // t2 refused by the server: renewed, without To Do at once.
    {
        let mut d = server.data.lock().unwrap();
        d.token = Some("t3".into());
        d.deliver(&inbox, &mail("Two", "m2"), false, "2024-05-06T10:00:00Z");
    }
    pool.submit(Job::SyncFolder { account: "a1".into(), folder: "INBOX".into() });
    until(&pool, "the Inbox synced with the renewed token", |e| {
        asked(e) || matches!(e, Event::FolderChanged { folder, .. } | Event::FolderSynced { folder, .. } if folder == "INBOX")
    });
    let seen = token_requests.join().unwrap();
    assert_eq!(seen.len(), 3, "the full scope asked once, then without To Do: {seen:?}");
    assert!(seen[0].contains(&tasks), "the first renewal asks with To Do: {}", seen[0]);
    assert!(!seen[1].contains(&tasks) && !seen[2].contains(&tasks), "the later ones go without it at once: {seen:?}");
    pool.submit(Job::Remove { account: "a1".into() });
    let _ = std::fs::remove_dir_all(store.root());
}
