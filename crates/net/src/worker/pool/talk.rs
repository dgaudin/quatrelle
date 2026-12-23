// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The pool: Talk's jobs. Each account with a Nextcloud server has a worker of its own, a thread
//! named `talk` (`protocols/nextcloud/chat/worker.rs`), started by its `Start` and ended by its
//! `Stop`, at most [`MAX_SERVERS`] of them. Nothing runs until asked. The worker signs in with
//! what the keychain keeps for the account's server (the way the other Nextcloud jobs do), asked
//! again for every request.
//!
//! A worker whose copy another worker still has open (the same account stopped and started again)
//! waits for the first to end before it opens it. A job for an account that has no worker is
//! answered where an answer is waited for, and dropped where it isn't.

use quatrelle_model::pim::talk::{self, MAX_SERVERS};
use quatrelle_model::pim::teams::{Outcome, Status};
use quatrelle_model::valid_nextcloud_base;

use super::*;
use crate::nextcloud::chat_worker::{self as worker, Clock, Connect, Deps, System, Timing};

impl Pool {
    pub(super) fn talk_job(&mut self, job: talk::Job) {
        match job {
            talk::Job::Start { account, base, user, threads } => self.talk_start(account, &base, &user, threads),
            talk::Job::Stop { account, forget } => self.talk_stop(&account, forget),
            job => {
                let account = account_of(&job).to_string();
                let handed = self.talk.get(&account).map(|h| h.submit(job.clone()));
                match handed {
                    Some(true) => {}
                    other => {
                        // The worker ended on its own: it starts again with the next `Start`.
                        if other == Some(false) {
                            self.talk.remove(&account);
                        }
                        if let Some(event) = unanswered(&job) {
                            self.sink.emit(Event::Talk { event });
                        }
                    }
                }
            }
        }
    }

    fn talk_status(&self, account: String, why: &str) {
        let status = Status::Failed { why: why.to_string() };
        self.sink.emit(Event::Talk { event: talk::Event::Status { account, status } });
    }

    fn talk_start(&mut self, account: String, base: &str, user: &str, threads: bool) {
        let Some(base) = valid_nextcloud_base(base).filter(|_| !user.is_empty()) else {
            return self.talk_status(account, "This account has no Nextcloud server to sign in to");
        };
        if let Some(h) = self.talk.get(&account) {
            let again = || talk::Job::Start { account: account.clone(), base: base.clone(), user: user.to_string(), threads };
            if h.base == base && h.user == user && h.submit(again()) {
                return;
            }
            // Another server or user, or a worker that ended: this one goes, the new one comes.
            self.talk_stop(&account, false);
        }
        if self.talk.len() >= MAX_SERVERS {
            return self.talk_status(account, "Too many servers are in use");
        }
        // The account's sign-in is the one the job names: its server and its login.
        let mut config = self.configs.get(&account).cloned().unwrap_or_else(|| AccountConfig { id: account.clone(), ..AccountConfig::default() });
        config.nextcloud = Some(base.clone());
        config.nextcloud_user = Some(user.to_string());
        let (creds, client) = (self.creds.clone(), self.nextcloud_jobs.client.clone());
        let connect: Connect = Arc::new(move || client(&config, creds.clone()));
        let sink = self.sink.clone();
        let emit: worker::Emit = Arc::new(move |event| sink.emit(Event::Talk { event }));
        let clock: Arc<dyn Clock> = Arc::new(System::new());
        let deps =
            Deps { store: self.store.clone(), emit, connect, clock, timing: Timing::default(), files_dir: None, tries: self.talk_tries.clone() };
        let lock = self.talk_locks.entry(account.clone()).or_default().clone();
        let (handle, work) = worker::start(deps, &account, (&base, user), threads, lock);
        if let Err(e) = self.own_thread("talk", work) {
            log::warn!("{account}: talk: the worker didn't start: {e}");
            return self.talk_status(account, "Conversations couldn't start; try again");
        }
        if self.offline {
            handle.work_offline(true);
        }
        self.talk.insert(account, handle);
    }

    /// End the account's worker, and its copy too when `forget`.
    pub(super) fn talk_stop(&mut self, account: &str, forget: bool) {
        let ended = match self.talk.remove(account) {
            Some(h) => h.submit(talk::Job::Stop { account: account.to_string(), forget }),
            None => false,
        };
        if !forget || ended {
            return;
        }
        // No worker to do it: the copy of the server and user the account names, unless a worker
        // that is ending still holds it (its own `Stop` deletes it).
        let Some(c) = self.configs.get(account) else { return };
        // The user: the login the account names, else who the organization's token signed in as.
        let user = c.nextcloud_user.clone().or_else(|| self.nextcloud_jobs.tokens.accepted_user(c));
        let (Some(base), Some(user)) = (c.nextcloud.as_deref().and_then(valid_nextcloud_base), user) else { return };
        let lock = self.talk_locks.entry(account.to_string()).or_default().clone();
        if let Ok(_free) = lock.try_lock() {
            worker::forget(&self.store, &base, &user);
        }
    }
}

/// The account a job is for.
fn account_of(job: &talk::Job) -> &str {
    use talk::Job::*;
    match job {
        Start { account, .. }
        | Stop { account, .. }
        | Open { account, .. }
        | Older { account, .. }
        | OpenAt { account, .. }
        | Retell { account, .. }
        | Send { account, .. }
        | Retry { account, .. }
        | Discard { account, .. }
        | MarkRead { account, .. }
        | Create { account, .. }
        | Invitation { account, .. }
        | Download { account, .. }
        | Attach { account, .. }
        | Preview { account, .. }
        | Change { account, .. }
        | Revise { account, .. }
        | Reactors { account, .. }
        | Mentions { account, .. }
        | Own { account, .. }
        | SetStatus { account, .. }
        | Predefined { account, .. }
        | Idle { account, .. }
        | Search { account, .. }
        | Setting { account, .. }
        | Remove { account, .. }
        | Pinned { account, .. }
        | SendPrivately { account, .. }
        | Poll { account, .. }
        | MakePoll { account, .. }
        | Vote { account, .. }
        | ClosePoll { account, .. }
        | Voice { account, .. }
        | Listen { account, .. }
        | Find { account, .. }
        | StartRoom { account, .. }
        | Members { account, .. }
        | AddPeople { account, .. }
        | RemoveMember { account, .. }
        | SetModerator { account, .. }
        | Parcel { account, .. }
        | Laters { account, .. }
        | MakeLater { account, .. }
        | ChangeLater { account, .. }
        | DropLater { account, .. }
        | Shared { account, .. }
        | Rule { account, .. }
        | Listed { account, .. }
        | Enter { account, .. }
        | Note { account, .. }
        | Avatar { account, .. }
        | Threads { account, .. }
        | OpenThread { account, .. }
        | ThreadOlder { account, .. }
        | ThreadSeen { account, .. }
        | Followed { account }
        | RenameThread { account, .. }
        | ThreadLevel { account, .. } => account,
    }
}

/// The answer to a job that no worker will make: what waits for one is told "not now".
fn unanswered(job: &talk::Job) -> Option<talk::Event> {
    let why = || "Conversations aren't running for this account".to_string();
    match job {
        talk::Job::Create { account, ask, .. } => Some(talk::Event::Created { account: account.clone(), ask: *ask, created: Err(why()) }),
        talk::Job::Invitation { account, id, .. } => Some(talk::Event::Answered { account: account.clone(), id: *id, error: Some(why()) }),
        talk::Job::Download { account, ask, .. } => Some(talk::Event::Downloaded { account: account.clone(), ask: *ask, result: Err(why()) }),
        talk::Job::Attach { account, ask, .. } => Some(talk::Event::Attached { account: account.clone(), ask: *ask, error: Some(why()) }),
        talk::Job::Preview { account, room, file } => {
            Some(talk::Event::Preview { account: account.clone(), room: room.clone(), file: file.clone(), answer: talk::PreviewAnswer::Later })
        }
        talk::Job::Reactors { account, ask, room, message } => {
            Some(talk::Event::Reactors { account: account.clone(), ask: *ask, room: room.clone(), message: message.to_string(), list: Vec::new() })
        }
        talk::Job::SetStatus { account, ask, .. } => Some(talk::Event::StatusSet { account: account.clone(), ask: *ask, error: Some(why()) }),
        talk::Job::Predefined { account, ask } => Some(talk::Event::Predefined { account: account.clone(), ask: *ask, list: Vec::new() }),
        talk::Job::Search { account, ask, .. } => {
            Some(talk::Event::Found { account: account.clone(), ask: *ask, hits: Vec::new(), cursor: None, error: Some(why()) })
        }
        // Nothing was made: the text stays to be sent again.
        talk::Job::SendPrivately { account, local, .. } => {
            Some(talk::Event::PrivateDone { account: account.clone(), local: local.clone(), room: None, outcome: Outcome::Offline })
        }
        // The room shown changed waits for its answer (and no other change is let through
        // meanwhile): refused here, so it's put back and can be changed again once Talk runs.
        talk::Job::Setting { account, room, setting } => Some(talk::Event::SettingDone {
            account: account.clone(),
            room: room.clone(),
            setting: setting.clone(),
            outcome: Outcome::Refused { code: 0 },
        }),
        talk::Job::Remove { account, room, what } => {
            Some(talk::Event::RemovalDone { account: account.clone(), room: room.clone(), what: *what, outcome: Outcome::Refused { code: 0 } })
        }
        talk::Job::MakePoll { account, ask, .. } | talk::Job::Vote { account, ask, .. } | talk::Job::ClosePoll { account, ask, .. } => {
            Some(talk::Event::PollDone { account: account.clone(), ask: *ask, error: Some(why()) })
        }
        talk::Job::Voice { account, ask, .. } => Some(talk::Event::VoiceSent { account: account.clone(), ask: *ask, error: Some(why()) }),
        talk::Job::Listen { account, ask, .. } => Some(talk::Event::Heard { account: account.clone(), ask: *ask, result: Err(why()) }),
        talk::Job::Find { account, ask, .. } => {
            Some(talk::Event::FoundPeople { account: account.clone(), ask: *ask, people: Vec::new(), failed: true })
        }
        // Nothing was made: what was typed stays to be asked again.
        talk::Job::StartRoom { account, ask, .. } => {
            Some(talk::Event::RoomStarted { account: account.clone(), ask: *ask, result: Err(talk::NotStarted::Offline) })
        }
        talk::Job::Members { account, room, ask } => {
            Some(talk::Event::MembersRead { account: account.clone(), room: room.clone(), ask: *ask, result: Err(why()) })
        }
        talk::Job::AddPeople { account, room, ask, people } => {
            let left = people.iter().map(|p| (p.clone(), talk::Left::Offline)).collect();
            Some(talk::Event::PeopleAdded { account: account.clone(), room: room.clone(), ask: *ask, left, opened: false })
        }
        talk::Job::RemoveMember { account, room, ask, .. } | talk::Job::SetModerator { account, room, ask, .. } => {
            Some(talk::Event::MemberChanged { account: account.clone(), room: room.clone(), ask: *ask, error: Some(talk::MemberError::Offline) })
        }
        // Nothing was shared: the files and their words stay with who gave them.
        talk::Job::Parcel { account, ask, parcel, .. } => {
            let left = (0u32..).zip(&parcel.files).map(|(file, _)| talk::ParcelLeft { file, why: why() }).collect();
            Some(talk::Event::ParcelDone { account: account.clone(), ask: *ask, left, caption_left: parcel.words().is_some() })
        }
        talk::Job::Laters { account, room, ask } => {
            Some(talk::Event::LatersRead { account: account.clone(), room: room.clone(), ask: *ask, result: Err(talk::LaterError::Offline) })
        }
        talk::Job::MakeLater { account, room, ask, .. }
        | talk::Job::ChangeLater { account, room, ask, .. }
        | talk::Job::DropLater { account, room, ask, .. } => {
            Some(talk::Event::LaterDone { account: account.clone(), room: room.clone(), ask: *ask, error: Some(talk::LaterError::Offline) })
        }
        talk::Job::Shared { account, room, ask, kind, .. } => {
            Some(talk::Event::SharedCame { account: account.clone(), room: room.clone(), ask: *ask, kind: *kind, result: Err(why()) })
        }
        talk::Job::Rule { account, room, ask, .. } => {
            Some(talk::Event::RuleDone { account: account.clone(), room: room.clone(), ask: *ask, result: Err(talk::RuleError::Offline) })
        }
        talk::Job::Listed { account, ask, .. } => Some(talk::Event::ListedFound { account: account.clone(), ask: *ask, result: Err(why()) }),
        talk::Job::Enter { account, ask, .. } | talk::Job::Note { account, ask } => {
            Some(talk::Event::Entered { account: account.clone(), ask: *ask, result: Err(talk::NotEntered::Offline) })
        }
        talk::Job::Avatar { account, room, version } => {
            Some(talk::Event::Avatar { account: account.clone(), room: room.clone(), version: version.clone(), look: None, bytes: Vec::new() })
        }
        talk::Job::OpenThread { account, room, thread: Some(thread), .. } | talk::Job::ThreadOlder { account, room, thread, .. } => {
            Some(talk::Event::Thread { account: account.clone(), room: room.clone(), thread: *thread, page: Err(why()) })
        }
        talk::Job::Followed { account } => {
            Some(talk::Event::Followed { account: account.clone(), threads: Vec::new(), more: false, error: Some(why()) })
        }
        talk::Job::RenameThread { account, room, ask, .. } | talk::Job::ThreadLevel { account, room, ask, .. } => {
            Some(talk::Event::ThreadDone { account: account.clone(), room: room.clone(), ask: *ask, error: Some(why()) })
        }
        _ => None,
    }
}
