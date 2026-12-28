// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The pool: the jobs on the user's own Nextcloud files ([`cloud::Job`]), each answered by its
//! [`cloud::Event`]. The short calls (a listing, a link made, read, changed or taken off) run on
//! the thread of Nextcloud's calls, in the order they came: a link is changed after it is made,
//! and taken off after it is changed. A file going down ([`cloud::Job::Fetch`]) or up
//! ([`cloud::Job::Upload`]) has a thread of its own, [`MAX_TRANSFERS`] of an account at a time;
//! one past them is refused, not queued. So has what looks through all the folders
//! ([`cloud::Job::is_search`]), which may take the server a while: a folder opened meanwhile is
//! listed at once. Every call needs the account signed in: without, it is
//! answered [`NextcloudError::SignIn`] and nothing is sent.

use std::path::Path;
use std::sync::atomic::AtomicUsize;

use quatrelle_model::NextcloudError;
use quatrelle_model::job::cloud::{self, COPY_MAX, MAX_TRANSFERS};

use super::*;
use crate::worker::connect::fenced;

/// Why a transfer past [`MAX_TRANSFERS`] of an account is refused.
pub(super) const TOO_MANY: &str = "Too many files are going up or down: wait for one to end";
/// Why a search past as many of an account is refused (the engine asks for no more than three).
const TOO_MANY_SEARCHES: &str = "Too many searches are going: wait for one to end";
/// Why a transfer that stopped on an error nobody thought of is answered in failure.
const STOPPED: &str = "The file transfer stopped on an error; try again";
/// The same of a search.
const SEARCH_STOPPED: &str = "The search stopped on an error; try again";

/// A transfer's (or a search's) place among its account's [`MAX_TRANSFERS`]: given back when
/// dropped, the transfer ended or its thread gone (a panic included).
struct Place(Arc<AtomicUsize>);

impl Place {
    /// A place in `count`, when one is free.
    fn take(count: &Arc<AtomicUsize>) -> Option<Place> {
        change(count, |n| (n < MAX_TRANSFERS).then(|| n.saturating_add(1))).then(|| Place(count.clone()))
    }
}

/// Change `count` by `step` as one step, unless `step` says no (`None`): whether it changed.
/// (A `compare_exchange_weak` loop: `fetch_update` is deprecated on nightly.)
fn change(count: &AtomicUsize, step: impl Fn(usize) -> Option<usize>) -> bool {
    let mut seen = count.load(Ordering::Acquire);
    loop {
        let Some(next) = step(seen) else { return false };
        match count.compare_exchange_weak(seen, next, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return true,
            Err(now) => seen = now,
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        change(&self.0, |n| Some(n.saturating_sub(1)));
    }
}

/// A call on the user's files (List, Share, Check, Set, Unshare on the ordered thread; Fetch and
/// Upload on their own): its answer.
pub(super) fn cloud_call(job: cloud::Job, creds: &Arc<dyn Credentials>, client: &Client, tokens: &OrgTokens) -> Event {
    // The client, signed in, or why not: nothing is sent without. The files are named by the
    // user's id, which an app password's login may not be.
    let signed = |account: &AccountConfig| {
        talk(client(account, creds.clone()).ok_or_else(no_server)).map(|nextcloud| tokens.with_app_user_id(account, nextcloud))
    };
    let event = match job {
        cloud::Job::List { ask, account, of } => {
            let result = signed(&account).and_then(|nextcloud| match &of {
                cloud::Place::Folder(path) => nextcloud.dav_list(path),
                of => nextcloud.dav_find(of),
            });
            cloud::Event::Listed { ask, account: account.id, result }
        }
        cloud::Job::Share { ask, account, path, label, rights, password } => {
            let result = signed(&account).and_then(|nextcloud| nextcloud.link_create(&path, &label, &rights, password.as_ref()));
            cloud::Event::Shared { ask, account: account.id, result }
        }
        cloud::Job::Check { ask, account, link } => {
            let result = signed(&account).and_then(|nextcloud| nextcloud.link_check(&link));
            cloud::Event::Checked { ask, account: account.id, result }
        }
        cloud::Job::Set { ask, account, link, rights, password } => {
            let result = signed(&account).and_then(|nextcloud| nextcloud.link_set(&link, &rights, &password));
            cloud::Event::Set { ask, account: account.id, result }
        }
        cloud::Job::Unshare { account, link } => {
            let result = signed(&account).and_then(|nextcloud| nextcloud.link_delete(&link));
            cloud::Event::Unshared { account: account.id, link, result }
        }
        cloud::Job::Fetch { ask, account, path } => {
            let result = match file_name(&path) {
                Some(name) => signed(&account).and_then(|nextcloud| nextcloud.dav_get_bytes(&path, COPY_MAX)).map(|bytes| (name, bytes)),
                None => Err(NextcloudError::Failed("No file was named to download".into())),
            };
            cloud::Event::Fetched { ask, account: account.id, result }
        }
        cloud::Job::Upload { ask, account, file, folder } => {
            let result = signed(&account).and_then(|nextcloud| nextcloud.cloud_upload(Path::new(&file), &folder));
            cloud::Event::Uploaded { ask, account: account.id, result }
        }
    };
    Event::Cloud { event }
}

/// The last segment of `path`, the file's name; `None` when there is none.
fn file_name(path: &str) -> Option<String> {
    path.trim_end_matches('/').rsplit('/').next().filter(|name| !name.is_empty()).map(str::to_string)
}

impl Pool {
    /// A file going down or up ([`cloud::Job::is_transfer`]), or a search
    /// ([`cloud::Job::is_search`]), on a thread of its own, its work fenced: a panic is answered in
    /// failure and gives its place back. Past [`MAX_TRANSFERS`] of the account, or with no thread
    /// to run it, the job is answered at once.
    pub(in crate::worker) fn cloud_apart(&mut self, job: cloud::Job) {
        let account = match &job {
            cloud::Job::List { account, .. }
            | cloud::Job::Share { account, .. }
            | cloud::Job::Check { account, .. }
            | cloud::Job::Set { account, .. }
            | cloud::Job::Unshare { account, .. }
            | cloud::Job::Fetch { account, .. }
            | cloud::Job::Upload { account, .. } => account.id.clone(),
        };
        let search = job.is_search();
        let places = if search { &mut self.nextcloud_jobs.searches } else { &mut self.nextcloud_jobs.transfers };
        let count = places.entry(account).or_default().clone();
        let Some(place) = Place::take(&count) else {
            let why = if search { TOO_MANY_SEARCHES } else { TOO_MANY };
            return self.sink.emit(Event::Cloud { event: job.refused(NextcloudError::Failed(why.into())) });
        };
        let unrun = job.clone();
        let (sink, creds, client) = (self.sink.clone(), self.creds.clone(), self.nextcloud_jobs.client.clone());
        let tokens = self.nextcloud_jobs.tokens.clone();
        let (name, stopped) = if search { ("nextcloud-search", SEARCH_STOPPED) } else { ("nextcloud-transfer", STOPPED) };
        let spawned = self.own_thread(name, move || {
            let failed = job.clone();
            let answer = fenced(|| cloud_call(job, &creds, &client, &tokens))
                .unwrap_or_else(|| Event::Cloud { event: failed.refused(NextcloudError::Failed(stopped.into())) });
            // Given back before the answer: whoever hears it may start the next at once.
            drop(place);
            sink.emit(answer);
        });
        if let Err(e) = spawned {
            self.sink.emit(Event::Cloud { event: unrun.refused(NextcloudError::Failed(e.to_string())) });
        }
    }
}
