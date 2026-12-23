// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The files that are to go with a message, looked at before they do: picked, dropped, pasted, or
//! given back by a refusal. One on a network share that has just gone takes the system a minute or
//! more to answer for, so it is asked on a thread ([`look`]) and never the window's: the chips come
//! as the answers do, in the order the files were given ([`land`], at every wake), and Enter waits
//! until all of them are there ([`entered`]). What hasn't answered [`MOST`] after it was asked can't be
//! read, nor what was to be asked after it.
//!
//! An Enter that waits is for what was written then. It is let go when the text or the files change
//! and when one of them can't go; when its box is no longer on screen too, which is said: nothing is
//! sent from out of sight ([`settle`]).
//!
//! What is hostile here: the paths, and the share they are on. What it costs is bounded: a thread a
//! lot, at most [`THREADS`] at once, each ending at the first answer nobody waits for any more. One
//! asking for a file of a share that is gone may never come back: past [`MOST`] it no longer counts
//! among those, or a dead share would end by barring every other file, those of this computer too. A
//! file asked for so isn't asked for by another thread ([`Place::asks`]), so trying again holds none
//! more, and [`HELD`] at most are held in all.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::attach::Given;
use super::*;

/// How long the files given together are waited for.
const MOST: Duration = Duration::from_secs(5);
/// How long before it is said that they are looked at: most answer at once.
const UNSAID: Duration = Duration::from_millis(300);
/// The most threads asking for files at once, those held by a share that doesn't answer left out.
const THREADS: usize = 32;
/// The most threads there are, those held included.
const HELD: usize = 512;
/// How soon a file another thread is held by is asked for again, while it is waited for.
const HELD_AGAIN: Duration = Duration::from_millis(100);
/// How soon the window looks for answers again, while it waits for some.
pub(crate) const AGAIN: Duration = Duration::from_millis(30);

/// The answers so far, in the files' order: a size, or none for what can't be read.
type Sizes = Arc<Mutex<Vec<Option<u64>>>>;

/// Files given together, being looked at.
#[derive(Clone, Debug)]
pub(super) struct Lot {
    /// Those before `landed` are done with.
    files: Vec<Given>,
    landed: usize,
    sizes: Sizes,
    pub(super) since: Instant,
    /// Given back by a refusal: where the next one goes among the parts, before those added since.
    back: Option<usize>,
}

fn locked(sizes: &Sizes) -> MutexGuard<'_, Vec<Option<u64>>> {
    sizes.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Lot {
    /// Those that aren't done with.
    pub(super) fn left(&self) -> impl Iterator<Item = &PathBuf> {
        self.files.iter().skip(self.landed).map(|f| &f.path)
    }

    /// What was answered since put with the message `d`; whether that is all of it.
    fn land(&mut self, d: &mut ChatDraft) -> bool {
        let late = self.since.elapsed() >= MOST;
        while let Some(file) = self.files.get(self.landed) {
            let answer = locked(&self.sizes).get(self.landed).copied();
            let Some(size) = answer.or(late.then_some(None)) else { return false };
            self.landed += 1;
            if !attach::looked_at(d, file.clone(), size, &mut self.back) {
                break;
            }
        }
        true
    }
}

/// What a thread asks for now, and since when.
struct Asking {
    path: PathBuf,
    since: Instant,
}

impl Asking {
    fn of(path: PathBuf) -> Asking {
        Asking { path, since: Instant::now() }
    }

    /// Nobody waits for its answer any more, and it hasn't come.
    fn is_held(&self) -> bool {
        self.since.elapsed() >= MOST
    }
}

/// Every thread that asks, by its number.
static ASKING: Mutex<BTreeMap<u64, Asking>> = Mutex::new(BTreeMap::new());

fn asking() -> MutexGuard<'static, BTreeMap<u64, Asking>> {
    ASKING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A thread's place among those that ask, given back as it ends.
struct Place(u64);

impl Place {
    fn take() -> Option<Place> {
        let mut all = asking();
        if all.len() >= HELD || all.values().filter(|a| !a.is_held()).count() >= THREADS {
            return None;
        }
        let n = all.last_key_value().map_or(0, |(n, _)| n.saturating_add(1));
        all.insert(n, Asking::of(PathBuf::new()));
        Some(Place(n))
    }

    /// Whether `path` is this thread's to ask for, from now on: not while another is held by it.
    fn asks(&self, path: &Path) -> bool {
        let mut all = asking();
        if all.iter().any(|(n, a)| *n != self.0 && a.path == path && a.is_held()) {
            // It asks for nothing meanwhile: the file it had before isn't one that doesn't answer.
            all.insert(self.0, Asking::of(PathBuf::new()));
            return false;
        }
        all.insert(self.0, Asking::of(path.to_path_buf()));
        true
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        asking().remove(&self.0);
    }
}

/// For the tests: those asking for one of `paths` have been for long.
#[cfg(test)]
pub(super) fn asked_long_ago(paths: &[PathBuf]) {
    for a in asking().values_mut().filter(|a| paths.contains(&a.path)) {
        a.since = a.since.checked_sub(Duration::from_secs(60)).unwrap_or(a.since);
    }
}

/// For the tests: how many threads ask for one of `paths`.
#[cfg(test)]
pub(super) fn asking_for(paths: &[PathBuf]) -> usize {
    asking().values().filter(|a| paths.contains(&a.path)).count()
}

/// The thread that asks for `paths`, one after the other; whether there is one.
fn ask(paths: Vec<PathBuf>, sizes: &Sizes) -> bool {
    let Some(place) = Place::take() else {
        log::warn!("conversations: too many files wait for a share that doesn't answer: no more are asked for");
        return false;
    };
    let sizes = Arc::downgrade(sizes);
    let work = move || {
        for path in paths {
            while sizes.strong_count() > 0 && !place.asks(&path) {
                std::thread::sleep(HELD_AGAIN);
            }
            if sizes.strong_count() == 0 {
                return;
            }
            let size = attach::size_of(&path);
            let Some(sizes) = sizes.upgrade() else { return };
            locked(&sizes).push(size);
        }
    };
    std::thread::Builder::new().name("box-files".into()).spawn(work).is_ok()
}

/// `files`, to go with the message `d` once they were looked at; `back`: given back, so before those added since. The browser has no files.
pub(super) fn look(d: &mut ChatDraft, files: Vec<Given>, back: bool) {
    let mut back = back.then_some(0);
    if cfg!(target_arch = "wasm32") {
        let _ = files.into_iter().all(|file| attach::looked_at(d, file, None, &mut back));
        return;
    }
    if files.is_empty() {
        return;
    }
    let sizes = Sizes::default();
    if !ask(files.iter().map(|f| f.path.clone()).collect(), &sizes) {
        *locked(&sizes) = vec![None; files.len()];
    }
    d.looked.push(Lot { files, landed: 0, sizes, since: Instant::now(), back });
    #[cfg(test)]
    slow::settled(d);
}

/// The files of `d` that were looked at since, put with its message, a lot after the other.
pub(super) fn land(d: &mut ChatDraft) {
    while !d.looked.is_empty() {
        let mut lot = d.looked.remove(0);
        if !lot.land(d) {
            d.looked.insert(0, lot);
            return;
        }
    }
}

/// Enter was pressed in `d`'s box, and everything it waited for is there: once.
pub(super) fn entered(d: &mut ChatDraft) -> Option<BoxKey> {
    d.looked.is_empty().then(|| d.entered.take()).flatten().map(|_| BoxKey::Send)
}

/// At every wake: the files looked at since, in their boxes. An Enter that waits in a box no longer
/// on screen (`open`: the conversation that is, a new one's box when it is) is let go: its
/// conversation, and its thread when it was in one, for that to be said.
pub(crate) fn settle(c: &mut ConversationsUi, open: Option<&str>) -> Vec<(String, Option<String>)> {
    let shown = open.map(|o| [c.reading.key(o), c.threads.reading.key(o)]);
    let mut unsent = Vec::new();
    for (key, d) in &mut c.drafts {
        land(d);
        if !shown.as_ref().is_some_and(|s| s.contains(key)) {
            unsent.extend(d.entered.take());
        }
    }
    unsent
}

/// Whether files are being looked at: the window comes back for them ([`AGAIN`]).
pub(crate) fn waits(c: &ConversationsUi) -> bool {
    c.drafts.values().any(|d| !d.looked.is_empty())
}

/// How many messages wait for their files to go: closing Quatrelle would lose them.
pub(crate) fn unsent(c: &ConversationsUi) -> usize {
    c.drafts.values().filter(|d| d.entered.is_some()).count()
}

/// Over the box, once it takes a while: files are being looked at.
pub(super) fn line(ui: &mut Ui, t: &Tokens, d: &ChatDraft) {
    if d.looked.first().is_some_and(|l| l.since.elapsed() >= UNSAID) {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().size(12.0).color(t.dim));
            ui.label(RichText::new(tl!("Looking at the files…")).size(12.5).color(t.dim));
        });
    }
}
