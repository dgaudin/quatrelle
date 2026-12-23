// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The pool: the jobs of Webex's chat. One worker, a thread named `webex-chat`
//! (`webex/chat/worker.rs`), started by its `Start` and ended by its `Stop`: there is one Webex sign-in.
//! Nothing runs until asked. It shares the sign-in's token with the meetings' thread.
//!
//! A worker whose copy another still has open (stopped and started again) waits for the first to end
//! before it opens it; so does a copy to be deleted. A job that comes while no worker runs is answered
//! where an answer is waited for, and dropped where it isn't.

use quatrelle_model::pim::teams::Status;
use quatrelle_model::pim::webex::{Event as Said, Job as Asked, WebexMe};
use quatrelle_model::valid_oauth_client_id;

use super::*;
use crate::webex::access::locked;
use crate::webex::chat::worker::{self as chat, Deps, Emit, Handle, System, Timing};

/// The chat's worker, as the pool holds it.
pub(in crate::worker) struct WebexChat {
    handle: Option<Handle>,
    /// By person (their id), held by a worker for its life, and by whoever deletes their copy.
    locks: HashMap<String, Arc<Mutex<()>>>,
    /// The last start asked for: what is answered here is said to be of it.
    run: u64,
    /// The API's address; a test's own.
    pub(in crate::worker) api: String,
}

impl Default for WebexChat {
    fn default() -> WebexChat {
        WebexChat { handle: None, locks: HashMap::new(), run: 0, api: crate::webex::API.into() }
    }
}

impl WebexChat {
    fn lock(&mut self, me: &WebexMe) -> Arc<Mutex<()>> {
        self.locks.entry(me.id.clone()).or_default().clone()
    }

    pub(super) fn work_offline(&self, on: bool) {
        if let Some(h) = &self.handle {
            h.work_offline(on);
        }
    }
}

impl Pool {
    pub(super) fn webex_chat_job(&mut self, job: Asked) {
        match job {
            Asked::Start { run, client_id, me } => self.webex_chat_start(run, client_id, me),
            Asked::Stop { me, forget } => self.webex_chat_stop(me, forget),
            job => {
                let handed = self.webex_chat.handle.as_ref().is_some_and(|h| h.submit(job.clone()));
                if !handed {
                    // None runs, or it ended on its own: it starts again with the next `Start`.
                    self.webex_chat.handle = None;
                    if let Some(event) = chat::unanswered(&job) {
                        self.webex_chat_says(event);
                    }
                }
            }
        }
    }

    fn webex_chat_says(&self, event: Said) {
        self.sink.emit(Event::WebexChat { run: self.webex_chat.run, event });
    }

    fn webex_chat_start(&mut self, run: u64, client_id: String, me: WebexMe) {
        self.webex_chat.run = run;
        if !me.usable() || !valid_oauth_client_id(&client_id) {
            return self.webex_chat_says(Said::Status { status: Status::SignInAgain, again: None });
        }
        if let Some(h) = &self.webex_chat.handle {
            if h.me.same(&me) && h.submit(Asked::Start { run, client_id: client_id.clone(), me: me.clone() }) {
                return;
            }
            // Someone else, or a worker that ended: this one goes, the new one comes.
            let before = h.me.clone();
            self.webex_chat_stop(before, false);
        }
        locked(&self.webex_access).integration(&client_id);
        let sink = self.sink.clone();
        let emit: Emit = Arc::new(move |run, event| sink.emit(Event::WebexChat { run, event }));
        let deps = Deps {
            store: self.store.clone(),
            emit,
            api: self.webex_chat.api.clone(),
            access: self.webex_access.clone(),
            clock: Arc::new(System::new()),
            timing: Timing::default(),
            files_dir: None,
        };
        let lock = self.webex_chat.lock(&me);
        let (handle, work) = chat::start(deps, run, me, lock);
        if let Err(e) = self.own_thread("webex-chat", work) {
            log::warn!("webex: the worker didn't start: {e}");
            let status = Status::Failed { why: "Conversations couldn't start; try again".into() };
            return self.webex_chat_says(Said::Status { status, again: None });
        }
        if self.offline {
            handle.work_offline(true);
        }
        self.webex_chat.handle = Some(handle);
    }

    /// End `me`'s worker, if it is theirs that runs, and delete the copy kept for them when `forget`: by
    /// the worker that has it open, else here, once one that is ending has let go of it.
    fn webex_chat_stop(&mut self, me: WebexMe, forget: bool) {
        let ended = self.webex_chat.handle.take_if(|h| h.me.same(&me)).is_some_and(|h| h.submit(Asked::Stop { me: me.clone(), forget }));
        if !forget || ended || !me.usable() {
            return;
        }
        let (store, lock) = (self.store.clone(), self.webex_chat.lock(&me));
        let deleting = self.own_thread("webex-chat-forget", move || {
            let _free = lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            chat::delete_copy(&store, &me);
        });
        if let Err(e) = deleting {
            log::warn!("webex: a copy couldn't be deleted: {e}");
        }
    }
}

#[cfg(test)]
mod tests;
