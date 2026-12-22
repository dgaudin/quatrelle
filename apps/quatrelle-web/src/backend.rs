// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The browser's network side: the engine's jobs run over JMAP and `fetch`, one account's at a
//! time in order (as the desktop's worker threads do), and their events wait for the next frame.
//! New mail comes by push: the session's event stream, read through `fetch` (an `EventSource`
//! can't send the `Authorization` header), with polling as the fallback.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use quatrelle_engine::model::job::transfer::BROWSER_TRANSFER;
use quatrelle_engine::model::{AccountConfig, Checked, Event, Folder, FolderRole, Job, MessageKey, NextcloudError, Op, SyncStatus, WebexError};
use quatrelle_engine::store::Store;
use quatrelle_jmap::{Client, Error, State, SyncOptions};
use quatrelle_ui_egui::Backend;

use crate::fetch::{Fetch, events, sleep};

mod accounts;
mod fetching;
mod jobs;
mod pgp;
mod push;
mod remote;
mod smime;
mod submit;

use accounts::{account_failed, connect, relist, sync_all, sync_one};
use fetching::{fetch_calendar, fetch_url};
use jobs::{BROWSER_ARCHIVE, job};
use push::{poll, push};
use remote::{check_old_numbers, remote, search_server};

/// How often the Inbox is checked for new mail, and every how many checks everything is.
const POLL_MS: i32 = 120_000;
const FULL_EVERY: u32 = 8;
/// How long before a push stream that ended is opened again (and how often a stream waits for
/// its account to connect).
const PUSH_RETRY_MS: i32 = 30_000;
const PUSH_WAIT_MS: i32 = 3_000;
/// Largest picture downloaded for a message.
const MAX_PICTURE: usize = 8 << 20;

/// What an account's runner does next.
enum Task {
    Connect,
    SyncAll,
    SyncFolder(String),
    Job(Job),
}

struct Account {
    config: AccountConfig,
    /// Kept for this page only.
    password: Option<String>,
    client: Option<Rc<Client<Fetch>>>,
    state: State,
    folders: Vec<Folder>,
    /// Changes made while signed out, replayed on connecting.
    ops: Vec<Op>,
    /// The subject change not answered, and how many times in a row (see `remote::BROKEN_TRIES`).
    broken: Option<(Op, u8)>,
    queue: VecDeque<Task>,
    running: bool,
    /// Bumped on every start, so an old poller stops.
    generation: u32,
    /// The push stream is open: the Inbox needn't be polled.
    pushing: bool,
    /// How many messages folders asked to show more keep (issue #4), by path.
    windows: HashMap<String, usize>,
}

/// The account document with [`Account::windows`] (the desktop's, too).
const WINDOWS: &str = "windows.json";

struct Shared {
    store: Store,
    events: Vec<Event>,
    accounts: HashMap<String, Account>,
    ctx: egui::Context,
    opts: SyncOptions,
    /// The server search still wanted (`Job::SearchServer`'s `search`; 0: none).
    search: u64,
    /// Each account's certificates unlocked with their password, their keys: this page only.
    smime: HashMap<String, Vec<quatrelle_engine::smime::Identity>>,
}

type Rcs = Rc<RefCell<Shared>>;

pub struct WebBackend {
    shared: Rcs,
}

impl WebBackend {
    pub fn new(store: Store, ctx: egui::Context) -> WebBackend {
        let opts = SyncOptions { window: 300, prefetch: 20, ..SyncOptions::default() };
        WebBackend {
            shared: Rc::new(RefCell::new(Shared {
                store,
                events: Vec::new(),
                accounts: HashMap::new(),
                ctx,
                opts,
                search: 0,
                smime: HashMap::new(),
            })),
        }
    }
}

fn now() -> i64 {
    (js_sys::Date::now() / 1000.0) as i64
}

fn emit(sh: &Rcs, e: Event) {
    let ctx = {
        let mut s = sh.borrow_mut();
        s.events.push(e);
        s.ctx.clone()
    };
    ctx.request_repaint();
}

fn status(sh: &Rcs, id: &str, status: SyncStatus) {
    emit(sh, Event::Status { account: id.to_string(), status });
}

fn notice(sh: &Rcs, id: &str, message: String) {
    emit(sh, Event::Notice { account: id.to_string(), message });
}

fn store(sh: &Rcs) -> Store {
    sh.borrow().store.clone()
}

fn client(sh: &Rcs, id: &str) -> Option<Rc<Client<Fetch>>> {
    sh.borrow().accounts.get(id).and_then(|a| a.client.clone())
}

fn state(sh: &Rcs, id: &str) -> State {
    sh.borrow().accounts.get(id).map(|a| a.state.clone()).unwrap_or_default()
}

fn put_state(sh: &Rcs, id: &str, st: State) {
    let store = store(sh);
    if let Err(e) = st.save(&store, id) {
        log::warn!("{id}: {e}");
    }
    if let Some(a) = sh.borrow_mut().accounts.get_mut(id) {
        a.state = st;
    }
}

/// Queue work for an account and make sure its runner is going.
fn enqueue(sh: &Rcs, id: &str, task: Task) {
    let start = {
        let mut s = sh.borrow_mut();
        let Some(a) = s.accounts.get_mut(id) else { return };
        a.queue.push_back(task);
        !std::mem::replace(&mut a.running, true)
    };
    if start {
        wasm_bindgen_futures::spawn_local(run(sh.clone(), id.to_string()));
    }
}

async fn run(sh: Rcs, id: String) {
    loop {
        let task = {
            let mut s = sh.borrow_mut();
            let Some(a) = s.accounts.get_mut(&id) else { return };
            match a.queue.pop_front() {
                Some(t) => t,
                None => {
                    a.running = false;
                    return;
                }
            }
        };
        match task {
            Task::Connect => connect(&sh, &id).await,
            Task::SyncAll => sync_all(&sh, &id).await,
            Task::SyncFolder(f) => sync_one(&sh, &id, &f).await,
            Task::Job(j) => job(&sh, &id, j).await,
        }
    }
}
