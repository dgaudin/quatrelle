// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A browser sign-in begun again while the page of one before it is still open: whichever page is
//! finished signs the account in, and the other's end says nothing of it.

use std::io::{Read as _, Write as _};

use super::*;
use crate::worker::MemoryCredentials;

/// The provider `id`, whose token endpoint takes `codes` sign-ins.
fn provider(id: &str, codes: usize, scope: &str) {
    let body = r#"{"access_token":"t1","refresh_token":"r1","expires_in":3600}"#;
    let answer = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    let (base, _) = crate::http::tests::serve(vec![answer.into_bytes(); codes]);
    let mut p = crate::oauth::tests::local(&format!("{base}/token"));
    (p.id, p.scope) = (id.into(), scope.into());
    crate::oauth::TEST_PROVIDERS.lock().unwrap().push(p);
}

fn account(provider: &str) -> AccountConfig {
    AccountConfig { id: "a1".into(), email: "zoe@x.example".into(), oauth: Some(provider.into()), ..Default::default() }
}

fn pool(name: &str) -> (Pool, Arc<MemoryCredentials>) {
    let creds = Arc::new(MemoryCredentials::default());
    (Pool::new(crate::fake::store(name), creds.clone()), creds)
}

fn until(pool: &Pool, what: &str, f: impl Fn(&Event) -> bool) -> Event {
    let end = Instant::now() + Duration::from_secs(20);
    let mut seen = Vec::new();
    while Instant::now() < end {
        match pool.wait(Duration::from_millis(100)) {
            Some(e) if f(&e) => return e,
            e => seen.extend(e),
        }
    }
    panic!("never: {what}; saw {seen:?}");
}

/// The page a sign-in to `account` opens.
fn page(pool: &mut Pool, account: &AccountConfig) -> String {
    pool.submit(Job::SignIn { account: account.clone() });
    match until(pool, "the page", |e| matches!(e, Event::OpenUrl { .. })) {
        Event::OpenUrl { url } => url,
        other => panic!("{other:?}"),
    }
}

/// The browser comes back from `page` with `answer` (`code=…`, or `error=…`), and has been told.
fn land(page: &str, answer: &str) {
    let get = |k: &str| crate::oauth::unpct(page.split(&format!("{k}=")).nth(1).and_then(|v| v.split('&').next()).unwrap_or_default());
    let host = get("redirect_uri").trim_start_matches("http://").trim_end_matches('/').to_string();
    let mut c = std::net::TcpStream::connect(&host).unwrap();
    write!(c, "GET /?{answer}&state={} HTTP/1.1\r\nHost: {host}\r\n\r\n", get("state")).unwrap();
    let mut told = String::new();
    c.read_to_string(&mut told).unwrap();
}

/// What's said in the next second and a half: enough for a page that has landed.
fn said_next(pool: &Pool) -> Vec<Event> {
    let end = Instant::now() + Duration::from_millis(1500);
    let mut said = Vec::new();
    while Instant::now() < end {
        said.extend(pool.wait(Duration::from_millis(50)));
    }
    said
}

fn signed_in(e: &Event) -> bool {
    matches!(e, Event::SignedIn { .. })
}

fn asked_again(e: &Event) -> bool {
    matches!(e, Event::Status { status: SyncStatus::NeedsPassword { .. }, .. })
}

/// A sign-in begun again and finished: the page before it, cancelled (or out of time), said the
/// account, signed in and at work, needed signing in again.
#[test]
fn an_older_page_refused_says_nothing_of_an_account_signed_in_since() {
    provider("twice-newer", 1, "mail");
    let (mut pool, _) = pool("sign-in-twice-newer");
    let account = account("twice-newer");
    let (older, newer) = (page(&mut pool, &account), page(&mut pool, &account));
    land(&newer, "code=c");
    until(&pool, "signed in", signed_in);
    land(&older, "error=access_denied");
    let said = said_next(&pool);
    assert!(!said.iter().any(asked_again), "{said:?}");
}

/// The page finished may be the one before: it signs the account in as well, and the newer one
/// left open says nothing after it.
#[test]
fn the_older_page_signs_in_too() {
    provider("twice-older", 1, "mail");
    let (mut pool, creds) = pool("sign-in-twice-older");
    let account = account("twice-older");
    let (older, newer) = (page(&mut pool, &account), page(&mut pool, &account));
    land(&older, "code=c");
    until(&pool, "signed in", signed_in);
    assert_eq!(creds.get(&account).as_deref().map(String::as_str), Some("r1"));
    land(&newer, "error=access_denied");
    let said = said_next(&pool);
    assert!(!said.iter().any(asked_again), "{said:?}");
}

/// While the newer page waits, the older one's end isn't the sign-in's; the newer one refused is
/// said, and so is one begun after the account had signed in.
#[test]
fn the_newest_page_refused_is_said() {
    provider("twice-refused", 1, "mail");
    let (mut pool, _) = pool("sign-in-twice-refused");
    let account = account("twice-refused");
    let (older, newer) = (page(&mut pool, &account), page(&mut pool, &account));
    land(&older, "error=access_denied");
    let said = said_next(&pool);
    assert!(!said.iter().any(asked_again), "the newer still waits: {said:?}");
    land(&newer, "error=access_denied");
    until(&pool, "the refusal", asked_again);
    let again = page(&mut pool, &account);
    land(&again, "code=c");
    until(&pool, "signed in", signed_in);
    let later = page(&mut pool, &account);
    land(&later, "error=access_denied");
    until(&pool, "the later refusal", asked_again);
}

/// An older page refused with Microsoft To Do's permission opens no other page once the account
/// is signed in.
#[test]
fn an_older_page_refused_opens_no_other() {
    provider("twice-to-do", 1, "mail https://graph.microsoft.com/Tasks.ReadWrite");
    let (mut pool, _) = pool("sign-in-twice-to-do");
    let account = account("twice-to-do");
    let (older, newer) = (page(&mut pool, &account), page(&mut pool, &account));
    land(&newer, "code=c");
    until(&pool, "signed in", signed_in);
    land(&older, "error=consent_required");
    let said = said_next(&pool);
    assert!(!said.iter().any(|e| matches!(e, Event::OpenUrl { .. }) || asked_again(e)), "{said:?}");
}

/// The same through an account's own OpenID Connect issuer, whose sign-in refused with the lasting
/// permission is asked again without it.
#[test]
fn an_older_page_of_an_openid_connect_sign_in_says_nothing_either() {
    let issuer = crate::fakes::fake_oidc::start(Default::default());
    let (mut pool, _) = pool("sign-in-twice-oidc");
    let account = AccountConfig {
        id: "a1".into(),
        email: crate::fakes::fake_oidc::EMAIL.into(),
        oauth: Some("oidc".into()),
        oidc_issuer: Some(format!("{}/realms/demo", issuer.base)),
        oidc_client_id: Some(crate::fakes::fake_oidc::CLIENT.into()),
        ..Default::default()
    };
    let (older, newer) = (page(&mut pool, &account), page(&mut pool, &account));
    // The browser goes to the issuer's page, which sends it back with a code.
    crate::http::get(&newer, 100_000).unwrap();
    until(&pool, "signed in", signed_in);
    land(&older, "error=access_denied");
    let said = said_next(&pool);
    assert!(!said.iter().any(|e| matches!(e, Event::OpenUrl { .. }) || asked_again(e)), "{said:?}");
}

/// An account checked, then added: the page its check opened is the only one, and the sign-in it
/// made is the one kept. Signed in again later, or added after another check was left, it's asked.
#[test]
fn an_account_checked_is_added_with_no_second_page() {
    let issuer = crate::fakes::fake_oidc::start(Default::default());
    let (mut pool, creds) = pool("sign-in-checked");
    let checked = AccountConfig {
        email: crate::fakes::fake_oidc::EMAIL.into(),
        username: crate::fakes::fake_oidc::EMAIL.into(),
        oauth: Some("oidc".into()),
        oidc_issuer: Some(format!("{}/realms/demo", issuer.base)),
        oidc_client_id: Some(crate::fakes::fake_oidc::CLIENT.into()),
        // (No server there: that's said, and the account may be added all the same.)
        ews: Some("https://127.0.0.1:9/EWS/Exchange.asmx".into()),
        ..Default::default()
    };
    let check = |pool: &mut Pool, n: u64| {
        pool.submit(Job::CheckAccount { check: n, account: checked.clone(), password: None, smtp_password: None });
        let Event::OpenUrl { url } = until(pool, "the page", |e| matches!(e, Event::OpenUrl { .. })) else { panic!("a page") };
        crate::http::get(&url, 100_000).unwrap();
        until(pool, "checked", |e| matches!(e, Event::AccountChecked { check, .. } if *check == n));
    };
    let added = AccountConfig { id: "a1".into(), ..checked.clone() };
    let asked = |e: &Event| matches!(e, Event::OpenUrl { .. });
    let sign_in = |pool: &mut Pool| {
        pool.submit(Job::SignIn { account: added.clone() });
        until(pool, "signed in, or a page", |e| signed_in(e) || asked(e))
    };
    check(&mut pool, 1);
    assert!(signed_in(&sign_in(&mut pool)), "with no other page");
    assert!(creds.get(&added).is_some_and(|t| !t.is_empty()), "its lasting sign-in is kept");
    assert!(asked(&sign_in(&mut pool)), "it served once");
    check(&mut pool, 2);
    pool.submit(Job::StopCheck { check: 2 });
    assert!(asked(&sign_in(&mut pool)), "a check left leaves nothing");
    // An account already here, its settings checked then saved: it starts with that sign-in too.
    creds.delete(&added);
    check(&mut pool, 3);
    pool.submit(Job::Start { account: added.clone(), password: None });
    let next = until(&pool, "signed in, a page, or a password asked for", |e| signed_in(e) || asked(e) || asked_again(e));
    assert!(signed_in(&next), "{next:?}");
}

/// A page finished after its account was removed signs nothing in: its token would stay in the
/// keychain, for an account that is no more.
#[test]
fn a_page_finished_after_its_account_went_keeps_no_token() {
    provider("gone-meanwhile", 1, "mail");
    let (mut pool, creds) = pool("sign-in-gone");
    let account = account("gone-meanwhile");
    pool.offline = true; // (known, and nothing connects)
    pool.submit(Job::Start { account: account.clone(), password: None });
    let open = page(&mut pool, &account);
    pool.submit(Job::Remove { account: account.id.clone() });
    land(&open, "code=c");
    let said = said_next(&pool);
    assert!(!said.iter().any(|e| signed_in(e) || asked_again(e)), "{said:?}");
    assert!(creds.get(&account).is_none());
}
