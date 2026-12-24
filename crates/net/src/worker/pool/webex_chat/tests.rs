// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of Webex's chat in the pool: its worker started and ended, and what becomes of the copy.

use quatrelle_model::pim::teams::{NotCreated, OutState, Unsent};
use quatrelle_model::pim::webex::{DirectTo, NewText};

use super::*;
use crate::fake_webex::Chat;
use crate::webex::access::locked;
use crate::webex::chat::store_name;
use crate::webex::chat::tests::{account, me, packed, serving, signed_in};

/// A pool whose chat is the fake's.
fn pool(name: &str) -> (Pool, crate::fake_webex::Server) {
    let server = serving(Chat::new(serde_json::json!({"id": me().id})));
    let mut pool = Pool::new(packed(name), Arc::new(MemoryCredentials::default()));
    pool.webex_chat.api.clone_from(&server.base);
    pool.webex_access = signed_in(&server);
    (pool, server)
}

fn start(run: u64, me: WebexMe) -> Job {
    Job::WebexChat { job: Asked::Start { run, client_id: "C1".into(), me } }
}

fn stop(me: WebexMe, forget: bool) -> Job {
    Job::WebexChat { job: Asked::Stop { me, forget } }
}

/// The next event of the chat: the start it is of, and what it says.
fn next(pool: &Pool) -> (u64, Said) {
    match pool.wait(Duration::from_secs(60)) {
        Some(Event::WebexChat { run, event }) => (run, event),
        other => panic!("{other:?}"),
    }
}

/// The next answer to a search, whatever else is said before it.
fn answer(pool: &Pool) -> (u64, Said) {
    loop {
        let (run, event) = next(pool);
        if matches!(event, Said::People { .. }) {
            return (run, event);
        }
    }
}

/// Whether the copy kept for `me` is there, once what is under way has let go of it.
fn kept(pool: &mut Pool, me: &WebexMe) -> bool {
    let lock = pool.webex_chat.lock(me);
    let _free = lock.lock().unwrap();
    pool.store.data_file(&store_name(me)).is_some_and(|f| f.exists())
}

fn other() -> WebexMe {
    WebexMe { id: "S2FyaW0".into(), name: "Karim Exemple".into(), ..me() }
}

/// Nothing runs until asked, and whoever waits for an answer has one all the same.
#[test]
fn a_job_without_a_worker_is_answered_not_now() {
    let (mut pool, server) = pool("webex-chat-none");
    let to = DirectTo::Address("bruno@studio.example".into());
    pool.submit(Job::WebexChat { job: Asked::Open { chat: Some("R".into()), focused: true } });
    pool.submit(Job::WebexChat { job: Asked::StartDirect { local: "webex-1".into(), to, text: NewText::default() } });
    assert_eq!(next(&pool), (0, Said::Started { local: "webex-1".into(), result: Err(NotCreated::Offline) }));
    assert!(pool.webex_chat.handle.is_none());
    assert_eq!(server.data.lock().unwrap().calls, [""; 0]);
}

#[test]
fn a_worker_goes_on_for_the_same_person_and_says_each_start() {
    let (mut pool, _server) = pool("webex-chat-again");
    let ask = |ask| Job::WebexChat { job: Asked::People { ask, query: "an".into() } };
    for (run, n) in [(1, 7), (2, 8)] {
        pool.submit(start(run, me()));
        pool.submit(ask(n));
        assert_eq!(answer(&pool), (run, Said::People { ask: n, people: vec![], failed: false }));
    }
    pool.submit(stop(me(), false));
    assert!(kept(&mut pool, &me()), "switched off, the copy stays");
}

/// The sign-in is held by whoever renews it, for as long as Webex takes to answer: the window's thread,
/// which starts the chat, doesn't wait for that.
#[test]
fn a_start_waits_for_no_renewal() {
    let (mut pool, _server) = pool("webex-chat-renewal");
    let access = pool.webex_access.clone();
    let ((held, is_held), (started, is_started)) = (mpsc::channel(), mpsc::channel());
    let renewal = std::thread::spawn(move || {
        let _held = locked(&access);
        held.send(()).unwrap();
        is_started.recv_timeout(Duration::from_secs(60)).is_ok()
    });
    is_held.recv().unwrap();
    pool.submit(start(1, me()));
    let _ = started.send(());
    assert!(renewal.join().unwrap(), "it started before the renewal ended");
    pool.submit(Job::WebexChat { job: Asked::People { ask: 7, query: "an".into() } });
    assert_eq!(answer(&pool), (1, Said::People { ask: 7, people: vec![], failed: false }));
}

/// Working offline as it starts: not even whose sign-in it is is asked.
#[test]
fn a_start_offline_asks_nothing() {
    let (mut pool, server) = pool("webex-chat-offline");
    pool.submit(Job::WorkOffline { on: true });
    pool.submit(start(1, me()));
    pool.submit(Job::WebexChat { job: Asked::People { ask: 7, query: "an".into() } });
    assert_eq!(answer(&pool), (1, Said::People { ask: 7, people: vec![], failed: true }));
    assert_eq!(server.data.lock().unwrap().calls, [""; 0]);
}

/// The copy can't be opened: it is said, whoever hands something over is told so (a message that it wasn't
/// kept, so that its writer has it still), and the next start tries again.
#[test]
fn a_copy_that_cant_be_opened_loses_nothing_written() {
    let (mut pool, _server) = pool("webex-chat-closed");
    // A file is where the folder of the data files should be.
    let folder = pool.store.data_files_dir().unwrap();
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::write(&folder, b"").unwrap();
    pool.submit(start(1, me()));
    let send = |local: &str| Asked::Send { chat: "R".into(), local: local.into(), text: NewText::default(), reply_to: None, file: None };
    pool.submit(Job::WebexChat { job: send("webex-1") });
    let to = DirectTo::Address("bruno@studio.example".into());
    pool.submit(Job::WebexChat { job: Asked::StartDirect { local: "webex-2".into(), to, text: NewText::default() } });
    let said = next(&pool);
    assert!(matches!(said, (1, Said::Status { status: Status::Failed { .. }, .. })), "{said:?}");
    let (run, Said::Outbox { outgoing, .. }) = next(&pool) else { panic!("the message has no answer") };
    let not_kept = OutState::NotSent { reason: Unsent::NotKept, code: None };
    assert_eq!((run, outgoing.len(), outgoing[0].local.as_str(), &outgoing[0].state), (1, 1, "webex-1", &not_kept));
    assert_eq!(next(&pool), (1, Said::Started { local: "webex-2".into(), result: Err(NotCreated::Offline) }));
    std::fs::remove_file(&folder).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    pool.submit(start(2, me()));
    pool.submit(Job::WebexChat { job: Asked::People { ask: 7, query: "an".into() } });
    assert_eq!(answer(&pool), (2, Said::People { ask: 7, people: vec![], failed: false }));
    pool.submit(stop(me(), true));
}

/// Hostile settings: no worker, no copy, and it is said.
#[test]
fn a_start_for_no_one_starts_nothing() {
    let (mut pool, _server) = pool("webex-chat-no-one");
    pool.submit(start(3, WebexMe { id: "../x".into(), ..me() }));
    assert_eq!(next(&pool), (3, Said::Status { status: Status::SignInAgain, again: None }));
    assert!(pool.webex_chat.handle.is_none());
}

/// Signed out, or in as someone else, the copy goes: with its worker, after it, or without one.
#[test]
fn a_copy_is_deleted_whether_its_worker_runs_or_not() {
    let (mut pool, _server) = pool("webex-chat-forget");
    let ready = |pool: &mut Pool, run, who: WebexMe| {
        pool.submit(start(run, who));
        pool.submit(Job::WebexChat { job: Asked::People { ask: run, query: String::new() } });
        assert_eq!(answer(pool).0, run);
    };
    ready(&mut pool, 1, me());
    pool.submit(stop(me(), true));
    assert!(!kept(&mut pool, &me()), "by its worker");

    ready(&mut pool, 2, me());
    pool.submit(stop(me(), false));
    pool.submit(stop(me(), true));
    assert!(gone(&mut pool, &me()), "after its worker");

    // Someone else signs in: the copy of the one before stays until it is said to go.
    ready(&mut pool, 3, me());
    ready(&mut pool, 4, other());
    assert!(pool.store.data_file(&store_name(&me())).is_some_and(|f| f.exists()));
    pool.submit(stop(me(), true));
    assert!(gone(&mut pool, &me()));
    // The other's stays, and goes on.
    pool.submit(Job::WebexChat { job: Asked::People { ask: 5, query: String::new() } });
    assert_eq!(answer(&pool).0, 4);
    assert!(pool.store.data_file(&store_name(&other())).is_some_and(|f| f.exists()));
}

/// Whether the copy is gone in the end, whichever thread comes first.
fn gone(pool: &mut Pool, me: &WebexMe) -> bool {
    (0..600).any(|_| {
        std::thread::sleep(Duration::from_millis(100));
        !kept(pool, me)
    })
}

/// The engine and the pool, on their threads: the messaging starts with the settings kept, a message goes
/// once, and signing out right after another is written leaves neither a copy nor a message to send.
#[test]
fn the_engine_and_the_pool_work_together() {
    use quatrelle_engine::Session;
    use quatrelle_model::dates::Clock;
    use serde_json::json;

    let server = serving(account(2));
    let store = packed("webex-chat-engine");
    let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    pool.webex_chat.api.clone_from(&server.base);
    pool.webex_access = signed_in(&server);
    let mut s = Session::open(Some(store), Clock::new(1_793_000_000, 0));
    s.take_jobs();
    s.prefs.webex_client_id = "C1".into();
    s.prefs.webex_chat = quatrelle_model::pim::webex::WebexChatSettings { on: true, allowed: true, me: me(), ..Default::default() };
    s.webex_start();
    let until = |s: &mut Session, pool: &mut Pool, what: &str, done: &dyn Fn(&Session) -> bool| {
        let end = std::time::Instant::now() + Duration::from_secs(60);
        while !done(s) {
            assert!(std::time::Instant::now() < end, "{what}: {:?}", s.webex_chats.status);
            s.take_jobs().into_iter().for_each(|j| pool.submit(j));
            if let Some(e) = pool.wait(Duration::from_millis(50)) {
                s.apply(e);
            }
        }
    };
    until(&mut s, &mut pool, "the list", &|s| s.webex_chats.rows.len() == 2);
    let chat = s.webex_chats.rows[0].id.clone();
    s.run("webex.open", &json!({"chat": chat})).unwrap();
    s.run("webex.send", &json!({"chat": chat, "text": "Once"})).unwrap();
    assert_eq!(s.still_sending(), 1);
    until(&mut s, &mut pool, "the message", &|s| s.webex_chats.window.iter().any(|m| m.body.plain() == "Once") && s.webex_unsent() == 0);
    let posts = || server.data.lock().unwrap().calls.iter().filter(|c| c.starts_with("POST /v1/messages")).count();
    assert_eq!((posts(), s.still_sending()), (1, 0));
    pool.submit(Job::WorkOffline { on: true });
    s.run("webex.send", &json!({"chat": chat, "text": "Never"})).unwrap();
    s.run("webex.signOut", &json!({})).unwrap();
    s.take_jobs().into_iter().for_each(|j| pool.submit(j));
    assert!(gone(&mut pool, &me()));
    assert_eq!((posts(), s.webex_unsent()), (1, 0));
}

/// A sign-in left on Webex's own address, as a test that forgot the fake would have it: nothing goes.
#[test]
fn the_chat_never_reaches_webex_from_a_test() {
    let mut pool = Pool::new(crate::fake::tests_store("webex-chat-real"), Arc::new(MemoryCredentials::default()));
    pool.submit(start(1, me()));
    assert_eq!(pool.webex_chat.api, crate::webex::API);
    let mut api = crate::webex::Client::new(&pool.webex_chat.api, crate::webex::access::Shared::new(pool.webex_access.clone()));
    assert!(api.get("rooms").is_err());
}
