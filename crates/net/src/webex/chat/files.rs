// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The files shared: their names ([`names`]), the images shown with their messages ([`pictures`]), one
//! fetched when the person asks ([`download`]), one sent with its message ([`upload`]); each of these three
//! on a thread of its own, one at a time, so that the list and the open space go on being read meanwhile. The requests themselves are in [`super::api::contents`].
//!
//! What is hostile here: the address, the name and the size of a file, and its bytes. The address is
//! asked only when it is a file's of the API, the name is made safe, the size is counted as it comes.
//! A file is the copy's: its message, of that space, that carries it. Nothing here opens one.
//!
//! A thread reports by [`Msg::File`] whatever happens to it, a panic included. The worker ended, both
//! give up at the next bytes.

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use quatrelle_model::pim::teams::{Attachment, ChatMessage, FileWhy};
use serde_json::Value;

use super::api::ApiError;
use super::api::contents::NotFetched;
use super::outbox::OutRecord;
use super::worker::{Msg, Turn, Worker};
use crate::worker::connect::fenced;

mod download;
mod names;
mod pictures;
mod upload;

pub(super) use download::fetch;
pub(super) use names::shown;
pub(super) use pictures::show;

/// What `files` keeps between turns.
#[derive(Default)]
pub(super) struct Files {
    names: names::Names,
    /// The file on its way, and those that wait.
    getting: Option<download::Get>,
    waiting: VecDeque<download::Get>,
    pictures: pictures::Pictures,
    /// The place in the outbox of the message going up.
    sending: Option<u64>,
    /// The worker ended.
    stop: Arc<AtomicBool>,
}

impl Drop for Files {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// A file asked for ([`quatrelle_model::pim::webex::Job::File`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Wanted {
    pub(super) chat: String,
    pub(super) message: String,
    pub(super) attachment: String,
    pub(super) to: Option<String>,
    pub(super) unscanned: bool,
}

/// What a file's thread says ([`super::worker::Msg::File`]).
#[derive(Debug)]
pub(crate) struct FileNews(News);

#[derive(Debug)]
enum News {
    Fetched(Result<PathBuf, NotFetched>),
    Seen(Result<Vec<u8>, NotFetched>),
    /// The message at this place in the outbox: Webex's answer.
    Sent(u64, Result<Value, ApiError>),
}

#[cfg(test)]
impl Files {
    /// Whether a thread is fetching one, or sending one.
    pub(super) fn on_its_way(&self) -> bool {
        self.getting.is_some() || self.sending.is_some() || self.pictures.on_its_way()
    }
}

#[cfg(test)]
impl FileNews {
    /// What a message sent with a file came to, for the tests: `outbox` isn't asked.
    pub(super) fn sent(&self) -> Option<(u64, Result<Value, ApiError>)> {
        if let News::Sent(seq, result) = &self.0 { Some((*seq, result.clone())) } else { None }
    }
}

/// `work` on a thread of its own, which tells the worker what it came to, or `panicked`. `false`: there
/// is no thread for it, and nothing will be told.
fn on_a_thread(w: &mut Worker, name: &str, panicked: News, work: impl FnOnce() -> News + Send + 'static) -> bool {
    // It is a request, counted as the others are.
    let now = w.now();
    w.pace.asked(now);
    let tx = w.tx.clone();
    let started = std::thread::Builder::new().name(format!("webex-{name}")).spawn(move || {
        let news = fenced(work).unwrap_or(panicked);
        let _ = tx.send(Msg::File(FileNews(news)));
    });
    started.inspect_err(|e| log::warn!("webex: no thread for a file: {e}")).is_ok()
}

pub(super) fn heard(w: &mut Worker, FileNews(news): FileNews) {
    match news {
        News::Fetched(result) => download::fetched(w, result),
        News::Seen(result) => pictures::seen(w, result),
        News::Sent(seq, result) => upload::sent(w, seq, result),
    }
}

/// `out` goes up with its file, on a thread of its own; `false`: another one is going, or nothing can be
/// sent now. Answered by [`super::outbox::uploaded`], never before this returned.
pub(super) fn upload(w: &mut Worker, out: &OutRecord) -> bool {
    upload::start(w, out)
}

/// Nothing is asked for a while: a file that would wait longer than its window can be told not to is
/// answered now (the turns don't come while Webex is waited for: an hour, at worst).
pub(super) fn held_up(w: &mut Worker) {
    if !w.files.waiting.is_empty() {
        download::next(w);
    }
    pictures::next(w);
}

/// The files that wait, the images on screen, then the names, types and sizes of those there, one at a
/// time.
pub(super) fn turn(w: &mut Worker) -> Turn {
    let turns = [download::next(w), pictures::next(w), names::turn(w)];
    let mut soonest = None;
    for turn in turns {
        match turn {
            Turn::Worked => return Turn::Worked,
            Turn::Idle(wait) => soonest = [soonest, wait].into_iter().flatten().min(),
        }
    }
    Turn::Idle(soonest)
}

/// The file `id` of `m`: its address, its name (empty: not known yet) and its size.
fn file_of<'a>(m: &'a ChatMessage, id: &str) -> Option<(&'a str, &'a str, Option<u64>)> {
    m.attachments.iter().find_map(|a| match a {
        Attachment::Shared { id: other, path: Some(path), name, size, .. } if other == id => Some((path.as_str(), name.as_str(), *size)),
        _ => None,
    })
}
