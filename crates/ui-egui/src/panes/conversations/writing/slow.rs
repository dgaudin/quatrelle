// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! For the tests: files of a share that is slow to answer, or never does.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::{ChatDraft, looking};

/// The files that don't answer (each test's are in its own folder).
static HELD: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut HashSet<PathBuf>) -> T) -> T {
    f(HELD.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_or_insert_default())
}

/// `path` doesn't answer until [`answer`].
pub(crate) fn hold(path: &Path) {
    with(|h| h.insert(path.to_path_buf()));
}

pub(crate) fn answer(path: &Path) {
    with(|h| h.remove(path));
}

pub(super) fn held(path: &Path) -> bool {
    with(|h| h.contains(path))
}

/// Waits as the system would for `path`, for some seconds at most.
pub(super) fn wait(path: &Path) {
    let before = Instant::now();
    while held(path) && before.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The files `d` waits for were asked for long ago.
pub(crate) fn long_ago(d: &mut ChatDraft) {
    for lot in &mut d.looked {
        lot.since = lot.since.checked_sub(Duration::from_secs(60)).unwrap_or(lot.since);
    }
}

/// The files of `d` looked at and with its message, unless one of them is held: most tests are about
/// what comes after.
pub(super) fn settled(d: &mut ChatDraft) {
    loop {
        looking::land(d);
        if d.looked.iter().all(|l| l.left().next().is_none()) || d.looked.iter().flat_map(looking::Lot::left).any(|p| held(p)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}
