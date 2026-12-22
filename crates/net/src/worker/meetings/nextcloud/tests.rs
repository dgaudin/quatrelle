// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of Nextcloud's and Talk's jobs in the pool, over the fake server.

use quatrelle_model::{NextcloudCaps, TalkFields, talk_link};

use super::*;
use crate::fake_nextcloud::{self, APP_PASSWORD, Data, FLOW_TOKEN, LOGIN, PASSWORD, POLL_TOKEN, Server};

/// A poll every few milliseconds: a test doesn't wait two seconds for each.
const QUICK: Polling = Polling { every: Duration::from_millis(5), within: Duration::from_secs(30) };
/// Talk's conversations on the fake.
const ROOM: &str = "/ocs/v2.php/apps/spreed/api/v4/room";

fn fields() -> TalkFields {
    TalkFields { title: "Budget".into(), start: 1_793_610_000, end: 1_793_613_600, series: false }
}

/// The account, its server the fake, its login the fake's.
pub(super) fn account(server: &Server) -> AccountConfig {
    AccountConfig { id: "a1".into(), nextcloud: Some(server.base.clone()), nextcloud_user: Some(LOGIN.into()), ..Default::default() }
}

/// A pool whose Nextcloud clients call the fake (`http`, which `Nextcloud::new` refuses),
/// polling [`QUICK`]; and its keychain, empty.
pub(super) fn pool(name: &str) -> (Pool, Arc<MemoryCredentials>) {
    let creds = Arc::new(MemoryCredentials::default());
    let mut pool = Pool::new(crate::fake::tests_store(name), creds.clone());
    pool.nextcloud_jobs.client = Arc::new(|account: &AccountConfig, creds: Arc<dyn Credentials>| {
        Some(with_sign_in(Nextcloud::on(account.nextcloud.as_deref()?), account, &*creds))
    });
    pool.nextcloud_jobs.polling = QUICK;
    (pool, creds)
}

/// [`pool`], its keychain keeping the account's app password.
pub(super) fn signed_in(name: &str, account: &AccountConfig) -> (Pool, Arc<MemoryCredentials>) {
    let (pool, creds) = pool(name);
    creds.set_secret(account, &secret_name(account), APP_PASSWORD).unwrap();
    (pool, creds)
}

pub(super) fn answers(pool: &Pool, how_many: usize) -> Vec<Event> {
    (0..how_many).filter_map(|_| pool.wait(Duration::from_secs(10))).collect()
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// No event shows a secret: an app password, the password typed, the poll's token.
pub(super) fn shows_no_secret(events: &[Event]) {
    let seen = format!("{events:?}");
    for secret in [APP_PASSWORD, PASSWORD, POLL_TOKEN] {
        assert!(!seen.contains(secret), "{secret} in {seen}");
    }
}

#[test]
fn signing_in_keeps_the_app_password_and_says_who() {
    let server = fake_nextcloud::serve(Data { pending_polls: 2, ..Data::default() });
    let (mut pool, creds) = pool("nextcloud-sign-in");
    let account = account(&server);
    pool.submit(Job::NextcloudSignIn { account: account.clone() });
    let events = answers(&pool, 2);
    match &events[..] {
        [Event::OpenUrl { url }, Event::NextcloudSignedIn { account: id, server: at, user: Some(user), error: None }] => {
            assert_eq!(url, &format!("{}/login/v2/flow/{FLOW_TOKEN}", server.base));
            assert_eq!((id.as_str(), at.as_str(), user.as_str()), ("a1", server.base.as_str(), LOGIN));
        }
        other => panic!("{other:?}"),
    }
    shows_no_secret(&events);
    assert_eq!(creds.get_secret(&account, &secret_name(&account)).as_deref().map(String::as_str), Some(APP_PASSWORD));
    assert_eq!(server.routes(), ["POST /index.php/login/v2", "POST /login/v2/poll", "POST /login/v2/poll", "POST /login/v2/poll"]);
}

/// Cancelled, the sign-in stops polling and keeps nothing; it isn't answered: whoever
/// cancelled it knows.
#[test]
fn cancelling_stops_the_polling() {
    let server = fake_nextcloud::serve(Data { pending_polls: usize::MAX, ..Data::default() });
    let (mut pool, creds) = pool("nextcloud-cancel");
    let account = account(&server);
    pool.submit(Job::NextcloudSignIn { account: account.clone() });
    assert!(matches!(pool.wait(Duration::from_secs(10)), Some(Event::OpenUrl { .. })));
    wait_until("polls", || server.routes().len() >= 3);
    let flag = pool.nextcloud_jobs.sign_ins.get("a1").cloned().unwrap();
    pool.submit(Job::NextcloudCancelSignIn { account: "a1".into() });
    // The sign-in's thread held the other handle on its flag: it has ended.
    wait_until("the sign-in's end", || Arc::strong_count(&flag) == 1);
    let polled = server.routes().len();
    std::thread::sleep(QUICK.every * 20);
    assert_eq!(server.routes().len(), polled, "polled after it was cancelled");
    assert_eq!(pool.wait(Duration::from_millis(50)), None);
    assert_eq!(creds.get_secret(&account, &secret_name(&account)), None);
}

/// Twenty minutes in production: the sign-in left undone in the browser ends, and says so.
#[test]
fn a_sign_in_left_undone_ends_in_time() {
    let server = fake_nextcloud::serve(Data { pending_polls: usize::MAX, ..Data::default() });
    let (mut pool, creds) = pool("nextcloud-sign-in-late");
    pool.nextcloud_jobs.polling = Polling { within: Duration::from_millis(50), ..QUICK };
    let account = account(&server);
    pool.submit(Job::NextcloudSignIn { account: account.clone() });
    match &answers(&pool, 2)[..] {
        [Event::OpenUrl { .. }, Event::NextcloudSignedIn { user: None, error: Some(NextcloudError::Failed(why)), .. }] => {
            assert!(why.contains("in time"), "{why}")
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(creds.get_secret(&account, &secret_name(&account)), None);
}

/// A sign-in whose end names another server keeps nothing.
#[test]
fn a_sign_in_elsewhere_keeps_nothing() {
    let login_server = fake_nextcloud::LoginServer { server: Some("https://cloud.elsewhere.example".into()), ..Default::default() };
    let server = fake_nextcloud::serve(Data { login_server, ..Data::default() });
    let (mut pool, creds) = pool("nextcloud-sign-in-elsewhere");
    let account = account(&server);
    pool.submit(Job::NextcloudSignIn { account: account.clone() });
    let events = answers(&pool, 2);
    assert!(
        matches!(&events[..], [Event::OpenUrl { .. }, Event::NextcloudSignedIn { user: None, error: Some(NextcloudError::Failed(_)), .. }]),
        "{events:?}"
    );
    shows_no_secret(&events);
    assert!(creds.is_empty());
}

/// The password typed is exchanged for an app password, and only that is kept; it shows in
/// neither the job nor any event.
#[test]
fn the_typed_password_is_never_kept() {
    let server = fake_nextcloud::serve(Data::default());
    let (mut pool, creds) = pool("nextcloud-typed");
    let account = AccountConfig { nextcloud_user: None, ..account(&server) };
    let job = Job::NextcloudSignInPassword { account, login: format!(" {LOGIN} "), password: Secret::from(PASSWORD) };
    assert!(!format!("{job:?}").contains(PASSWORD));
    pool.submit(job);
    let events = answers(&pool, 1);
    assert!(matches!(&events[..], [Event::NextcloudSignedIn { user: Some(user), error: None, .. }] if user == LOGIN), "{events:?}");
    shows_no_secret(&events);
    let kept = creds.entries();
    assert_eq!(kept, HashMap::from([(format!("a1|nextcloud {}", server.base), APP_PASSWORD.to_string())]));
    assert_eq!(server.routes(), ["GET /ocs/v2.php/core/getapppassword"]);
}

/// Revoked at the server, then forgotten here, whatever the server said; what it said is told.
#[test]
fn signing_out_revokes_then_forgets_even_if_refused() {
    for refused in [false, true] {
        let server = fake_nextcloud::serve(Data { revoked: refused, ..Data::default() });
        let account = account(&server);
        let (mut pool, creds) = signed_in(&format!("nextcloud-sign-out-{refused}"), &account);
        pool.submit(Job::NextcloudSignOut { account: account.clone() });
        let events = answers(&pool, 1);
        match &events[..] {
            [Event::NextcloudSignedOut { account: id, error }] => {
                assert_eq!((id.as_str(), error), ("a1", &refused.then_some(NextcloudError::SignIn)))
            }
            other => panic!("{other:?}"),
        }
        shows_no_secret(&events);
        assert_eq!(server.routes(), ["DELETE /ocs/v2.php/core/apppassword"]);
        assert!(server.data.lock().unwrap().revoked);
        assert_eq!(creds.get_secret(&account, &secret_name(&account)), None);
    }
}

/// The server is asked what it offers only once signed in.
#[test]
fn checking_asks_what_the_server_offers_once_signed_in() {
    let server = fake_nextcloud::serve(Data::default());
    let account = account(&server);
    let (mut pool, creds) = pool("nextcloud-check");
    pool.submit(Job::NextcloudCheck { account: account.clone() });
    assert_eq!(answers(&pool, 1), [Event::NextcloudChecked { account: "a1".into(), caps: None, error: None, token_user: None }]);
    creds.set_secret(&account, &secret_name(&account), APP_PASSWORD).unwrap();
    pool.submit(Job::NextcloudCheck { account });
    let caps = NextcloudCaps { talk: true, event_rooms: true, invite_groups: true, user_status: true, ..Default::default() };
    assert_eq!(answers(&pool, 1), [Event::NextcloudChecked { account: "a1".into(), caps: Some(caps), error: None, token_user: None }]);
    assert_eq!(server.routes(), ["GET /status.php", "GET /status.php", "GET /ocs/v2.php/cloud/capabilities"]);
    assert_eq!(server.calls()[2].header("Authorization"), Some("Basic <redacted>"));
}

/// The rename and the delete go before the creation has answered: only their order on the
/// one thread makes the conversation there for them.
#[test]
fn talk_jobs_run_in_order_on_one_thread() {
    let server = fake_nextcloud::serve(Data::default());
    let account = account(&server);
    let (mut pool, _) = signed_in("nextcloud-talk-order", &account);
    let after = TalkFields { title: "Budget, moved".into(), start: fields().start + 3600, end: fields().end + 3600, series: false };
    // The fake's first conversation.
    let link = talk_link(&server.base, "r0000001");
    pool.submit(Job::TalkCreate { ask: 7, account: account.clone(), fields: fields(), event_room: true });
    pool.submit(Job::TalkUpdate { account: account.clone(), link: link.clone(), before: fields(), after });
    pool.submit(Job::TalkDelete { account, link: link.clone() });
    let events = answers(&pool, 3);
    match &events[..] {
        [
            Event::TalkCreated { ask: 7, meeting: Some(made), error: None },
            Event::TalkUpdated { link: updated, error: None },
            Event::TalkDeleted { link: deleted, error: None },
        ] => assert_eq!((&made.link, updated, deleted), (&link, &link, &link)),
        other => panic!("{other:?}"),
    }
    shows_no_secret(&events);
    let room = format!("{ROOM}/r0000001");
    assert_eq!(server.routes(), [format!("POST {ROOM}"), format!("DELETE {room}/object"), format!("PUT {room}"), format!("DELETE {room}")]);
    assert!(server.data.lock().unwrap().rooms.is_empty());
}

/// Talk's conversations aren't there (404): the server has no Talk, said as such.
#[test]
fn a_server_without_talk_says_so() {
    let server = fake_nextcloud::serve(Data { no_talk: true, ..Data::default() });
    let account = account(&server);
    let (mut pool, _) = signed_in("nextcloud-no-talk", &account);
    pool.submit(Job::TalkCreate { ask: 7, account, fields: fields(), event_room: true });
    assert_eq!(answers(&pool, 1), [Event::TalkCreated { ask: 7, meeting: None, error: Some(NextcloudError::NoTalk) }]);
}

/// No app password, or one without the login it goes with: nothing is sent.
#[test]
fn without_an_app_password_talk_jobs_answer_sign_in() {
    let server = fake_nextcloud::serve(Data::default());
    let (mut pool, creds) = pool("nextcloud-talk-signed-out");
    let link = talk_link(&server.base, "r0000001");
    let no_login = AccountConfig { id: "a2".into(), nextcloud_user: None, ..account(&server) };
    creds.set_secret(&no_login, &secret_name(&no_login), APP_PASSWORD).unwrap();
    for account in [account(&server), no_login] {
        pool.submit(Job::TalkCreate { ask: 7, account: account.clone(), fields: fields(), event_room: true });
        pool.submit(Job::TalkUpdate { account: account.clone(), link: link.clone(), before: fields(), after: fields() });
        pool.submit(Job::TalkDelete { account, link: link.clone() });
        let sign_in = Some(NextcloudError::SignIn);
        match &answers(&pool, 3)[..] {
            [
                Event::TalkCreated { ask: 7, meeting: None, error: created },
                Event::TalkUpdated { error: updated, .. },
                Event::TalkDeleted { error: deleted, .. },
            ] => assert_eq!([created, updated, deleted], [&sign_in, &sign_in, &sign_in]),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(server.routes(), Vec::<String>::new());
}

/// A conversation on another server than the account's (a stranger's invitation, a server
/// changed since): nothing is sent, to either.
#[test]
fn a_link_on_another_server_sends_nothing() {
    let server = fake_nextcloud::serve(Data::default());
    let account = account(&server);
    let (mut pool, _) = signed_in("nextcloud-talk-elsewhere", &account);
    for link in ["https://cloud.elsewhere.example/index.php/call/r0000001", "http://127.0.0.1:1/index.php/call/r0000001"] {
        pool.submit(Job::TalkDelete { account: account.clone(), link: link.into() });
        let events = answers(&pool, 1);
        assert!(matches!(&events[..], [Event::TalkDeleted { error: Some(NextcloudError::Failed(_)), .. }]), "{events:?}");
    }
    assert_eq!(server.routes(), Vec::<String>::new());
}

/// With no thread to run them (the system out of threads), every job is still answered, and
/// a sign-out still forgets the app password.
#[test]
fn without_a_thread_every_job_is_answered() {
    let server = fake_nextcloud::serve(Data::default());
    let account = account(&server);
    let (mut pool, creds) = signed_in("nextcloud-no-thread", &account);
    pool.no_threads = true;
    pool.submit(Job::NextcloudSignIn { account: account.clone() });
    pool.submit(Job::TalkCreate { ask: 7, account: account.clone(), fields: fields(), event_room: true });
    pool.submit(Job::NextcloudSignOut { account: account.clone() });
    match &answers(&pool, 3)[..] {
        [
            Event::NextcloudSignedIn { user: None, error: Some(NextcloudError::Failed(_)), .. },
            Event::TalkCreated { ask: 7, meeting: None, error: Some(NextcloudError::Failed(_)) },
            Event::NextcloudSignedOut { error: Some(NextcloudError::Failed(_)), .. },
        ] => {}
        other => panic!("{other:?}"),
    }
    assert_eq!(creds.get_secret(&account, &secret_name(&account)), None);
    assert_eq!(server.routes(), Vec::<String>::new());
}

/// A keychain that keeps nothing (locked, or none on the system).
struct Refusing;

impl Credentials for Refusing {
    fn get(&self, _: &AccountConfig) -> Option<quatrelle_model::job::Zeroizing<String>> {
        None
    }
    fn set(&self, _: &AccountConfig, _: &str) -> std::result::Result<(), String> {
        Err("locked".into())
    }
    fn delete(&self, _: &AccountConfig) {}
    fn get_smtp(&self, _: &AccountConfig) -> Option<quatrelle_model::job::Zeroizing<String>> {
        None
    }
    fn set_smtp(&self, _: &AccountConfig, _: &str) -> std::result::Result<(), String> {
        Err("locked".into())
    }
    fn delete_smtp(&self, _: &AccountConfig) {}
}

/// A 403 to the exchange from a proxy or a firewall in front of Nextcloud: the password typed
/// (the directory's) is never kept.
#[test]
fn a_403_from_a_proxy_keeps_nothing() {
    let server = fake_nextcloud::serve(Data::default());
    server.data.lock().unwrap().next.push_back((403, "<html><body>Forbidden</body></html>".into()));
    let (mut pool, creds) = pool("nextcloud-typed-403");
    let account = AccountConfig { nextcloud_user: None, ..account(&server) };
    pool.submit(Job::NextcloudSignInPassword { account, login: LOGIN.into(), password: Secret::from(PASSWORD) });
    let events = answers(&pool, 1);
    assert!(matches!(&events[..], [Event::NextcloudSignedIn { user: None, error: Some(_), .. }]), "{events:?}");
    shows_no_secret(&events);
    assert!(creds.is_empty(), "kept: the typed password");
}

/// The connection cut a few times while the browser is open (Wi-Fi, a proxy restarting): the
/// sign-in waits through five in a row, and ends at the sixth.
#[test]
fn a_few_cuts_while_polling_are_waited_through() {
    for (cuts, signs_in) in [(5, true), (6, false)] {
        let server = fake_nextcloud::serve(Data { dropped_polls: cuts, ..Data::default() });
        let (mut pool, creds) = pool(&format!("nextcloud-cuts-{cuts}"));
        let account = account(&server);
        pool.submit(Job::NextcloudSignIn { account: account.clone() });
        match &answers(&pool, 2)[..] {
            [Event::OpenUrl { .. }, Event::NextcloudSignedIn { user, error, .. }] if signs_in => {
                assert_eq!((user.as_deref(), error), (Some(LOGIN), &None))
            }
            [Event::OpenUrl { .. }, Event::NextcloudSignedIn { user: None, error: Some(NextcloudError::Network(_)), .. }] if !signs_in => {}
            other => panic!("{cuts} cuts: {other:?}"),
        }
        assert_eq!(creds.get_secret(&account, &secret_name(&account)).is_some(), signs_in);
    }
}

/// A cancel (or another sign-in, a sign-out) that comes as the sign-in's answer is on its way:
/// nothing is kept, and the app password it brought is revoked at once: nobody holds it.
#[test]
fn a_cancel_crossing_the_answer_keeps_nothing() {
    let stop = Arc::new(AtomicBool::new(false));
    let server = fake_nextcloud::serve(Data { on_signed_in: Some(stop.clone()), ..Data::default() });
    let creds = MemoryCredentials::default();
    let answer = by_browser(&account(&server), &creds, &Nextcloud::on(&server.base), &mut |_| {}, QUICK, &stop);
    assert!(answer.is_none());
    assert!(creds.is_empty());
    assert!(server.data.lock().unwrap().revoked, "{:?}", server.routes());
}

/// A new sign-in replaces the app password before it, which is revoked at the server; one the
/// keychain can't keep is revoked too. A password typed is never revoked: it is the user's.
#[test]
fn an_app_password_replaced_or_not_kept_is_revoked() {
    // The browser, then a typed password, over an app password kept before.
    for typed in [false, true] {
        let server = fake_nextcloud::serve(Data::default());
        let account = account(&server);
        let creds = MemoryCredentials::default();
        creds.set_secret(&account, &secret_name(&account), "old-app-pass-3c1d").unwrap();
        let nextcloud = Nextcloud::on(&server.base);
        let answer = if typed {
            by_password(&account, &creds, &nextcloud, LOGIN, &Secret::from(PASSWORD))
        } else {
            by_browser(&account, &creds, &nextcloud, &mut |_| {}, QUICK, &AtomicBool::new(false)).unwrap()
        };
        assert_eq!(answer.as_deref(), Ok(LOGIN));
        assert_eq!(creds.get_secret(&account, &secret_name(&account)).as_deref().map(String::as_str), Some(APP_PASSWORD));
        assert_eq!(server.routes().last().map(String::as_str), Some("DELETE /ocs/v2.php/core/apppassword"), "typed: {typed}");
        assert!(!server.data.lock().unwrap().revoked, "the new one revoked");
    }
    // The keychain refuses: what the server gave is revoked, and the sign-in fails.
    for typed in [false, true] {
        let server = fake_nextcloud::serve(Data::default());
        let nextcloud = Nextcloud::on(&server.base);
        let answer = if typed {
            by_password(&account(&server), &Refusing, &nextcloud, LOGIN, &Secret::from(PASSWORD))
        } else {
            by_browser(&account(&server), &Refusing, &nextcloud, &mut |_| {}, QUICK, &AtomicBool::new(false)).unwrap()
        };
        assert!(matches!(answer, Err(NextcloudError::Failed(_))), "{answer:?}");
        assert!(server.data.lock().unwrap().revoked, "typed: {typed}: {:?}", server.routes());
    }
    // An app password typed as it is, that the keychain can't keep: left alone.
    let server = fake_nextcloud::serve(Data::default());
    let answer = by_password(&account(&server), &Refusing, &Nextcloud::on(&server.base), LOGIN, &Secret::from(APP_PASSWORD));
    assert!(answer.is_err());
    assert!(!server.data.lock().unwrap().revoked);
}

/// The account moved from server A to server B and signed in there; then the sign-in it had
/// started on A ends, late, and is undone by a sign-out with A's settings. That sign-out finds
/// nothing of A's kept: B's app password is never shown to A, and B keeps it.
#[test]
fn undoing_a_sign_in_on_another_server_leaves_this_ones_alone() {
    let (a, b) = (fake_nextcloud::serve(Data::default()), fake_nextcloud::serve(Data::default()));
    let (mut pool, _creds) = pool("nextcloud-two-servers");
    let on_b = account(&b);
    pool.submit(Job::NextcloudSignInPassword {
        account: AccountConfig { nextcloud_user: None, ..on_b.clone() },
        login: LOGIN.into(),
        password: Secret::from(PASSWORD),
    });
    let events = answers(&pool, 1);
    assert!(matches!(&events[..], [Event::NextcloudSignedIn { error: None, .. }]), "{events:?}");
    // The engine's undoing: A's settings, the login of the sign-in it undoes.
    pool.submit(Job::NextcloudSignOut { account: AccountConfig { nextcloud: Some(a.base.clone()), ..on_b.clone() } });
    let events = answers(&pool, 1);
    assert!(matches!(&events[..], [Event::NextcloudSignedOut { error: None, .. }]), "{events:?}");
    assert!(!a.calls().iter().any(|c| c.shows(LOGIN, APP_PASSWORD)), "B's app password shown to A: {:?}", a.routes());
    assert!(a.routes().is_empty(), "nothing of A's kept, nothing to revoke there: {:?}", a.routes());
    // B still signed in: it is asked what it offers.
    pool.submit(Job::NextcloudCheck { account: on_b });
    let events = answers(&pool, 1);
    assert!(matches!(&events[..], [Event::NextcloudChecked { caps: Some(_), error: None, .. }]), "{events:?}");
}
