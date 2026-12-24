// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The sample's chats: a made-up Nextcloud Talk (`chats/talk.rs`), Microsoft Teams
//! (`chats/teams.rs`) and Webex (`chats/webex.rs`) for the sample mailbox's account, so that all
//! three can be explored, screenshotted and tested without a server.
//!
//! They stand where the network's workers do: [`give_chats`] puts them in the session, which then
//! hands them the jobs of its chats as it gives the others to the network layer
//! ([`Session::take_jobs`]), and applies the very events a worker would report. The engine, its
//! commands and the window are the real ones, and every job gets its answer, so nothing waits.
//!
//! **Only the sample's account has them.** A job that names another account goes on to the network
//! layer untouched; a session without the sample's account is given nothing; and nothing of them is
//! kept on the disk (the settings are saved without the made-up sign-ins:
//! [`Session::settings_to_save`]). A real sign-in to Teams or Webex takes the place of the made-up one,
//! whose conversations go.
//!
//! **It says what it is.** What is written stays in this session, as the sample's mail does. What
//! only a server could do is either not offered (no link, no call, no page to open) or answered
//! with [`SAMPLE_NO_SERVER`].

use std::collections::VecDeque;

use quatrelle_model::pim::teams::TeamsSettings;
use quatrelle_model::{Event, Job, NextcloudCaps};

use super::SAMPLE_ACCOUNT;
use crate::{Prefs, Session};

mod art;
mod cast;
mod talk;
mod teams;
mod webex;

/// Why something asked in the sample's chats isn't done.
pub const SAMPLE_NO_SERVER: &str = "Not available: the sample mailbox has no server.";

/// The address of the studio's Nextcloud: a reserved name, never asked for anything.
const SERVER: &str = "https://cloud.studio.example";
/// The most jobs answered in a row: what is left waits for the next call.
const ANSWERED_AT_ONCE: usize = 1_000;

/// The made-up services of the sample, in the session.
pub(crate) struct SampleChats {
    talk: talk::Talk,
    /// Its Talk runs: the sample's account has no Nextcloud of its own, whose worker answers then.
    talking: bool,
    /// None once the user signed out of it: Teams is then as in any session.
    teams: Option<teams::Teams>,
    /// The settings of Teams without it, which are the ones saved.
    teams_before: TeamsSettings,
    /// The same of Webex, its meetings' sign-in with it.
    webex: Option<webex::Webex>,
    webex_before: webex::Before,
    /// Something was answered since the window last asked.
    answered: bool,
}

/// The sample's chats given to the session, as its servers would have answered: the rail then has
/// Teams, Talk and Webex. Nothing for a session without the sample's account.
pub fn give_chats(s: &mut Session) {
    if !s.account(SAMPLE_ACCOUNT).is_some_and(|a| a.is_local() && !a.is_data_file()) {
        return;
    }
    let (now, offset) = (s.clock.now, i64::from(s.clock.offset));
    s.sample_chats = Some(Box::new(SampleChats {
        talk: talk::Talk::new(SAMPLE_ACCOUNT, now, offset),
        talking: false,
        teams: Some(teams::Teams::new(now)),
        teams_before: s.prefs.teams.clone(),
        webex: Some(webex::Webex::new(now)),
        webex_before: webex::Before::default(),
        answered: false,
    }));
    s.apply(Event::NextcloudChecked { account: SAMPLE_ACCOUNT.into(), caps: Some(offers()), error: None, token_user: None });
    s.teams_start();
    s.webex_start();
    // Shown at once: the first frame has them.
    let jobs = s.take_jobs();
    jobs.into_iter().for_each(|j| s.push_job(j));
}

/// What the studio's Nextcloud has: everything of Talk that can be played here. Not recording a
/// voice message, whose sound would have nowhere to go.
fn offers() -> NextcloudCaps {
    NextcloudCaps {
        talk: true,
        chat: true,
        reactions: true,
        edit_messages: true,
        delete_messages: true,
        delete_messages_unlimited: true,
        chat_context: true,
        chat_read_last: true,
        chat_read_status: true,
        user_status: true,
        favorites: true,
        notification_levels: true,
        notification_calls: true,
        archived: true,
        chat_unread: true,
        room_description: true,
        clear_history: true,
        remind_me_later: true,
        pinned_messages: true,
        private_reply: true,
        polls: true,
        create_all: true,
        captions: true,
        silent: true,
        later: true,
        shared_items: true,
        note: true,
        read_only_rooms: true,
        lobby: true,
        expiration: true,
        mention_rules: true,
        room_password: true,
        threads: true,
        ..NextcloudCaps::default()
    }
}

/// `bytes`, a file of the sample's, put where the worker puts one: at `to` (the place the user
/// chose), else among the files handed to other apps, as `name`. Where it is.
#[cfg(not(target_arch = "wasm32"))]
fn kept_for_an_app(name: &str, to: Option<&str>, bytes: &[u8]) -> Result<String, String> {
    let at = match to {
        Some(to) => std::path::PathBuf::from(to),
        None => crate::store::scratch_dir("open").ok_or("The file couldn't be saved")?.join(crate::mime::sanitize_filename(name)),
    };
    crate::store::write_atomic(&at, bytes).map_err(|e| {
        log::warn!("a file of the sample's chats: {e}");
        "The file couldn't be saved".to_string()
    })?;
    at.into_os_string().into_string().map_err(|_| "The file couldn't be saved".to_string())
}

/// The browser has no folder to put it in.
#[cfg(target_arch = "wasm32")]
fn kept_for_an_app(_name: &str, _to: Option<&str>, _bytes: &[u8]) -> Result<String, String> {
    Err(SAMPLE_NO_SERVER.to_string())
}

impl Session {
    /// The made-up Talk's account, server and user, while the sample has its chats: its account is
    /// there, and has no Nextcloud of its own.
    pub(crate) fn sample_talk(&self) -> Option<(String, String, String)> {
        self.sample_chats.as_ref()?;
        let a = self.account(SAMPLE_ACCOUNT).filter(|a| a.config.nextcloud.is_none())?;
        Some((a.config.id.clone(), SERVER.to_string(), cast::RILEY.id.to_string()))
    }

    /// Whether the Talk that runs is the sample's made-up one.
    pub fn sample_talks(&self) -> bool {
        self.sample_chats.as_ref().is_some_and(|c| c.talking)
    }

    /// Whether the Teams shown is the sample's made-up one.
    pub fn sample_teams(&self) -> bool {
        self.sample_chats.as_ref().is_some_and(|c| c.teams.is_some()) && teams::Teams::is_ours(&self.prefs.teams)
    }

    /// Teams signed in to the sample's, as the session starts it; a real sign-in found in the
    /// settings is left as it is, and the made-up one given up for it.
    pub(crate) fn sample_teams_on(&mut self) {
        let Some(chats) = self.sample_chats.as_mut().filter(|c| c.teams.is_some()) else { return };
        let settings = &mut self.prefs.teams;
        if !teams::Teams::is_ours(settings) {
            if settings.signed_in {
                chats.teams = None;
                // Nothing of it stays among the real chats.
                self.teams = crate::TeamsState::default();
                return;
            }
            chats.teams_before = settings.clone();
        }
        *settings = teams::Teams::settings(&chats.teams_before);
        // That its favourites stay on this computer goes without saying.
        self.prefs.teams_local_noted = true;
    }

    /// Whether the Webex shown is the sample's made-up one: nothing of it is handed to the Webex
    /// application, and its integration isn't one to change.
    pub fn sample_webex(&self) -> bool {
        self.sample_chats.as_ref().is_some_and(|c| c.webex.is_some()) && webex::is_ours(&self.prefs)
    }

    /// Webex signed in to the sample's, as [`Session::sample_teams_on`] does of Teams: a real sign-in,
    /// were it the meetings' alone or one that lapsed, is left as it is, and the made-up one given up.
    pub(crate) fn sample_webex_on(&mut self) {
        let Some(chats) = self.sample_chats.as_mut().filter(|c| c.webex.is_some()) else { return };
        if webex::is_ours(&self.prefs) {
            return;
        }
        let Some(before) = webex::Before::of(&self.prefs) else {
            chats.webex = None;
            // Nothing of it stays among the real conversations, nor goes to the real Webex.
            self.webex_chats = crate::WebexChats::default();
            self.jobs_asked().into_iter().filter(|j| !webex::is_webex(j)).for_each(|j| self.push_job(j));
            return;
        };
        chats.webex_before = before;
        webex::sign_in(&mut self.prefs);
    }

    /// The settings to save: without the sign-ins of the sample's made-up Teams and Webex.
    pub fn settings_to_save(&self) -> Prefs {
        let mut prefs = self.prefs.clone();
        if let Some(chats) = self.sample_chats.as_ref() {
            if teams::Teams::is_ours(&prefs.teams) {
                prefs.teams = chats.teams_before.clone();
            }
            chats.webex_put_back(&mut prefs);
        }
        prefs
    }

    /// Whether the sample's chats answered something since the last call: the window draws it.
    pub fn take_sample_answered(&mut self) -> bool {
        self.sample_chats.as_mut().is_some_and(|c| std::mem::take(&mut c.answered))
    }

    /// `jobs` without those of the sample's chats, which are answered here and now.
    pub(crate) fn sample_answers(&mut self, jobs: Vec<Job>) -> Vec<Job> {
        let Some(mut chats) = self.sample_chats.take() else { return jobs };
        if self.account(SAMPLE_ACCOUNT).is_none() {
            // Its account removed, they go with it.
            if teams::Teams::is_ours(&self.prefs.teams) {
                self.teams_signed_out();
                self.prefs.teams = chats.teams_before.clone();
            }
            if webex::is_ours(&self.prefs) {
                chats.webex_put_back(&mut self.prefs);
                self.webex_chats = crate::WebexChats::default();
                self.webex_fallback();
                return jobs.into_iter().filter(|j| !webex::is_webex(j)).collect();
            }
            return jobs;
        }
        let now = self.clock.now;
        let mut rest = Vec::new();
        let mut waiting = VecDeque::from(jobs);
        let due = chats.talk.due(now).into_iter().map(|event| Event::Talk { event }).collect::<Vec<_>>();
        let mut events = due;
        for _ in 0..ANSWERED_AT_ONCE {
            chats.answered |= !events.is_empty();
            // What it is told may ask something in turn, and look at whose Teams it is.
            self.sample_chats = Some(chats);
            events.drain(..).for_each(|e| self.apply(e));
            waiting.extend(self.jobs_asked());
            match self.sample_chats.take() {
                Some(back) => chats = back,
                None => return rest.into_iter().chain(waiting).collect(),
            }
            let Some(job) = waiting.pop_front() else { break };
            match chats.answer(job, now) {
                Ok(told) => events = told,
                Err(job) => rest.push(*job),
            }
            if chats.webex.is_none() {
                // Signed out of: a sign-in from now on is the user's own, with their own integration.
                chats.webex_put_back(&mut self.prefs);
            }
        }
        self.sample_chats = Some(chats);
        // More than is answered in a row: the rest at the next call, never to the network.
        waiting.into_iter().for_each(|j| self.push_job(j));
        rest
    }
}

impl SampleChats {
    /// What a worker would report for `job`; the job back when it isn't one of the sample's chats.
    fn answer(&mut self, job: Job, now: i64) -> Result<Vec<Event>, Box<Job>> {
        match job {
            Job::Talk { job } if self.plays(&job) => Ok(self.talk.answer(job, now).into_iter().map(|event| Event::Talk { event }).collect()),
            Job::Teams { job } => {
                let Some(teams) = self.teams.as_mut() else { return Err(Box::new(Job::Teams { job })) };
                let leaves = matches!(job, quatrelle_model::pim::teams::Job::SignOut { .. });
                let told = teams.answer(job, now);
                if leaves {
                    self.teams = None;
                }
                Ok(told.into_iter().map(|event| Event::Teams { event }).collect())
            }
            job if webex::is_webex(&job) => {
                let Some(webex) = self.webex.as_mut() else {
                    return if webex::ends_ours(&job) { Ok(Vec::new()) } else { Err(Box::new(job)) };
                };
                let leaves = matches!(job, Job::WebexSignOut);
                let told = webex.answer(job, now);
                if leaves {
                    self.webex = None;
                }
                Ok(told)
            }
            other => Err(Box::new(other)),
        }
    }

    /// The settings of Webex in `prefs` as they were before the sample's, if they are the sample's.
    fn webex_put_back(&self, prefs: &mut Prefs) {
        if webex::is_ours(prefs) {
            self.webex_before.put_back(prefs);
        }
    }

    /// Whether `job` is for the made-up Talk: the sample's account's, from the start that names the
    /// made-up server to the stop.
    fn plays(&mut self, job: &quatrelle_model::pim::talk::Job) -> bool {
        use quatrelle_model::pim::talk::Job as T;
        if job.account() != SAMPLE_ACCOUNT {
            return false;
        }
        match job {
            T::Start { base, .. } => {
                self.talking = base == SERVER;
                self.talking
            }
            T::Stop { .. } => std::mem::take(&mut self.talking),
            _ => self.talking,
        }
    }
}

#[cfg(test)]
mod tests;
