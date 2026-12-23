// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A file the person asks for, fetched and saved: where they chose, or in the folder of files handed to
//! other applications. One at a time; the others wait. A file the organisation's antivirus is still at is
//! asked for again as Webex says, for [`SCANNED_WITHIN`] at most: nothing sleeps for it, the worker's
//! turns do. Each one asked for is answered once.

use std::path::Path;

use quatrelle_model::pim::teams::{FileOutcome, FileWhy, PATH_MAX};
use quatrelle_model::pim::webex::{Event, WEBEX_FILE_MAX};

use super::*;
use crate::webex::access::locked;
use crate::webex::chat::api::contents::Place;

/// The most files that wait.
const WAITING: usize = 8;
/// How long the antivirus is waited for.
const SCANNED_WITHIN: Duration = Duration::from_secs(60);
/// How long until the next try when Webex doesn't say, in seconds.
const AGAIN: u64 = 10;
/// A wait of the worker's longer than this is said, not waited out.
const PATIENCE: Duration = Duration::from_secs(10);

/// A file on its way, or that waits.
pub(super) struct Get {
    wanted: Wanted,
    address: String,
    place: Place,
    not_before: Duration,
    /// When the antivirus is waited for no longer.
    until: Option<Duration>,
}

/// A file is to be fetched: answered by [`Event::File`].
pub(in crate::webex::chat) fn fetch(w: &mut Worker, wanted: Wanted) {
    match get_of(w, wanted) {
        Ok(None) => {}
        Ok(Some(get)) => {
            w.files.waiting.push_back(get);
            next(w);
        }
        Err((wanted, why)) => tell(w, wanted, failed(why)),
    }
}

/// What to fetch for `wanted`, or why not; none: it is on its way already.
fn get_of(w: &Worker, wanted: Wanted) -> Result<Option<Get>, (Wanted, FileWhy)> {
    if let Some(why) = held(w) {
        return Err((wanted, why));
    }
    if w.files.getting.iter().chain(&w.files.waiting).any(|g| g.wanted == wanted) {
        return Ok(None);
    }
    if w.files.waiting.len() >= WAITING {
        return Err((wanted, FileWhy::Busy));
    }
    let message = w.sync.spaces.get(&wanted.chat).and_then(|r| w.copy.message(r, &wanted.message));
    let Some((address, name, size)) = message.as_ref().and_then(|m| file_of(m, &wanted.attachment)) else {
        return Err((wanted, FileWhy::Gone));
    };
    if !w.api.has_file(address) {
        return Err((wanted, FileWhy::Refused));
    }
    if size.is_some_and(|n| n > WEBEX_FILE_MAX) {
        return Err((wanted, FileWhy::TooBig));
    }
    let place = match &wanted.to {
        Some(to) if to.len() > PATH_MAX || to.chars().any(char::is_control) || !Path::new(to).is_absolute() => {
            return Err((wanted, FileWhy::Refused));
        }
        Some(to) => Place::At(PathBuf::from(to)),
        None => match w.d.files_dir.clone().or_else(|| quatrelle_store::scratch_dir("open")) {
            Some(dir) => Place::In(dir, name.to_string()),
            None => return Err((wanted, FileWhy::NoRoom)),
        },
    };
    Ok(Some(Get { address: address.to_string(), place, not_before: Duration::ZERO, until: None, wanted }))
}

/// Why nothing can be fetched for now.
fn held(w: &Worker) -> Option<FileWhy> {
    if w.offline || w.theirs != Some(true) {
        return Some(FileWhy::Offline);
    }
    w.blocked()
        .filter(|wait| *wait > PATIENCE)
        .map(|_| if locked(&w.api.access).paused(w.unix()).is_some() { FileWhy::Busy } else { FileWhy::Offline })
}

/// The next file goes, when none does.
pub(super) fn next(w: &mut Worker) -> Turn {
    if let Some(why) = held(w) {
        for get in std::mem::take(&mut w.files.waiting) {
            tell(w, get.wanted, failed(why));
        }
        return Turn::Idle(None);
    }
    let now = w.now();
    if w.files.getting.is_some() || w.blocked().is_some() {
        return Turn::Idle(None);
    }
    let Some(i) = w.files.waiting.iter().position(|g| g.not_before <= now) else {
        return Turn::Idle(w.files.waiting.iter().map(|g| g.not_before.saturating_sub(now)).min());
    };
    let Some(get) = w.files.waiting.remove(i) else { return Turn::Idle(None) };
    let mut line = w.api.line(w.d.clock.clone(), w.files.stop.clone());
    let (address, unscanned, place) = (get.address.clone(), get.wanted.unscanned, get.place.clone());
    let panicked = News::Fetched(Err(NotFetched::Why(FileWhy::Refused, None)));
    if on_a_thread(w, "file", panicked, move || News::Fetched(line.fetch(&address, unscanned, &place))) {
        w.files.getting = Some(get);
    } else {
        tell(w, get.wanted, failed(FileWhy::Busy));
    }
    Turn::Worked
}

/// The file on its way came to this.
pub(super) fn fetched(w: &mut Worker, result: Result<PathBuf, NotFetched>) {
    let Some(mut get) = w.files.getting.take() else { return };
    let outcome = match result {
        Ok(path) => match path.into_os_string().into_string() {
            Ok(path) => FileOutcome::Saved { path },
            Err(_) => failed(FileWhy::Refused),
        },
        Err(NotFetched::Scanning(wait)) => {
            let now = w.now();
            let until = get.until.unwrap_or(now.saturating_add(SCANNED_WITHIN));
            let next = now.saturating_add(Duration::from_secs(wait.unwrap_or(AGAIN).max(1)));
            if next <= until {
                (get.until, get.not_before) = (Some(until), next);
                w.files.waiting.push_back(get);
                return;
            }
            failed(FileWhy::Scanning)
        }
        Err(NotFetched::Why(why, code)) => FileOutcome::Failed { why, code },
        Err(NotFetched::Api(e)) => {
            w.trouble(&e);
            failed(if matches!(e, ApiError::Busy { .. }) { FileWhy::Busy } else { FileWhy::Offline })
        }
    };
    log::info!("webex: a file fetched: {}", if matches!(outcome, FileOutcome::Saved { .. }) { "saved" } else { "not saved" });
    tell(w, get.wanted, outcome);
    next(w);
}

fn failed(why: FileWhy) -> FileOutcome {
    FileOutcome::Failed { why, code: None }
}

fn tell(w: &Worker, wanted: Wanted, outcome: FileOutcome) {
    let Wanted { chat, message, attachment, .. } = wanted;
    w.emit(Event::File { chat, message, attachment, outcome });
}
