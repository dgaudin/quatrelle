// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Webex's messaging from the command to the server and back: the engine's session, the worker, the
//! sign-in the two share and the fake Webex, on one clock that the test moves. What the pool does between
//! them is done here by hand ([`Whole::hand`]), so that nothing sleeps; the pool's own are its tests'.
//!
//! Each of these is asked twice where it matters: with a Webex whose `lastActivity` moves with every
//! message, and with one whose never does.

use quatrelle_engine::{Module, Session};
use quatrelle_model::dates::Clock as Civil;
use quatrelle_model::pim::teams::{OutState, Unsent};
use quatrelle_model::{Event as Told, Job as Asked};
use serde_json::Value;

use super::files::{file_id, folder, within};
use super::reading::{account, everyone, message, message_id, space_id};
use super::*;
use crate::fake_webex::chat::Got;
use crate::webex::Webex;

mod life;
mod lost;
mod people;

/// The most turns before a quiet moment.
const TURNS: usize = 2_000;

struct Whole {
    s: Session,
    store: Store,
    server: Server,
    clock: Arc<Moved>,
    access: SharedAccess,
    worker: Option<(Worker, Receiver<Msg>)>,
    events: Arc<Mutex<Vec<(u64, Event)>>>,
    /// Where files opened go.
    files: std::path::PathBuf,
    /// Who the browser signs in as.
    browser: Value,
    focused: bool,
    /// Whether what Webex doesn't list isn't there.
    proves: bool,
    /// The announcements the window took.
    announced: Vec<quatrelle_engine::TeamsAnnouncement>,
}

impl Whole {
    /// An account of three spaces and nobody signed in, over a store on the disk; `follows`: whether an
    /// activity moves with a message.
    fn new(name: &str, follows: bool) -> Whole {
        let clock = Moved::new();
        let mut chat = account(3);
        // Quiet since long before.
        chat.moves = if follows { vec!["send", "reply", "edit", "delete"] } else { Vec::new() };
        let of = clock.clone();
        chat.dated = Some(Box::new(move || of.unix()));
        let server = serving(chat);
        let store = packed(&format!("webex-whole-{name}"));
        let access = signed_in(&server);
        locked(&access).sign_out();
        let s = Session::open(Some(store.clone()), Civil::new(clock.unix(), 0));
        let browser = everyone().remove(0);
        let mut w = Whole {
            s,
            store,
            server,
            clock,
            access,
            worker: None,
            events: Arc::default(),
            files: folder(&format!("whole-{name}")),
            browser,
            focused: true,
            proves: ABSENCE_IS_PROOF,
            announced: Vec::new(),
        };
        w.s.take_jobs();
        w
    }

    fn run(&mut self, command: &str, params: Value) -> Value {
        self.s.run(command, &params).unwrap_or_else(|e| panic!("{command} {params}: {e}"))
    }

    fn fake<T>(&self, change: impl FnOnce(&mut Chat) -> T) -> T {
        change(self.server.data.lock().unwrap().chat.as_mut().unwrap())
    }

    fn ms(&self) -> i64 {
        self.clock.unix() * 1_000
    }

    /// A job of the engine's done as the pool, and the browser, do it.
    fn hand(&mut self, job: Asked) {
        match job {
            Asked::WebexChat { job: Job::Start { run, client_id, me } } => {
                if let Some((w, _)) = self.worker.as_mut().filter(|(w, _)| w.me.same(&me)) {
                    assert!(w.hear(Msg::Job(Job::Start { run, client_id, me })));
                    return;
                }
                self.worker = None;
                let sink = self.events.clone();
                let emit: Emit = Arc::new(move |run, e| sink.lock().unwrap().push((run, e)));
                let (tx, rx) = mpsc::channel();
                let deps = Deps {
                    store: self.store.clone(),
                    emit,
                    api: self.server.base.clone(),
                    access: self.access.clone(),
                    clock: self.clock.clone(),
                    timing: Timing::default(),
                    absence_proves: self.proves,
                    files_dir: Some(self.files.clone()),
                };
                let (mut w, _) = Worker::new(deps, run, &me, tx).unwrap();
                w.begin();
                self.worker = Some((w, rx));
            }
            Asked::WebexChat { job: Job::Stop { me, forget } } => match self.worker.take() {
                Some((mut w, _)) if w.me.same(&me) => assert!(!w.hear(Msg::Job(Job::Stop { me, forget }))),
                other => {
                    self.worker = other;
                    if forget {
                        delete_copy(&self.store, &me);
                    }
                }
            },
            Asked::WebexChat { job } => {
                if let Some((w, _)) = &mut self.worker {
                    assert!(w.hear(Msg::Job(job)));
                }
            }
            Asked::WebexSignIn { .. } => {
                let who = self.browser.clone();
                self.fake(|c| c.me = who);
                locked(&self.access).signed_in("r2").unwrap();
                let mut meetings = Webex::sharing(self.access.clone());
                meetings.api.clone_from(&self.server.base);
                let me = meetings.who().unwrap();
                assert!(locked(&self.access).owned_by(meetings.sign_in(), &me.id));
                self.s.apply(Told::WebexSignedIn { user: Some(me.address.clone()), me: Some(me), error: None });
            }
            Asked::WebexSignOut => locked(&self.access).sign_out(),
            _ => {}
        }
    }

    /// Everything due at this moment, the window looking; how long until something is.
    fn settle(&mut self) -> Duration {
        for _ in 0..TURNS {
            self.s.clock.now = self.clock.unix();
            let now = self.ms();
            self.fake(|c| c.clock = now);
            self.s.webex_focus(self.focused);
            let jobs = self.s.take_jobs();
            let mut quiet = jobs.is_empty();
            jobs.into_iter().for_each(|j| self.hand(j));
            let mut wait = Duration::from_secs(30);
            if let Some((w, rx)) = &mut self.worker {
                while let Ok(m) = rx.try_recv() {
                    w.hear(m);
                    quiet = false;
                }
                wait = w.work();
                quiet &= !wait.is_zero();
            }
            let told: Vec<(u64, Event)> = self.events.lock().unwrap().drain(..).collect();
            quiet &= told.is_empty();
            for (run, event) in told {
                self.s.apply(Told::WebexChat { run, event });
            }
            self.announced.extend(self.s.take_webex_announcements());
            if quiet {
                return wait;
            }
        }
        panic!("it never rests");
    }

    fn during(&mut self, secs: u64) {
        let end = self.clock.now() + Duration::from_secs(secs);
        while self.clock.now() < end {
            let wait = self.settle().max(Duration::from_millis(50));
            self.clock.advance(wait.min(end - self.clock.now()));
        }
        self.settle();
    }

    /// The files on their way, those that wait for them too, waited for until none is.
    fn files_go(&mut self) {
        self.settle();
        while let Some((w, rx)) = self.worker.as_mut().filter(|(w, _)| w.files.on_its_way()) {
            let news = rx.recv_timeout(Duration::from_secs(60)).expect("a file's thread never ended");
            w.hear(news);
            self.settle();
        }
    }

    /// Switched on, signed in as Ana, everything read, the module on screen.
    fn begun(name: &str, follows: bool) -> Whole {
        let mut w = Whole::new(name, follows);
        w.run("webex.settings", json!({"clientId": "C1"}));
        w.run("webex.chat", json!({"on": true}));
        w.run("webex.signIn", json!({}));
        w.during(130);
        w.run("view.module", json!({"name": "webex"}));
        w.announced.clear();
        w
    }

    /// What isn't listed isn't there, from now on, or that proves nothing.
    fn supposing(mut self, proves: bool) -> Whole {
        self.proves = proves;
        if let Some((w, _)) = &mut self.worker {
            w.d.absence_proves = proves;
        }
        self
    }

    /// Quatrelle ends as it is, and starts again: the settings are kept, and nothing else of it but the disk.
    fn restarted(self) -> Whole {
        let Whole { s, store, server, clock, access, worker, files, browser, focused, proves, .. } = self;
        let prefs = serde_json::to_value(&s.prefs).unwrap();
        drop((s, worker));
        let mut s = Session::open(Some(store.clone()), Civil::new(clock.unix(), 0));
        s.take_jobs();
        s.prefs = serde_json::from_value(prefs).unwrap();
        s.webex_start();
        s.module = Module::Webex;
        Whole { s, store, server, clock, access, worker: None, events: Arc::default(), files, browser, focused, proves, announced: Vec::new() }
    }

    fn offline(&mut self, on: bool) {
        self.settle();
        self.worker.as_mut().unwrap().0.hear(Msg::Offline(on));
        self.settle();
    }

    fn open(&mut self, space: &str) {
        self.run("webex.open", json!({"chat": space_id(space)}));
        self.settle();
    }

    fn say(&mut self, space: &str, words: &str) {
        self.run("webex.send", json!({"chat": space_id(space), "text": words}));
    }

    /// Karim writes in `space`.
    fn karim_writes(&mut self, space: &str, name: &str, words: &str) {
        let at = self.ms();
        self.fake(|c| {
            let follows = !c.moves.is_empty();
            let s = c.spaces.iter_mut().find(|s| s.id == space_id(space)).unwrap();
            s.messages.insert(0, message(name, "karim", at, words));
            if follows {
                s.at = at;
            }
        });
    }

    /// Everything the user `who` posted, by its words, whatever the space, the oldest first.
    fn posted_by(&self, who: &str) -> Vec<String> {
        self.fake(|c| {
            let mut all: Vec<(String, String)> = Vec::new();
            for m in c.spaces.iter().flat_map(|s| &s.messages).filter(|m| m["personId"] == id("PEOPLE", who)) {
                let named = m["id"].as_str().unwrap_or_default().to_string();
                if (1..500).any(|n| named == message_id(&format!("posted-{n}"))) {
                    all.push((
                        m["created"].as_str().unwrap_or_default().into(),
                        m["markdown"].as_str().or(m["text"].as_str()).unwrap_or_default().into(),
                    ));
                }
            }
            all.sort();
            all.into_iter().map(|(_, words)| words).collect()
        })
    }

    fn posts(&self) -> usize {
        self.calls().iter().filter(|c| c.starts_with("POST /v1/messages")).count()
    }

    fn calls(&self) -> Vec<String> {
        self.server.data.lock().unwrap().calls.clone()
    }

    /// The words on screen of the open space, and of what goes out of it.
    fn on_screen(&self) -> (Vec<String>, Vec<(String, OutState)>) {
        let c = &self.s.webex_chats;
        (c.window.iter().map(|m| m.body.plain()).collect(), c.outgoing.iter().map(|o| (o.body.plain(), o.state.clone())).collect())
    }

    /// The files of the copy of `me` on the disk.
    fn copies(&self) -> Vec<String> {
        within(&self.store.data_files_dir().unwrap()).into_iter().filter(|n| n.starts_with("webex-")).collect()
    }
}
