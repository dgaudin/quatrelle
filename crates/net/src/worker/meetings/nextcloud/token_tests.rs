// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The organization's token for Nextcloud, over the fake server and the fake issuer: which
//! requests carry it, when it falls back to the app password, where it never goes.

use quatrelle_model::TalkFields;

use super::tests::{account as plain_account, answers, shows_no_secret};
use super::*;
use crate::fake_nextcloud::{self, APP_PASSWORD, Data, LOGIN, Server};
use crate::fakes::fake_oidc::{CLIENT, FakeOidc, Knobs, start};

/// The access token the account's sign-in holds in these tests.
const TOKEN: &str = "org-token-6d1b";

fn fields() -> TalkFields {
    TalkFields { title: "Budget".into(), start: 1_793_610_000, end: 1_793_613_600, series: false }
}

/// An OpenID Connect account whose Nextcloud is the fake, on the site of its own servers.
fn account(server: &Server, issuer: &str) -> AccountConfig {
    let mut account = AccountConfig {
        email: "ana@example.org".into(),
        oauth: Some("oidc".into()),
        oidc_issuer: Some(format!("{issuer}/realms/demo")),
        oidc_client_id: Some(CLIENT.into()),
        ..plain_account(server)
    };
    account.imap.host = "127.0.0.1".into();
    account
}

fn tokens_expiring_in(access: &str, secs: i64) -> crate::oauth::Tokens {
    crate::oauth::Tokens {
        access: quatrelle_shield::Sealed::from_string(access.into()),
        refresh: None,
        expires_at: crate::oauth::now_unix() + secs,
        granted: String::new(),
        user: None,
        tenant: None,
        id_token: None,
        said: Default::default(),
    }
}

/// A pool whose Nextcloud clients are the token's, calling the fake over `http`; its keychain
/// keeps the account's app password, and the account's sign-in holds `TOKEN`.
fn pool_for(name: &str, account: &AccountConfig) -> (Pool, Arc<MemoryCredentials>) {
    let (mut pool, creds) = super::tests::signed_in(name, account);
    pool.nextcloud_jobs.tokens.make = |base| Some(Nextcloud::on(base));
    pool.nextcloud_jobs.tokens.set_current(account);
    let tokens = pool.nextcloud_jobs.tokens.clone();
    pool.nextcloud_jobs.client = Arc::new(move |account, creds| token::client_of(account, creds, &tokens));
    hold(&pool, account, Auth::held("refresh-unused", Some(tokens_expiring_in(TOKEN, 3600))));
    (pool, creds)
}

fn hold(pool: &Pool, account: &AccountConfig, auth: Arc<Mutex<Auth>>) {
    pool.sign_ins().lock().unwrap().insert(account.id.clone(), auth);
}

fn server_taking_the_token() -> Server {
    fake_nextcloud::serve(Data { bearer: Some(TOKEN.into()), ..Data::default() })
}

fn check(pool: &mut Pool, account: &AccountConfig) {
    pool.submit(Job::NextcloudCheck { account: account.clone() });
}

/// The calls that showed a sign-in, as (bearer, app password).
fn shown(server: &Server) -> (usize, usize) {
    let calls = server.calls();
    (calls.iter().filter(|c| c.shows_bearer(TOKEN)).count(), calls.iter().filter(|c| c.shows(LOGIN, APP_PASSWORD)).count())
}

fn nothing_more(pool: &Pool) {
    assert_eq!(pool.wait(Duration::from_millis(100)), None);
}

#[test]
fn a_token_the_server_takes_signs_every_call() {
    let server = server_taking_the_token();
    let account = account(&server, "http://127.0.0.1:9");
    let (mut pool, _) = pool_for("nextcloud-token-takes", &account);
    check(&mut pool, &account);
    let events = answers(&pool, 1);
    match &events[..] {
        [Event::NextcloudChecked { caps: Some(_), error: None, token_user: Some(user), .. }] => assert_eq!(user, LOGIN),
        other => panic!("{other:?}"),
    }
    shows_no_secret(&events);
    pool.submit(Job::TalkCreate { ask: 1, account: account.clone(), fields: fields(), event_room: true });
    assert!(matches!(&answers(&pool, 1)[..], [Event::TalkCreated { meeting: Some(_), error: None, .. }]));
    let calls = server.calls();
    assert!(calls.len() >= 3, "{calls:?}");
    for call in calls.iter().filter(|c| !c.route().ends_with("/status.php")) {
        assert!(call.shows_bearer(TOKEN), "{call:?}");
        assert_eq!(call.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("authorization")).count(), 1, "{call:?}");
    }
    assert_eq!(shown(&server).1, 0, "the app password was never shown");
}

#[test]
fn a_refused_token_falls_back_to_the_app_password_once() {
    let server = fake_nextcloud::serve(Data::default());
    let account = account(&server, "http://127.0.0.1:9");
    let (mut pool, _) = pool_for("nextcloud-token-refused", &account);
    check(&mut pool, &account);
    check(&mut pool, &account);
    for events in [answers(&pool, 1), answers(&pool, 1)] {
        assert!(matches!(&events[..], [Event::NextcloudChecked { caps: Some(_), error: None, token_user: None, .. }]), "{events:?}");
    }
    assert_eq!(shown(&server).0, 1, "the token went out once in all: {:?}", server.calls());
    pool.submit(Job::TalkCreate { ask: 1, account: account.clone(), fields: fields(), event_room: true });
    assert!(matches!(&answers(&pool, 1)[..], [Event::TalkCreated { meeting: Some(_), error: None, .. }]));
    let last = server.calls().pop().unwrap();
    assert!(last.shows(LOGIN, APP_PASSWORD), "{last:?}");
    assert_eq!(shown(&server).0, 1);
}

#[test]
fn a_new_connection_tries_the_token_again() {
    let server = fake_nextcloud::serve(Data::default());
    let account = account(&server, "http://127.0.0.1:9");
    let (mut pool, _) = pool_for("nextcloud-token-again", &account);
    check(&mut pool, &account);
    answers(&pool, 1);
    assert_eq!(shown(&server).0, 1);
    // A new connection by the browser: the sign-in is written, and the engine starts the account
    // with no password (the keychain keeps none here: it says so, and nothing else starts).
    pool.submit(Job::Start { account: account.clone(), password: None });
    assert!(matches!(&answers(&pool, 1)[..], [Event::Status { status: SyncStatus::NeedsPassword { .. }, .. }]));
    // The sign-in that was written is what the account holds now.
    hold(&pool, &account, Auth::held("refresh-unused", Some(tokens_expiring_in(TOKEN, 3600))));
    check(&mut pool, &account);
    answers(&pool, 1);
    assert_eq!(shown(&server).0, 2, "tried again: {:?}", server.calls());
}

#[test]
fn a_server_error_on_the_token_falls_back_without_refusing_it() {
    let server = server_taking_the_token();
    let account = account(&server, "http://127.0.0.1:9");
    let (mut pool, _) = pool_for("nextcloud-token-error", &account);
    // The status answers as it should; the token's first try meets a server error.
    {
        let mut data = server.data.lock().unwrap();
        data.next.push_back((200, r#"{"installed":true,"maintenance":false}"#.into()));
        data.next.push_back((500, "oops".into()));
    }
    check(&mut pool, &account);
    let events = answers(&pool, 1);
    assert!(matches!(&events[..], [Event::NextcloudChecked { caps: Some(_), error: None, token_user: None, .. }]), "{events:?}");
    assert!(server.calls().last().unwrap().shows(LOGIN, APP_PASSWORD), "the app password served: {:?}", server.calls());
    // No refusal was noted: the next check tries the token again, and it is taken.
    check(&mut pool, &account);
    let events = answers(&pool, 1);
    assert!(matches!(&events[..], [Event::NextcloudChecked { caps: Some(_), error: None, token_user: Some(_), .. }]), "{events:?}");
}

#[test]
fn another_domain_gets_no_token_until_allowed() {
    let server = server_taking_the_token();
    let mut account = account(&server, "http://127.0.0.1:9");
    account.imap.host = "mail.example.org".into();
    let (mut pool, _) = pool_for("nextcloud-token-domain", &account);
    check(&mut pool, &account);
    let events = answers(&pool, 2);
    match &events[..] {
        [Event::TrustAsked { account: id, site }, Event::NextcloudChecked { token_user: None, .. }] => {
            assert_eq!((id.as_str(), site.as_str()), ("a1", "127.0.0.1"))
        }
        other => panic!("{other:?}"),
    }
    // Asked once: the second check says nothing more.
    check(&mut pool, &account);
    assert!(matches!(&answers(&pool, 1)[..], [Event::NextcloudChecked { token_user: None, .. }]));
    nothing_more(&pool);
    pool.submit(Job::TalkCreate { ask: 1, account: account.clone(), fields: fields(), event_room: true });
    answers(&pool, 1);
    assert_eq!(shown(&server).0, 0, "no call showed the token: {:?}", server.calls());
    // Allowed by the user.
    account.trusted_domains = vec!["127.0.0.1".into()];
    pool.nextcloud_jobs.tokens.set_current(&account);
    check(&mut pool, &account);
    assert!(matches!(&answers(&pool, 1)[..], [Event::NextcloudChecked { token_user: Some(_), .. }]));
    assert!(shown(&server).0 >= 1);
}

#[test]
fn a_withdrawn_site_gets_no_token_and_no_question() {
    let server = server_taking_the_token();
    let mut account = account(&server, "http://127.0.0.1:9");
    account.imap.host = "mail.example.org".into();
    account.withdrawn_domains = vec!["127.0.0.1".into()];
    let (mut pool, _) = pool_for("nextcloud-token-withdrawn", &account);
    check(&mut pool, &account);
    assert!(matches!(&answers(&pool, 1)[..], [Event::NextcloudChecked { token_user: None, .. }]));
    nothing_more(&pool);
    assert_eq!(shown(&server).0, 0);
}

#[test]
fn a_withdrawn_domain_stops_the_token_of_a_running_talk_worker() {
    let server = server_taking_the_token();
    let mut account = account(&server, "http://127.0.0.1:9");
    account.imap.host = "mail.example.org".into();
    account.trusted_domains = vec!["127.0.0.1".into()];
    let (mut pool, creds) = pool_for("nextcloud-token-running", &account);
    pool.submit(Job::Start { account: account.clone(), password: None });
    assert!(matches!(&answers(&pool, 1)[..], [Event::Status { status: SyncStatus::NeedsPassword { .. }, .. }]));
    hold(&pool, &account, Auth::held("refresh-unused", Some(tokens_expiring_in(TOKEN, 3600))));
    pool.nextcloud_jobs.tokens.set_accepted_for_test(&account, LOGIN, Arc::default());
    // The conversations' worker took the account as it was when it started.
    let client = pool.nextcloud_jobs.client.clone();
    let (running, kept): (AccountConfig, Arc<dyn Credentials>) = (account.clone(), creds);
    let connect = move || client(&running, kept.clone()).unwrap();
    assert_eq!(connect().user_id().unwrap(), LOGIN);
    assert_eq!(shown(&server).0, 1, "the token went to the site the user allowed");
    // The user withdraws the site: the account starts again with its new settings.
    let mut withdrawn = account.clone();
    withdrawn.trusted_domains.clear();
    withdrawn.withdrawn_domains = vec!["127.0.0.1".into()];
    pool.submit(Job::Start { account: withdrawn, password: None });
    assert!(matches!(&answers(&pool, 1)[..], [Event::Status { status: SyncStatus::NeedsPassword { .. }, .. }]));
    hold(&pool, &account, Auth::held("refresh-unused", Some(tokens_expiring_in(TOKEN, 3600))));
    // A check begun before the start (with the old settings) ends after it: the token is taken again.
    pool.nextcloud_jobs.tokens.set_accepted_for_test(&account, LOGIN, Arc::default());
    assert_eq!(connect().user_id().unwrap(), LOGIN);
    assert_eq!(shown(&server).0, 1, "no token went to the withdrawn site: {:?}", server.calls());
}

#[test]
fn an_account_without_openid_connect_never_sends_a_token() {
    let server = server_taking_the_token();
    let account = plain_account(&server);
    let (mut pool, _) = pool_for("nextcloud-token-plain", &account);
    hold(&pool, &account, Auth::held("secret", Some(tokens_expiring_in(TOKEN, 3600))));
    check(&mut pool, &account);
    assert!(matches!(&answers(&pool, 1)[..], [Event::NextcloudChecked { caps: Some(_), token_user: None, .. }]));
    nothing_more(&pool);
    assert_eq!(shown(&server).0, 0);
}

#[test]
fn signing_out_never_sends_the_token() {
    let server = server_taking_the_token();
    let account = account(&server, "http://127.0.0.1:9");
    let (mut pool, creds) = pool_for("nextcloud-token-sign-out", &account);
    check(&mut pool, &account);
    answers(&pool, 1);
    pool.submit(Job::NextcloudSignOut { account: account.clone() });
    assert!(matches!(&answers(&pool, 1)[..], [Event::NextcloudSignedOut { error: None, .. }]));
    let calls = server.calls();
    let revoke = calls.iter().filter(|c| c.route() == "DELETE /ocs/v2.php/core/apppassword").collect::<Vec<_>>();
    assert_eq!(revoke.len(), 1, "{calls:?}");
    assert!(revoke[0].shows(LOGIN, APP_PASSWORD) && !revoke[0].shows_bearer(TOKEN), "{:?}", revoke[0]);
    assert_eq!(creds.get_secret(&account, &secret_name(&account)), None);
}

/// A browser sign-in against the fake issuer, to get a refresh token.
fn refresh_token_of(oidc: &FakeOidc, account: &AccountConfig) -> String {
    let mut open = |url: &str| -> std::result::Result<(), String> {
        let u = url.to_string();
        std::thread::spawn(move || {
            let _ = crate::http::get(&u, 64 * 1024);
        });
        Ok(())
    };
    let acc = AccountConfig { id: "tmp".into(), ..account.clone() };
    let _ = oidc;
    crate::oauth::oidc::oidc_sign_in(&acc, &mut open, Duration::from_secs(10))
        .map(|s| crate::oauth::clear(&s.tokens.refresh.unwrap_or_default()).to_string())
        .unwrap()
}

#[test]
fn a_token_run_out_during_a_transfer_is_not_a_refusal() {
    let oidc = start(Knobs::default());
    let server = fake_nextcloud::serve(Data::default());
    let account = account(&server, &oidc.base);
    let refresh = refresh_token_of(&oidc, &account);
    let (pool, _) = pool_for("nextcloud-token-ran-out", &account);
    let tokens = pool.nextcloud_jobs.tokens.clone();
    let refused = Arc::new(AtomicBool::new(false));
    tokens.set_accepted_for_test(&account, LOGIN, refused.clone());
    // The token the client was given runs out: the server's 401 comes after it.
    let old = Nextcloud::on(&server.base).with_token(Secret::from("old"), LOGIN, crate::oauth::now_unix() - 1, refused.clone());
    assert!(matches!(old.user_id(), Err(NextcloudError::SignIn)));
    assert!(!refused.load(Ordering::Relaxed), "a token run out is no refusal");
    // The next client takes a new one (the sign-in held one about to run out).
    hold(&pool, &account, Auth::held(&refresh, Some(tokens_expiring_in("stale", 5))));
    let next = token::client_of(&account, Arc::new(MemoryCredentials::default()), &tokens).unwrap();
    server.data.lock().unwrap().bearer = Some(oidc.access_token());
    assert_eq!(next.user_id().unwrap(), LOGIN);
    assert!(server.calls().last().unwrap().shows_bearer(&oidc.access_token()));
    assert!(!refused.load(Ordering::Relaxed));
}

#[test]
fn an_unreachable_provider_is_tried_at_most_once_a_minute() {
    // A provider that takes the connection and drops it, counting them.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = count.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            seen.fetch_add(1, Ordering::SeqCst);
            drop(stream);
        }
    });
    let server = fake_nextcloud::serve(Data::default());
    let account = account(&server, &format!("http://127.0.0.1:{port}"));
    let (pool, _) = pool_for("nextcloud-token-away", &account);
    hold(&pool, &account, Auth::held("refresh", None));
    let tokens = pool.nextcloud_jobs.tokens.clone();
    tokens.set_accepted_for_test(&account, LOGIN, Arc::default());
    let creds: Arc<dyn Credentials> = Arc::new(MemoryCredentials::default());
    creds.set_secret(&account, &secret_name(&account), APP_PASSWORD).unwrap();
    let first = token::client_of(&account, creds.clone(), &tokens).unwrap();
    let tried = count.load(Ordering::SeqCst);
    assert!(tried > 0, "the provider was tried");
    let second = token::client_of(&account, creds.clone(), &tokens).unwrap();
    assert_eq!(count.load(Ordering::SeqCst), tried, "not again within the minute");
    // Both are signed by the app password.
    for client in [first, second] {
        assert!(client.user_id().is_ok());
    }
    assert_eq!(shown(&server), (0, 2));
}

#[test]
fn an_unreachable_provider_keeps_the_accepted_user() {
    let server = server_taking_the_token();
    let account = account(&server, "http://127.0.0.1:9");
    let (mut pool, creds) = pool_for("nextcloud-token-away-keeps", &account);
    // No app password: the token is all the account has.
    creds.delete_secret(&account, &secret_name(&account));
    check(&mut pool, &account);
    assert!(matches!(&answers(&pool, 1)[..], [Event::NextcloudChecked { token_user: Some(_), .. }]));
    // The provider can't be reached for the next token: the user stays, the answer says why.
    hold(&pool, &account, Auth::held("refresh", Some(tokens_expiring_in("about-to-run-out", 5))));
    check(&mut pool, &account);
    let events = answers(&pool, 1);
    match &events[..] {
        [Event::NextcloudChecked { token_user: Some(user), error: Some(NextcloudError::Network(_)), .. }] => assert_eq!(user, LOGIN),
        other => panic!("{other:?}"),
    }
    // Nothing was turned into a refusal: once the provider is back, the token serves again.
    pool.nextcloud_jobs.tokens.forget_pause_for_test(&account);
    hold(&pool, &account, Auth::held("refresh", Some(tokens_expiring_in(TOKEN, 3600))));
    check(&mut pool, &account);
    assert!(matches!(&answers(&pool, 1)[..], [Event::NextcloudChecked { caps: Some(_), error: None, token_user: Some(_), .. }]));
}

#[test]
fn another_server_is_tried_afresh() {
    let a = server_taking_the_token();
    let b = server_taking_the_token();
    let account_a = account(&a, "http://127.0.0.1:9");
    let (mut pool, _) = pool_for("nextcloud-token-servers", &account_a);
    check(&mut pool, &account_a);
    assert!(matches!(&answers(&pool, 1)[..], [Event::NextcloudChecked { token_user: Some(_), .. }]));
    // The account's server changes: the success on A says nothing of B.
    let account_b = AccountConfig { nextcloud: Some(b.base.clone()), ..account_a.clone() };
    assert_eq!(pool.nextcloud_jobs.tokens.accepted_user(&account_b), None);
    check(&mut pool, &account_b);
    assert!(matches!(&answers(&pool, 1)[..], [Event::NextcloudChecked { token_user: Some(_), .. }]));
    assert_eq!(shown(&b).0, 2, "B saw the token tried and then used: {:?}", b.calls());
}

#[test]
fn working_offline_sends_nothing() {
    let server = server_taking_the_token();
    let account = account(&server, "http://127.0.0.1:9");
    let (mut pool, _) = pool_for("nextcloud-token-offline", &account);
    pool.submit(Job::WorkOffline { on: true });
    // Its sign-in is held for the test: offline, the token still doesn't go.
    hold(&pool, &account, Auth::held("refresh-unused", Some(tokens_expiring_in(TOKEN, 3600))));
    check(&mut pool, &account);
    let events = answers(&pool, 1);
    assert!(matches!(&events[..], [Event::NextcloudChecked { token_user: None, .. }]), "{events:?}");
    assert_eq!(shown(&server).0, 0);
}
