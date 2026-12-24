// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An OpenID Connect account over EWS: the token refreshed before it runs out, the newest
//! refresh token kept, a refresh naming someone else or refused asking to sign in again.

use super::*;
use crate::NetError;
use crate::fakes::fake_oidc::{CLIENT, FakeOidc, Knobs, start};
use crate::worker::Credentials as _;

/// An account signed in through the fake issuer, its EWS at `server_url`.
fn oidc_account(server_url: &str, oidc: &FakeOidc, id: &str) -> AccountConfig {
    AccountConfig {
        id: id.into(),
        email: "ana@example.org".into(),
        username: "ana@example.org".into(),
        ews: Some(server_url.to_string()),
        oauth: Some("oidc".into()),
        oidc_issuer: Some(format!("{}/realms/demo", oidc.base)),
        oidc_client_id: Some(CLIENT.into()),
        ..Default::default()
    }
}

/// A browser sign-in against the fake issuer, to get a refresh token for the keychain.
fn sign_in(oidc: &FakeOidc) -> crate::oauth::oidc::OidcSignIn {
    let acc = oidc_account("http://127.0.0.1:9/EWS/Exchange.asmx", oidc, "tmp");
    let mut open = |url: &str| -> std::result::Result<(), String> {
        let u = url.to_string();
        std::thread::spawn(move || {
            let _ = crate::http::get(&u, 64 * 1024);
        });
        Ok(())
    };
    crate::oauth::oidc::oidc_sign_in(&acc, &mut open, Duration::from_secs(10)).unwrap()
}

/// The fake EWS in bearer mode, with an Inbox holding one message.
fn bearer_server(name: &str) -> (Server, Arc<Mutex<Data>>) {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.deliver(&inbox, &mail("Storyboard", "m1"), false, "2024-05-06T09:00:00Z");
    d.bearer = true;
    let server = serve(d);
    let data = server.data.clone();
    let _ = name;
    (server, data)
}

/// A token run out overnight is refreshed before the first request: the server sees no 401
/// and gets the new token, not the stale one.
#[test]
fn a_token_run_out_overnight_is_refreshed_before_the_first_request() {
    let oidc = start(Knobs::default());
    let s = sign_in(&oidc);
    let (server, data) = bearer_server("ews-oidc-overnight");
    let store = crate::fake::tests_store("ews-oidc-overnight");
    let pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let acc = oidc_account(&server.url, &oidc, "a1");
    let stale = crate::oauth::Tokens {
        access: quatrelle_shield::Sealed::from_string("stale-token".into()),
        refresh: None,
        expires_at: crate::oauth::now_unix() - 100,
        granted: String::new(),
        user: None,
        tenant: None,
        id_token: None,
        said: Default::default(),
    };
    let auth = crate::worker::Auth::held(&crate::oauth::clear(s.tokens.refresh.as_ref().unwrap()), Some(stale));
    let mut w = crate::worker::worker_on(acc, auth, store, &pool);
    crate::worker::connect_for_test(&mut w).unwrap();
    eventually("the fresh token reached the server", || data.lock().unwrap().bearer_seen.iter().any(|t| *t == oidc.access_token()));
    let d = data.lock().unwrap();
    assert!(!d.bearer_seen.iter().any(|t| t == "stale-token"), "the stale token was never sent: {:?}", d.bearer_seen);
    assert_eq!(d.bearer_refusals, 0, "no 401: refreshed before the first request");
    assert!(oidc.seen().contains(&"POST /realms/demo/token".to_string()), "{:?}", oidc.seen());
}

/// A provider that refuses `offline_access` and gives no refresh token without it: the access
/// token of the sign-in serves for this session, so the account goes online instead of being
/// asked to sign in again at once.
#[test]
fn a_sign_in_without_a_refresh_token_serves_for_the_session() {
    let oidc = start(Knobs { refuse_offline: Some("invalid_scope"), no_refresh: true, ..Default::default() });
    let (server, data) = bearer_server("ews-oidc-session-only");
    let store = crate::fake::tests_store("ews-oidc-session-only");
    let creds = Arc::new(crate::worker::MemoryCredentials::default());
    let mut pool = crate::worker::Pool::new(store.clone(), creds.clone());
    let acc = oidc_account(&server.url, &oidc, "a1");
    pool.submit(Job::SignIn { account: acc.clone() });
    until(&pool, "signed in", |e| {
        if let Event::OpenUrl { url } = e {
            let u = url.clone();
            std::thread::spawn(move || {
                let _ = crate::http::get(&u, 64 * 1024);
            });
        }
        matches!(e, Event::SignedIn { .. } | Event::Status { status: SyncStatus::NeedsPassword { .. }, .. })
    });
    assert!(creds.get(&acc).is_none(), "no refresh token to keep");
    // What the engine does once signed in.
    pool.submit(Job::Start { account: acc, password: None });
    let seen = until(&pool, "online or asked again", |e| {
        matches!(e, Event::Status { status: SyncStatus::Online { .. } | SyncStatus::NeedsPassword { .. }, .. })
    });
    assert!(matches!(seen.last(), Some(Event::Status { status: SyncStatus::Online { .. }, .. })), "{seen:?}");
    assert!(data.lock().unwrap().bearer_seen.iter().any(|t| *t == oidc.access_token()), "the sign-in's own access token was used");
    drop(pool);
}

/// After a refresh, the keychain holds the newest refresh token (the provider hands out a new
/// one each time).
#[test]
fn the_newest_refresh_token_is_kept() {
    let oidc = start(Knobs::default());
    let s = sign_in(&oidc);
    let (server, _data) = bearer_server("ews-oidc-keep");
    let store = crate::fake::tests_store("ews-oidc-keep");
    let creds = Arc::new(crate::worker::MemoryCredentials::default());
    let mut pool = crate::worker::Pool::new(store.clone(), creds.clone());
    let acc = oidc_account(&server.url, &oidc, "a1");
    let first_refresh = crate::oauth::clear(s.tokens.refresh.as_ref().unwrap());
    pool.submit(Job::Start { account: acc.clone(), password: Some(Secret(first_refresh)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    eventually("the keychain holds the newest refresh token", || {
        creds.get(&acc).as_deref().map(String::as_str) == Some(oidc.refresh_token().as_str())
    });
    assert_ne!(creds.get(&acc).as_deref().map(String::as_str), Some(&**crate::oauth::clear(s.tokens.refresh.as_ref().unwrap())));
    drop(pool);
}

/// A refresh whose ID token names another address asks to sign in again.
#[test]
fn a_refresh_naming_someone_else_asks_to_sign_in_again() {
    let oidc = start(Knobs { id_token_on_refresh: true, refresh_email: Some("bob@example.org".into()), ..Default::default() });
    let s = sign_in(&oidc);
    let (server, _data) = bearer_server("ews-oidc-else");
    let store = crate::fake::tests_store("ews-oidc-else");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let acc = oidc_account(&server.url, &oidc, "a1");
    pool.submit(Job::Start { account: acc, password: Some(Secret(crate::oauth::clear(&s.tokens.refresh.unwrap()))) });
    let seen = until(
        &pool,
        "sign-in asked again",
        |e| matches!(e, Event::Status { status: SyncStatus::NeedsPassword { error }, .. } if error.contains("bob@example.org")),
    );
    assert!(seen.iter().any(|e| matches!(e, Event::Status { status: SyncStatus::NeedsPassword { .. }, .. })), "{seen:?}");
    // The server was never asked with a token: the refresh itself was refused.
    assert_eq!(_data.lock().unwrap().bearer_seen.len(), 0, "no request went out with a token naming someone else");
    drop(pool);
}

/// A refused refresh asks to sign in again (NeedsPassword); no password is tried — an OIDC
/// account has none.
#[test]
fn a_refused_refresh_asks_to_sign_in_again() {
    let oidc = start(Knobs { refresh_refused: true, ..Default::default() });
    let s = sign_in(&oidc);
    let (server, data) = bearer_server("ews-oidc-refused");
    let store = crate::fake::tests_store("ews-oidc-refused");
    let creds = Arc::new(crate::worker::MemoryCredentials::default());
    let mut pool = crate::worker::Pool::new(store.clone(), creds.clone());
    let acc = oidc_account(&server.url, &oidc, "a1");
    pool.submit(Job::Start { account: acc, password: Some(Secret(crate::oauth::clear(&s.tokens.refresh.unwrap()))) });
    until(&pool, "sign-in asked again", |e| matches!(e, Event::Status { status: SyncStatus::NeedsPassword { .. }, .. }));
    assert_eq!(data.lock().unwrap().bearer_refusals, 0, "the EWS server was never asked: the refresh was refused first");
    assert!(data.lock().unwrap().bearer_seen.is_empty());
    // And nothing was tried as a password: no Basic, no NTLM reached the server.
    let d = data.lock().unwrap();
    assert!(d.authorizations.iter().all(|a| a.is_empty() || a == "Bearer"), "{:?}", d.authorizations);
    drop(pool);
}

fn count(server: &Server, op: &str) -> usize {
    server.data.lock().unwrap().calls.iter().filter(|c| c.as_str() == op).count()
}

/// A pool running the OIDC account `id` against `server`, signed in through `oidc`.
fn oidc_pool(server: &Server, oidc: &FakeOidc, store: &Store, id: &str) -> (crate::worker::Pool, AccountConfig) {
    let s = sign_in(oidc);
    let creds = Arc::new(crate::worker::MemoryCredentials::default());
    let mut pool = crate::worker::Pool::new(store.clone(), creds);
    let acc = oidc_account(&server.url, oidc, id);
    pool.submit(Job::Start { account: acc.clone(), password: Some(Secret(crate::oauth::clear(&s.tokens.refresh.unwrap()))) });
    (pool, acc)
}

/// An OIDC account syncs with its bearer token, in grommunio's Mixed and Oidc modes alike.
#[test]
fn an_oidc_account_syncs_with_a_bearer_token() {
    for mode in [GromAuth::Mixed, GromAuth::Oidc] {
        let oidc = start(Knobs::default());
        let mut d = Data::default();
        let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
        d.deliver(&inbox, &mail("Storyboard", "m1"), false, "2024-05-06T09:00:00Z");
        d.bearer = true;
        d.grommunio.auth = mode;
        let server = serve(d);
        let data = server.data.clone();
        let store = crate::fake::tests_store(&format!("ews-oidc-sync-{mode:?}"));
        let (pool, _acc) = oidc_pool(&server, &oidc, &store, "a1");
        until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
        eventually("the message synced", || store.load_folder("a1", "INBOX").is_ok_and(|f| f.messages.iter().any(|m| m.subject == "Storyboard")));
        let d = data.lock().unwrap();
        assert!(!d.bearer_seen.is_empty(), "{mode:?}");
        assert!(d.authorizations.iter().all(|a| a == "Bearer" || a.is_empty()), "{mode:?}: no Basic, no NTLM: {:?}", d.authorizations);
        assert_eq!(d.bearer_refusals, 0, "{mode:?}: calls {:?} no_auth {:?}", d.calls, d.no_auth);
        drop(pool);
        let _ = std::fs::remove_dir_all(store.root());
    }
}

/// grommunio's Oidc mode refuses a password even on an open connection: the account is told
/// the server wants the organisation's sign-in page, and the fake saw one attempt.
#[test]
fn the_oidc_mode_refuses_a_password_even_on_an_open_connection() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.bearer = true;
    d.grommunio.auth = GromAuth::Oidc;
    let server = serve(d);
    let data = server.data.clone();
    let store = crate::fake::tests_store("ews-oidc-pw-refused");
    let mut pool = crate::worker::Pool::new(store, Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(
        &pool,
        "the sign-in page asked",
        |e| matches!(e, Event::Status { status: SyncStatus::NeedsPassword { error }, .. } if error.contains("organisation's sign-in page")),
    );
    let d = data.lock().unwrap();
    assert_eq!(d.authorizations.len(), 1, "one attempt, nothing else tried: {:?}", d.authorizations);
    assert_eq!(d.bearer_refusals, 1);
    drop(pool);
}

/// A token refused mid-sync (401, error="invalid_token") is refreshed once and the sync goes
/// on.
#[test]
fn a_token_refused_mid_sync_is_refreshed_once() {
    let oidc = start(Knobs::default());
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.deliver(&inbox, &mail("Storyboard", "m1"), false, "2024-05-06T09:00:00Z");
    d.bearer = true;
    d.bearer_refuse_once = true;
    d.grommunio.auth = GromAuth::Oidc;
    let server = serve(d);
    let data = server.data.clone();
    let store = crate::fake::tests_store("ews-oidc-refused-mid");
    let (pool, _acc) = oidc_pool(&server, &oidc, &store, "a1");
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    eventually("the message synced", || store.load_folder("a1", "INBOX").is_ok_and(|f| f.messages.iter().any(|m| m.subject == "Storyboard")));
    assert_eq!(data.lock().unwrap().bearer_refusals, 1, "refused once");
    let posts = oidc.seen().iter().filter(|l| *l == "POST /realms/demo/token").count();
    assert_eq!(posts, 3, "the sign-in, the worker's first refresh, then one more after the 401: {:?}", oidc.seen());
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// The streaming notifications opened under Oidc carry the bearer token too.
#[test]
fn streaming_notifications_carry_the_token() {
    let oidc = start(Knobs::default());
    let mut d = Data { streaming: true, ..Default::default() };
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.deliver(&inbox, &mail("Storyboard", "m1"), false, "2024-05-06T09:00:00Z");
    d.bearer = true;
    d.grommunio.auth = GromAuth::Oidc;
    let server = serve(d);
    let data = server.data.clone();
    let store = crate::fake::tests_store("ews-oidc-stream");
    let (pool, _acc) = oidc_pool(&server, &oidc, &store, "a1");
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    eventually("listening", || count(&server, "GetStreamingEvents") >= 1);
    let d = data.lock().unwrap();
    assert!(d.authorizations.iter().all(|a| a == "Bearer" || a.is_empty()), "the stream carried Bearer only: {:?}", d.authorizations);
    assert!(!d.bearer_seen.is_empty());
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// A send whose token is refused once (401 on the CreateItem) is refreshed and sent once: the
/// fake saw one message go out.
#[test]
fn a_message_sent_as_its_token_is_refused_goes_once() {
    let oidc = start(Knobs::default());
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Sent Items", None, Some("sentitems"), "IPF.Note");
    d.deliver(&inbox, &mail("Storyboard", "m1"), false, "2024-05-06T09:00:00Z");
    d.bearer = true;
    d.bearer_refuse_op = Some("CreateItem".into());
    d.grommunio.auth = GromAuth::Oidc;
    let server = serve(d);
    let data = server.data.clone();
    let store = crate::fake::tests_store("ews-oidc-send");
    let (mut pool, _acc) = oidc_pool(&server, &oidc, &store, "a1");
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    pool.submit(Job::Send {
        options: Default::default(),
        account: "a1".into(),
        id: 7,
        raw: b"From: ana@example.org\r\nTo: zoe@example.org\r\nSubject: Out\r\nMessage-ID: <out@x>\r\n\r\nhi\r\n".to_vec(),
        from: "ana@example.org".into(),
        recipients: vec!["zoe@example.org".into()],
        sent_folder: Some("Sent Items".into()),
    });
    until(&pool, "sent", |e| matches!(e, Event::Sent { id: 7, .. }));
    let d = data.lock().unwrap();
    assert_eq!(d.sent.len(), 1, "sent once, not twice: {}", d.sent.len());
    assert_eq!(d.bearer_op_refusals, 1, "the CreateItem was refused once");
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// An OIDC account never offers its password: a 401 offering only Basic is refused in words,
/// and no Basic or NTLM header ever went out.
#[test]
fn an_oidc_account_never_offers_its_password() {
    let oidc = start(Knobs::default());
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.basic = true; // offers only Basic on its 401s
    let server = serve(d);
    let data = server.data.clone();
    let store = crate::fake::tests_store("ews-oidc-no-pw");
    let (pool, _acc) = oidc_pool(&server, &oidc, &store, "a1");
    until(
        &pool,
        "the refusal said",
        |e| matches!(e, Event::Status { status: SyncStatus::NeedsPassword { error }, .. } if error.contains("no longer takes")),
    );
    let d = data.lock().unwrap();
    assert!(d.authorizations.iter().all(|a| a == "Bearer" || a.is_empty()), "no Basic, no NTLM: {:?}", d.authorizations);
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// grommunio's delegate refusals (E-3167, E-3628 in its words) are said once and not retried:
/// the client reads the ResponseCode, not the text.
#[test]
fn grommunio_rights_refusals_are_said_and_not_tried_again() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Deleted Items", None, Some("deleteditems"), "IPF.Note");
    d.deliver(&inbox, &mail("Storyboard", "m1"), false, "2024-05-06T09:00:00Z");
    d.grommunio.refuses_copy_move_item = true;
    d.grommunio.refuses_copy_move_folder = true;
    d.grommunio.refuses_permission_set = true;
    let server = serve(d);
    let data = server.data.clone();
    let store = crate::fake::tests_store("ews-oidc-rights");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    // A move of an item: refused, said once, not retried.
    let key = store.load_folder("a1", "INBOX").unwrap().messages[0].key.clone();
    pool.submit(Job::Apply { account: "a1".into(), op: Op::Move { keys: vec![key], to: "Deleted Items".into() } });
    until(&pool, "the move failed", |e| matches!(e, Event::OpFailed { .. }));
    assert_eq!(count(&server, "MoveItem"), 1, "not tried again: {:?}", server.data.lock().unwrap().calls);
    // A folder move and a PermissionSet write, asked straight of a client: refused by their
    // ResponseCode (ErrorAccessDenied), whatever the E-… text says.
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
    let inbox_id = data.lock().unwrap().by_name("Inbox").unwrap().id.clone();
    // `call` hands the answer back; the client reads each message's ResponseCode.
    let doc = c
        .call(&format!(
            "<m:MoveFolder><m:ToFolderId><t:DistinguishedFolderId Id=\"msgfolderroot\"/></m:ToFolderId><m:FolderIds><t:FolderId Id=\"{inbox_id}\"/></m:FolderIds></m:MoveFolder>"
        ))
        .unwrap();
    let m = &crate::ews::messages(&doc)[0];
    assert_eq!(m.text_of("ResponseCode"), Some("ErrorAccessDenied"), "{m:?}");
    let e = crate::ews::check_message(m).unwrap_err();
    assert!(matches!(e, NetError::No(_)), "{e:?}");
    assert!(!e.to_string().contains("E-3167"), "the E-… number is stripped, the decision was the ResponseCode: {e}");
    assert!(e.to_string().contains("no right to make folders"), "{e}");
    let doc = c
        .call(&format!(
            "<m:UpdateFolder><m:FolderChanges><t:FolderChange><t:FolderId Id=\"{inbox_id}\"/><t:Updates><t:SetFolderField><t:FieldURI FieldURI=\"folder:PermissionSet\"/><t:PermissionSet><t:Permissions><t:Permission><t:UserId><t:PrimarySmtpAddress>zoe@contoso.example</t:PrimarySmtpAddress></t:UserId><t:PermissionLevel>Author</t:PermissionLevel></t:Permission></t:Permissions></t:PermissionSet></t:SetFolderField></t:Updates></t:FolderChange></m:FolderChanges></m:UpdateFolder>"
        ))
        .unwrap();
    let m = &crate::ews::messages(&doc)[0];
    assert_eq!(m.text_of("ResponseCode"), Some("ErrorAccessDenied"), "{m:?}");
    let e = crate::ews::check_message(m).unwrap_err();
    assert!(matches!(e, NetError::No(_)), "{e:?}");
    assert!(!e.to_string().contains("E-3628"), "the E-… number is stripped: {e}");
    assert!(e.to_string().contains("no owner right"), "{e}");
    assert_eq!(count(&server, "MoveFolder"), 1);
    assert_eq!(count(&server, "UpdateFolder"), 1);
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// No token reaches a log or a file: a sync and a send in Bearer, then the tapped log and every
/// file written in the test's folder hold neither the access token, nor the refresh token, nor
/// the code, the state or the nonce. The log does carry `ews: bearer`.
#[test]
fn no_token_reaches_a_log_or_a_file() {
    let tap = crate::fakes::logs::tap(|line| line.contains("ews:") || line.contains("oidc") || line.contains("bearer") || line.contains("token"));
    let oidc = start(Knobs::default());
    let s = sign_in(&oidc);
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Sent Items", None, Some("sentitems"), "IPF.Note");
    d.deliver(&inbox, &mail("Storyboard", "m1"), false, "2024-05-06T09:00:00Z");
    d.bearer = true;
    d.grommunio.auth = GromAuth::Oidc;
    let server = serve(d);
    let store = crate::fake::tests_store("ews-oidc-masking");
    let (mut pool, _acc) = oidc_pool(&server, &oidc, &store, "a1");
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    pool.submit(Job::Send {
        options: Default::default(),
        account: "a1".into(),
        id: 9,
        raw: b"From: ana@example.org\r\nTo: zoe@example.org\r\nSubject: Out\r\nMessage-ID: <out2@x>\r\n\r\nhi\r\n".to_vec(),
        from: "ana@example.org".into(),
        recipients: vec!["zoe@example.org".into()],
        sent_folder: Some("Sent Items".into()),
    });
    until(&pool, "sent", |e| matches!(e, Event::Sent { id: 9, .. }));
    let (verifier, id_token) = oidc.verifier_and_id_token();
    let mut secrets = vec![oidc.access_token(), oidc.refresh_token(), crate::oauth::clear(&s.tokens.access).to_string(), verifier, id_token];
    secrets.extend(oidc.asked());
    secrets.retain(|s| !s.is_empty());
    let mut lines = tap.lines();
    eventually("the bearer line logged", || {
        lines = tap.lines();
        lines.iter().any(|l| l.contains("ews: bearer"))
    });
    assert!(lines.iter().any(|l| l.contains("ews: bearer")), "the open says ews: bearer");
    for secret in &secrets {
        assert!(!lines.iter().any(|l| l.contains(secret)), "the log holds no secret ({}…): {:?}", &secret[..secret.len().min(6)], lines);
    }
    // The authorization page's query (state, nonce, login_hint) is never logged whole.
    assert!(!lines.iter().any(|l| l.contains("login_hint")), "no authorization query in the log: {:?}", lines);
    // Every file written in the test's folder.
    let root = store.root().to_path_buf();
    let mut files = Vec::new();
    let mut stack = vec![root];
    while let Some(dir) = stack.pop() {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    stack.push(p);
                } else {
                    files.push(p);
                }
            }
        }
    }
    assert!(!files.is_empty());
    for f in &files {
        let bytes = std::fs::read(f).unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes);
        for secret in &secrets {
            assert!(!text.contains(secret), "{} holds no secret ({}…)", f.display(), &secret[..secret.len().min(6)]);
        }
    }
    // The fake's own trace carries only the scheme.
    let d2 = server.data.lock().unwrap();
    assert!(d2.authorizations.iter().all(|a| a == "Bearer" || a.is_empty()), "{:?}", d2.authorizations);
    assert!(d2.bearer_seen.iter().all(|t| !t.is_empty()));
    drop(pool);
    drop(tap);
    let _ = std::fs::remove_dir_all(store.root());
}

/// The Autodiscover address the test's fake answers on, for `address`.
fn test_base(server: &Server, address: &str) -> String {
    let port = crate::http::Url::parse(&server.url).unwrap().port;
    let url = format!("http://127.0.0.1:{port}/autodiscover/autodiscover.xml");
    crate::ews::TEST_BASES.lock().unwrap().push((address.to_string(), vec![url.clone()]));
    url
}

/// A bearer Autodiscover asks only the account's `autodiscover.<domain>` host — never the
/// domain's plain address — and the token goes there alone.
#[test]
fn a_bearer_autodiscover_only_asks_the_autodiscover_host() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.bearer = true;
    let server = serve(d);
    let data = server.data.clone();
    test_base(&server, "ana@example.org");
    let trust = trusting(&["127.0.0.1"]);
    let found = crate::ews::autodiscover_bearer("ana@example.org", "the-token", None, None, &trust).unwrap();
    assert_eq!(found, server.url, "the fake's own address, over the test loopback");
    let d = data.lock().unwrap();
    assert_eq!(d.authorizations.len(), 1, "one question: {:?}", d.calls);
    assert!(d.hosts.iter().all(|h| h.starts_with("127.0.0.1")), "never the domain's plain address: {:?}", d.hosts);
    assert_eq!(d.bearer_seen, vec!["the-token".to_string()], "the token went to the autodiscover host only");
}

/// An EWS address on another domain is asked about before any token goes there, and no request
/// with the token ever reaches it.
#[test]
fn an_ews_address_on_another_domain_is_asked_before_any_token() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.bearer = true;
    d.ews_url_said = Some("https://mail.elsewhere.example/EWS/Exchange.asmx".into());
    let server = serve(d);
    let data = server.data.clone();
    test_base(&server, "elsewhere@example.org");
    let trust = trusting(&["127.0.0.1"]);
    let e = crate::ews::autodiscover_bearer("elsewhere@example.org", "the-token", None, None, &trust).unwrap_err();
    assert!(matches!(e, NetError::Untrusted { ref site } if site == "elsewhere.example"), "{e:?}");
    let d = data.lock().unwrap();
    assert_eq!(d.authorizations.len(), 1);
    assert!(d.hosts.iter().all(|h| h.starts_with("127.0.0.1")), "no request went to elsewhere.example: {:?}", d.hosts);
    assert_eq!(d.bearer_seen, vec!["the-token".to_string()], "the token stayed on the autodiscover host");
}

/// An EWS address over plain http is refused outright, without a question.
#[test]
fn an_ews_address_over_http_is_refused() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.bearer = true;
    d.ews_url_said = Some("http://mail.example.org/EWS/Exchange.asmx".into());
    let server = serve(d);
    test_base(&server, "plainhttp@example.org");
    let trust = trusting(&["127.0.0.1"]);
    let e = crate::ews::autodiscover_bearer("plainhttp@example.org", "the-token", None, None, &trust).unwrap_err();
    assert!(!matches!(e, NetError::Untrusted { .. }), "no question for http: {e:?}");
    assert!(matches!(e, NetError::No(_)), "{e:?}");
}

/// An EWS address on a subdomain of the account's domain is taken without a question.
#[test]
fn an_ews_address_on_a_subdomain_is_taken() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.bearer = true;
    d.ews_url_said = Some("https://mail.example.org/EWS/Exchange.asmx".into());
    let server = serve(d);
    test_base(&server, "sub@example.org");
    let trust = trusting(&["127.0.0.1"]);
    let found = crate::ews::autodiscover_bearer("sub@example.org", "the-token", None, None, &trust).unwrap();
    assert_eq!(found, "https://mail.example.org/EWS/Exchange.asmx");
}

/// The pool holds the access token the account's connections use: reading it from there gives
/// the token EWS received, with no second refresh.
#[test]
fn the_pool_holds_the_access_token_the_worker_uses() {
    let oidc = start(Knobs::default());
    let (server, data) = bearer_server("ews-oidc-held");
    let store = crate::fake::tests_store("ews-oidc-held");
    let (pool, acc) = oidc_pool(&server, &oidc, &store, "a1");
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    eventually("the message synced", || store.load_folder("a1", "INBOX").is_ok_and(|f| f.messages.iter().any(|m| m.subject == "Storyboard")));
    let auth = crate::worker::sign_in_of(pool.sign_ins(), "a1").expect("the pool holds the account's sign-in");
    let sink = crate::worker::sink_of(&pool);
    let token = auth.lock().unwrap().access_within(&acc, None, &sink, Duration::from_secs(120)).unwrap();
    assert_eq!(*token, oidc.access_token());
    assert!(data.lock().unwrap().bearer_seen.contains(&token), "EWS received the same token");
    let refreshes = oidc.seen().iter().filter(|r| r.as_str() == "POST /realms/demo/token").count();
    // One for the browser sign-in's code, one refresh: the pool's read made none.
    assert_eq!(refreshes, 2, "{:?}", oidc.seen());
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// A removed account leaves no sign-in in the pool, and no token for anything to use.
#[test]
fn a_stopped_account_leaves_no_sign_in() {
    let oidc = start(Knobs::default());
    let (server, _data) = bearer_server("ews-oidc-gone");
    let store = crate::fake::tests_store("ews-oidc-gone");
    let (mut pool, _acc) = oidc_pool(&server, &oidc, &store, "a1");
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    assert!(crate::worker::sign_in_of(pool.sign_ins(), "a1").is_some());
    pool.submit(Job::Remove { account: "a1".into() });
    assert!(crate::worker::sign_in_of(pool.sign_ins(), "a1").is_none());
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}
