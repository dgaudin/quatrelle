// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the Webex worker over the fake server. The worker is driven by hand, its clock a number
//! the test moves: nothing here sleeps, and the delays are the ones the worker computes.

use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use quatrelle_model::pim::teams::{FileOutcome, FileWhy, NotCreated, Status};
use quatrelle_model::pim::webex::assumed::ABSENCE_IS_PROOF;
use quatrelle_model::pim::webex::{COPY_UNWRITTEN, DirectTo, Event, Job, NewText, WHOSE_UNKNOWN, WebexMe};
use quatrelle_store::Store;
use serde_json::json;

use super::api::{Api, ApiError};
use super::store::{Copy, Opened, SPACES, account_name};
use super::worker::{Clock, Deps, Emit, Msg, Timing, Worker, delete_copy};
use crate::fake_webex::chat::id;
use crate::fake_webex::{self, Chat, Data, REVOKED, SECRET, Server};
use crate::webex::access::{Access, SharedAccess, locked};
use crate::webex::{REFRESH_KEY, SECRET_KEY, SignIn as _, keyring};
use crate::worker::{Credentials, MemoryCredentials};

mod between;
mod files;
mod outbox;
mod reading;
mod whole;

pub(crate) use reading::account;

/// A clock the test moves: the monotonic time and the wall clock, apart.
pub(super) struct Moved(Mutex<(Duration, i64)>);

impl Moved {
    pub(super) fn new() -> Arc<Moved> {
        Arc::new(Moved(Mutex::new((Duration::from_secs(1_000), 1_793_000_000))))
    }

    /// Both clocks go on.
    pub(super) fn advance(&self, by: Duration) {
        let mut t = self.0.lock().unwrap();
        t.0 += by;
        t.1 += i64::try_from(by.as_secs()).unwrap();
    }

    /// The wall clock alone jumps: the computer slept.
    pub(super) fn sleep(&self, secs: i64) {
        self.0.lock().unwrap().1 += secs;
    }
}

impl Clock for Moved {
    fn now(&self) -> Duration {
        self.0.lock().unwrap().0
    }

    fn unix(&self) -> i64 {
        self.0.lock().unwrap().1
    }
}

/// Who is signed in, as the fake's `people/me` says them.
pub(crate) fn me() -> WebexMe {
    WebexMe { id: id("PEOPLE", "ana"), name: "Ana Exemple".into(), address: "ana@studio.example".into(), org: id("ORGANIZATION", "studio") }
}

pub(crate) fn serving(chat: Chat) -> Server {
    fake_webex::serve(Data { chat: Some(chat), ..Data::default() })
}

/// A sign-in at the fake.
pub(crate) fn signed_in(server: &Server) -> SharedAccess {
    let creds = MemoryCredentials::default();
    creds.set_secret(&keyring(), SECRET_KEY, SECRET).unwrap();
    creds.set_secret(&keyring(), REFRESH_KEY, "r1").unwrap();
    let access = Access::shared("C1", Arc::new(creds));
    locked(&access).token_url = format!("{}/access_token", server.base);
    access
}

/// A store on the disk that keeps each account in a data file, as the app's does: one can be set aside.
pub(crate) fn packed(name: &str) -> Store {
    let dir = std::env::temp_dir().join(format!("quatrelle-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    Store::open_packed(dir.join("app"), dir.join("files")).unwrap()
}

pub(super) struct Harness {
    pub(super) w: Worker,
    pub(super) rx: Receiver<Msg>,
    pub(super) events: Arc<Mutex<Vec<(u64, Event)>>>,
    pub(super) clock: Arc<Moved>,
    pub(super) server: Server,
    pub(super) store: Store,
}

/// A worker over `store`, begun.
pub(super) fn harness_on(store: Store, server: Server, clock: Arc<Moved>) -> Harness {
    let events: Arc<Mutex<Vec<(u64, Event)>>> = Arc::default();
    let sink = events.clone();
    let emit: Emit = Arc::new(move |run, e| sink.lock().unwrap().push((run, e)));
    let (tx, rx) = mpsc::channel();
    let access = signed_in(&server);
    let (api, timing) = (server.base.clone(), Timing::default());
    let d = Deps { store: store.clone(), emit, api, access, clock: clock.clone(), timing, absence_proves: ABSENCE_IS_PROOF, files_dir: None };
    let (mut w, _) = Worker::new(d, 1, &me(), tx).unwrap();
    w.begin();
    Harness { w, rx, events, clock, server, store }
}

pub(super) fn harness(chat: Chat) -> Harness {
    harness_on(Store::memory(), serving(chat), Moved::new())
}

impl Harness {
    /// The same with a Webex in which what isn't listed isn't there, whatever is supposed of it now.
    pub(super) fn proving(self) -> Harness {
        self.supposing(true)
    }

    /// What isn't listed isn't there (`absence_proves`), or that proves nothing.
    pub(super) fn supposing(mut self, absence_proves: bool) -> Harness {
        self.w.d.absence_proves = absence_proves;
        self
    }

    /// What was told since the last time.
    pub(super) fn told(&self) -> Vec<Event> {
        self.events.lock().unwrap().drain(..).map(|(_, e)| e).collect()
    }

    pub(super) fn job(&mut self, job: Job) {
        assert!(self.w.hear(Msg::Job(job)));
    }

    /// Everything due at this moment.
    pub(super) fn settle(&mut self) {
        for _ in 0..500 {
            while let Ok(m) = self.rx.try_recv() {
                self.w.hear(m);
            }
            if !self.w.work().is_zero() {
                return;
            }
        }
        panic!("the worker never rests");
    }

    /// Time goes on by `secs`, the worker working as it falls due.
    pub(super) fn during(&mut self, secs: u64) {
        let end = self.clock.now() + Duration::from_secs(secs);
        while self.clock.now() < end {
            self.settle();
            let wait = self.w.work().max(Duration::from_millis(50));
            self.clock.advance(wait.min(end - self.clock.now()));
        }
        self.settle();
    }

    pub(super) fn calls(&self) -> Vec<String> {
        self.server.data.lock().unwrap().calls.clone()
    }
}

fn empty() -> Chat {
    Chat::new(json!({"id": me().id}))
}

fn status(e: &[Event]) -> Vec<(Status, Option<i64>)> {
    e.iter().filter_map(|e| if let Event::Status { status, again } = e { Some((status.clone(), *again)) } else { None }).collect()
}

/// What Webex says of a request is drawn from it wherever it is made: here `rooms`.
fn asks(h: &mut Harness) -> Result<(), ApiError> {
    h.w.ask(|api| Ok(api.client.get("rooms?max=100").map(drop)?))
}

#[test]
fn a_connection_cut_is_waited_for_longer_each_time() {
    let mut h = harness(Chat { instead: vec![("GET /v1/rooms", 503, json!({}))], ..empty() });
    let now = h.clock.unix();
    let mut waits = Vec::new();
    for _ in 0..5 {
        assert_eq!(asks(&mut h), Err(ApiError::Refused(503)));
        waits.push(h.w.blocked().unwrap().as_secs());
        h.clock.advance(h.w.blocked().unwrap());
    }
    assert_eq!(waits, [30, 60, 120, 240, 300]);
    let said = status(&h.told());
    assert_eq!(said.first(), Some(&(Status::Offline, Some(now + 30))));
    h.server.data.lock().unwrap().chat.as_mut().unwrap().instead.clear();
    assert_eq!((asks(&mut h), h.w.blocked()), (Ok(()), None));
    assert_eq!(status(&h.told()), [(Status::UpToDate, None)]);
}

/// `Retry-After: 120`: nothing for two minutes, from the files' threads either, then half as often.
#[test]
fn webex_asking_to_wait_holds_everything() {
    let mut h = harness(Chat { limited: Some((0, Some("120".into()))), limited_times: 1, ..empty() });
    let now = h.clock.unix();
    let every = Duration::from_secs(15);
    assert_eq!(h.w.slowed(every), every);
    assert_eq!(asks(&mut h), Err(ApiError::Busy { retry_after: Some(120) }));
    assert_eq!(status(&h.told()), [(Status::UpToDate, Some(now + 120))]);
    assert_eq!((h.w.blocked(), locked(&h.w.api.access).paused(now)), (Some(Duration::from_secs(120)), Some(120)));
    assert_eq!(h.w.work(), Duration::from_secs(30), "the loop sleeps no longer than it does otherwise, and asks nothing");
    h.clock.advance(Duration::from_secs(120));
    assert_eq!((h.w.blocked(), h.w.slowed(every)), (None, every * 2));
    assert_eq!((asks(&mut h), status(&h.told())), (Ok(()), vec![(Status::UpToDate, None)]));
}

/// A keychain that gives nothing (it may be locked) is read again, seldom, and it goes on once it opens.
/// Signed out here, nothing is looked at until a new start.
#[test]
fn a_sign_in_that_isnt_there_is_said() {
    let mut h = harness(empty());
    let access = h.w.api.access.clone();
    let creds = locked(&access).creds.clone();
    creds.delete_secret(&keyring(), REFRESH_KEY);
    assert_eq!(asks(&mut h), Err(ApiError::SignIn));
    assert_eq!((status(&h.told()), h.w.blocked()), (vec![(Status::SignInAgain, None)], Some(Duration::from_secs(30))));
    assert_eq!(h.calls(), [""; 0]);
    creds.set_secret(&keyring(), REFRESH_KEY, "r1").unwrap();
    h.clock.advance(Duration::from_secs(30));
    assert_eq!((h.w.blocked(), asks(&mut h), status(&h.told())), (None, Ok(()), vec![(Status::UpToDate, None)]));
    let before = h.calls().len();
    locked(&access).sign_out();
    assert_eq!((asks(&mut h), status(&h.told())), (Err(ApiError::SignIn), vec![(Status::SignInAgain, None)]));
    h.during(3_600);
    assert_eq!((h.calls().len(), status(&h.told())), (before, vec![]));
}

/// A refusal of one thing says nothing of the connection.
#[test]
fn a_space_refused_isnt_a_connection_lost() {
    let mut h = harness(Chat { instead: vec![("GET /v1/rooms", 403, json!({}))], ..empty() });
    assert_eq!((asks(&mut h), h.w.blocked()), (Err(ApiError::Forbidden), None));
    assert_eq!(status(&h.told()), []);
}

#[test]
fn a_computer_that_slept_asks_at_once() {
    let mut h = harness(Chat { instead: vec![("GET /v1/rooms", 503, json!({}))], ..empty() });
    h.settle();
    assert!(asks(&mut h).is_err() && h.w.blocked().is_some());
    h.server.data.lock().unwrap().chat.as_mut().unwrap().instead.clear();
    h.settle();
    assert!(h.w.blocked().is_some(), "still waited for");
    h.clock.sleep(8 * 3_600);
    h.settle();
    assert_eq!(h.w.blocked(), None);
}

/// Offline, nothing is asked, and it is said; back, the connection is told as it is found.
#[test]
fn working_offline_is_said_and_ends() {
    let mut h = harness(empty());
    h.w.hear(Msg::Offline(true));
    assert_eq!((status(&h.told()), h.w.work()), (vec![(Status::Offline, None)], Duration::from_secs(30)));
    h.w.hear(Msg::Offline(false));
    assert_eq!(h.w.blocked(), None);
    assert_eq!(h.calls(), [""; 0]);
}

/// What is told belongs to the start it was asked by: signed in again, to the new one.
#[test]
fn every_event_says_the_start_it_is_of() {
    let mut h = harness(empty());
    h.job(Job::People { ask: 7, query: "an".into() });
    h.settle();
    h.job(Job::Start { run: 9, client_id: "C1".into(), me: me() });
    h.job(Job::People { ask: 8, query: "an".into() });
    h.settle();
    let runs: Vec<(u64, u64)> =
        h.events.lock().unwrap().iter().filter_map(|(run, e)| if let Event::People { ask, .. } = e { Some((*run, *ask)) } else { None }).collect();
    assert_eq!(runs, [(1, 7), (9, 8)]);
}

/// Hostile, or a crash at the wrong moment: with someone else's sign-in, nothing is asked but whose it is,
/// and it is said: not even what is asked for without looking goes. A sign-in of theirs has it start again.
#[test]
fn someone_elses_sign_in_reads_and_sends_nothing() {
    let mut h = harness(Chat::new(json!({"id": id("PEOPLE", "karim")})));
    h.during(3_600);
    assert_eq!((asks(&mut h), h.w.api.sign_in().bearer().is_err()), (Err(ApiError::SignIn), true));
    assert_eq!((h.calls(), status(&h.told())), (whose(), vec![(Status::SignInAgain, None)]));
    h.server.data.lock().unwrap().chat.as_mut().unwrap().me = json!({"id": me().id});
    let access = h.w.api.access.clone();
    locked(&access).signed_in("s1").unwrap();
    locked(&access).owned_now_by(&me().id);
    h.job(Job::Start { run: 2, client_id: "C1".into(), me: me() });
    h.settle();
    assert!(asks(&mut h).is_ok(), "{:?}", h.calls());
}

/// What asking whose sign-in it is takes: the token, then who.
fn whose() -> Vec<String> {
    ["POST /v1/access_token", "GET /v1/people/me"].map(str::to_string).to_vec()
}

/// Someone signs in while it works: their token never goes with what is this person's, from the moment it
/// is kept, before Webex even says who they are.
#[test]
fn a_token_of_someone_who_signed_in_since_isnt_used() {
    let mut h = harness(empty());
    h.settle();
    let (access, mut file) = (h.w.api.access.clone(), h.w.api.sign_in());
    assert!(asks(&mut h).is_ok() && file.bearer().is_ok());
    let before = h.calls().len();
    locked(&access).signed_in("s1").unwrap();
    assert_eq!((asks(&mut h), file.bearer().is_err()), (Err(ApiError::SignIn), true));
    locked(&access).owned_now_by(&id("PEOPLE", "karim"));
    assert_eq!(asks(&mut h), Err(ApiError::SignIn));
    assert_eq!(h.calls().len(), before, "nothing was asked");
    // The meetings go on with it, and so does the chat once it is this person's.
    assert!(crate::webex::access::Shared::new(access.clone()).bearer().is_ok());
    locked(&access).owned_now_by(&me().id);
    assert!(asks(&mut h).is_ok() && file.bearer().is_ok());
}

/// Webex no longer takes the sign-in: it is said, once, and nothing more is asked of it, nor written again
/// and again of what waits, until the person signs in; then all of it goes on.
#[test]
fn a_sign_in_refused_isnt_tried_without_end() {
    let mut h = harness(account(1));
    h.read_first();
    h.job(Job::Send { chat: reading::space_id("s0"), local: "webex-1".into(), text: outbox::text("ok"), reply_to: None, file: None });
    {
        let mut access = locked(&h.w.api.access);
        access.creds.set_secret(&keyring(), REFRESH_KEY, REVOKED).unwrap();
        (access.held, access.kept) = (None, None);
    }
    h.told();
    let before = h.calls().len();
    h.during(3_600);
    assert_eq!(h.calls().split_off(before), ["POST /v1/access_token"]);
    let told = h.told();
    assert_eq!((status(&told), told.iter().filter(|e| matches!(e, Event::Outbox { .. })).count()), (vec![(Status::SignInAgain, None)], 2));
    // Whoever asks is answered, and offline then online changes nothing of it.
    h.job(Job::People { ask: 7, query: "an".into() });
    assert!(matches!(h.told()[..], [Event::People { ask: 7, failed: true, .. }]));
    h.w.hear(Msg::Offline(true));
    h.w.hear(Msg::Offline(false));
    h.clock.sleep(8 * 3_600);
    h.during(60);
    assert_eq!((status(&h.told()).last(), h.calls().len()), (Some(&(Status::SignInAgain, None)), before + 1));
    let access = h.w.api.access.clone();
    locked(&access).signed_in("s1").unwrap();
    h.job(Job::Start { run: 2, client_id: "C1".into(), me: me() });
    h.during(60);
    assert_eq!(
        (status(&h.told()).last(), h.calls().iter().filter(|c| c.starts_with("POST /v1/messages")).count()),
        (Some(&(Status::UpToDate, None)), 1)
    );
}

/// Webex renews the sign-in and refuses it all the same (trouble of its own): it is said, asked again less and
/// less often, and goes on by itself once that is over. It took a new sign-in.
#[test]
fn a_fresh_token_refused_is_tried_again_later() {
    let mut h = harness(account(1));
    h.read_first();
    h.told();
    let before = h.calls().len();
    h.fake(|c| c.instead = vec![("GET /v1", 401, json!({}))]);
    h.during(3_600);
    let asked = h.calls().split_off(before).iter().filter(|c| c.starts_with("GET /v1")).count();
    assert!((20..=40).contains(&asked), "{asked}: twice at each, every five minutes at the end");
    assert_eq!(status(&h.told()).last(), Some(&(Status::SignInAgain, None)));
    h.fake(|c| c.instead.clear());
    h.during(400);
    assert_eq!(status(&h.told()), [(Status::UpToDate, None)]);
}

/// An answer that isn't one, to the first question of all, is waited out: it isn't asked without end.
#[test]
fn whose_it_is_isnt_asked_without_end() {
    let mut h = harness(Chat { instead: vec![("GET /v1/people/me", 403, json!({}))], ..empty() });
    h.during(600);
    let asked = h.calls().iter().filter(|c| *c == "GET /v1/people/me").count();
    assert!((4..=6).contains(&asked), "{asked}: 30 s, 1, 2, 4, 5 minutes");
}

/// Nothing is read nor sent until Webex says whose the sign-in is: that it won't is said, not only waited
/// out. Refused, it is for the person to sign in again; anything else, it is asked again, and said until
/// it is answered.
#[test]
fn an_answer_that_never_says_whose_it_is_is_said() {
    let unknown = || Status::Failed { why: WHOSE_UNKNOWN.into() };
    for (status, answer, said, tried) in [
        (403, json!({}), Status::SignInAgain, false),
        (404, json!({}), unknown(), true),
        (400, json!({}), unknown(), true),
        (200, json!({}), unknown(), true),
        (200, json!({"id": "a/b"}), unknown(), true),
        (200, json!("<html>"), unknown(), true),
    ] {
        let mut h = harness(Chat { instead: vec![("GET /v1/people/me", status, answer.clone())], ..account(1) });
        h.told();
        let now = h.clock.unix();
        h.settle();
        assert_eq!(super::tests::status(&h.told()), [(said, tried.then_some(now + 30))], "{status} {answer}");
        h.during(600);
        assert!(h.calls().iter().all(|c| c.ends_with("/people/me") || c.ends_with("/access_token")), "{status} {answer}");
        h.server.data.lock().unwrap().chat.as_mut().unwrap().instead.clear();
        h.during(310);
        assert_eq!(super::tests::status(&h.told()).last(), Some(&(Status::UpToDate, None)), "{status} {answer}");
    }
}

/// Whoever waits for an answer has one, though nothing of it is written yet.
#[test]
fn what_waits_for_an_answer_has_one() {
    let mut h = harness(empty());
    h.told();
    h.job(Job::StartDirect { local: "webex-1".into(), to: DirectTo::Address("bruno@studio.example".into()), text: NewText::default() });
    h.job(Job::File { chat: "R".into(), message: "M".into(), attachment: "F".into(), to: None, unscanned: false });
    let outcome = FileOutcome::Failed { why: FileWhy::Offline, code: None };
    assert_eq!(
        h.told(),
        [
            Event::Started { local: "webex-1".into(), result: Err(NotCreated::Offline) },
            Event::File { chat: "R".into(), message: "M".into(), attachment: "F".into(), outcome },
        ]
    );
}

// ---- the copy ----

/// Hostile, or a clash of hashes: what another person's copy holds is never read, and it isn't lost.
#[test]
fn someone_elses_copy_is_set_aside_unread() {
    let store = packed("webex-copy");
    let account = account_name(&me());
    assert!(account.starts_with("webex-") && account.len() == "webex-".len() + 16, "{account}");
    let secret = br#"{"id":"R1","title":"Their roof"}"#.to_vec();
    let theirs = |identity: &[u8]| {
        store.write_account_files(&account, &[("identity.json".into(), identity.to_vec()), (format!("{SPACES}/r1.json"), secret.clone())]).unwrap();
    };
    let someone = serde_json::to_vec(&json!({"id": id("PEOPLE", "karim")})).unwrap();
    for identity in [&someone[..], b"{", b""] {
        theirs(identity);
        let (copy, opened) = Copy::open(store.clone(), &me()).unwrap();
        let Opened::SetAside(at) = opened else { panic!("{opened:?}") };
        assert!(at.exists() && at.to_string_lossy().ends_with(".quatrelle.old"), "{at:?}");
        assert!(copy.names(SPACES).is_empty() && copy.read(&format!("{SPACES}/r1.json")).is_none());
        // Now it is mine: the same the next time.
        copy.write(&[(format!("{SPACES}/r2.json"), b"{}".to_vec())]).unwrap();
        let (copy, opened) = Copy::open(store.clone(), &me()).unwrap();
        assert_eq!((opened, copy.names(SPACES)), (Opened::Same, vec!["r2.json".to_string()]));
        delete_copy(&store, &me());
        assert_eq!(Copy::open(store.clone(), &me()).unwrap().1, Opened::New);
        delete_copy(&store, &me());
    }
}

/// A copy with spaces and nothing that says whose they are is someone's.
#[test]
fn a_copy_that_names_no_one_is_set_aside() {
    let store = packed("webex-copy-nameless");
    store.write_account_files(&account_name(&me()), &[(format!("{SPACES}/r1.json"), b"{}".to_vec())]).unwrap();
    assert!(matches!(Copy::open(store.clone(), &me()).unwrap().1, Opened::SetAside(_)));
}

#[test]
fn no_copy_is_kept_for_no_one() {
    for id in ["", "..", "a/b"] {
        assert!(Copy::open(Store::memory(), &WebexMe { id: id.into(), ..me() }).is_err(), "{id:?}");
    }
}

/// A record past its cap is left out, not read whole.
#[test]
fn a_record_without_end_is_left_out() {
    let store = Store::memory();
    let (copy, _) = Copy::open(store, &me()).unwrap();
    copy.write(&[(format!("{SPACES}/r1.json"), vec![b' '; (16 << 20) + 1])]).unwrap();
    assert!(copy.read(&format!("{SPACES}/r1.json")).is_none());
    copy.remove(&format!("{SPACES}/r1.json")).unwrap();
    assert!(copy.names(SPACES).is_empty());
}

/// Stopped for good, nothing of the copy stays.
#[test]
fn a_copy_to_be_forgotten_is() {
    let mut h = harness(empty());
    assert!(!h.store.account_files(&account_name(&me()), "").unwrap_or_default().is_empty());
    assert!(!h.w.hear(Msg::Job(Job::Stop { me: me(), forget: true })), "the worker ends");
    assert!(h.store.account_files(&account_name(&me()), "").unwrap_or_default().is_empty());
}
