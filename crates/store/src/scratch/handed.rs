// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Files handed to other apps (attachments opened, the pictures and video frames made of them,
//! messages printed at once), cleared as Quatrelle closes, as Outlook empties its folder of
//! attachments opened.
//!
//! The folder of each kind ([`HANDED`]) is the user's own ([`scratch_dir`](super::scratch_dir)),
//! and every Quatrelle they run shares it: another data folder (`--data`, the sample mailbox, a
//! portable copy) is another Quatrelle, whose apps may have what it handed them open still. So
//! each Quatrelle hands its files from a folder of its own in it, named by its tag (its process
//! and when it started), and holds a lock on `handed/<tag>.lock` while it runs; the system lets
//! the lock go however the process ends. A clear ([`clear_scratch`]) takes:
//!
//! - from this Quatrelle's own folders, what was handed `older_than` ago or longer;
//! - from another's whose lock is held (it runs) or was made a moment ago (it starts), nothing;
//! - from another's whose lock is free (it ended, or crashed), what was handed `older_than` ago
//!   or longer: two minutes as Quatrelle closes ([`JUST_HANDED`]), a day as it starts
//!   ([`LEFT_OVER`]);
//! - from anything else there (an older Quatrelle's files, a folder whose lock is gone), only
//!   what's a day old.
//!
//! The voice the window records ([`VOICE`]) is kept the same way, and nothing waits for it to age:
//! this Quatrelle's own goes whole as it closes, an ended one's whole at any clear, the first start
//! after it included. A Quatrelle makes its folder of recordings once it has its lock, so where
//! there is one a lock made a moment ago is looked at like any other.
//!
//! What is hostile here is what these folders hold: another program could have put anything
//! there. Nothing is followed through a link or a junction (each entry's own type): a link is
//! removed as itself, never what it names, and a kind's folder that is one isn't looked in.
//! Folders are walked [`DEPTH_MAX`] deep at most, [`ENTRIES_MAX`] entries in all. Nothing in the
//! data folders given is touched or walked. A file another app holds open (Windows refuses to
//! remove it) stays, without an error, for later.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

use super::{HANDED, JUST_HANDED, LEFT_OVER, VOICE, scratch_path, shared_dir};

/// The folder the locks are in, beside the kinds'.
pub(crate) const LOCKS: &str = "handed";
/// How deep a clear walks into a Quatrelle's folder (a print job has a folder of its own).
const DEPTH_MAX: usize = 4;
/// The most entries a clear looks at, all folders together.
const ENTRIES_MAX: usize = 100_000;
/// The longest a tag is: a process id and a time, in hexadecimal.
const TAG_MAX: usize = 40;
/// How long a Quatrelle starting waits for its new lock (a clear by an older Quatrelle may hold it
/// a moment, taking it for an ended one's): 200 tries 10 ms apart.
const LOCK_TRIES: u32 = 200;

/// This Quatrelle as the folders know it: its tag, and the lock it holds while it runs.
pub(crate) struct Instance {
    pub(crate) tag: String,
    /// Held until the process ends. `None` where it couldn't be taken, its file removed: other
    /// Quatrelles then take its folders for an older one's, cleared once a day old.
    _lock: Option<fs::File>,
}

static INSTANCE: OnceLock<Instance> = OnceLock::new();

/// This Quatrelle, its lock taken the first time it's asked for.
pub(crate) fn instance() -> &'static Instance {
    INSTANCE.get_or_init(|| {
        let tag = new_tag();
        let lock = shared_dir(LOCKS).and_then(|dir| take_lock(&dir.join(format!("{tag}.lock"))));
        Instance { tag, _lock: lock }
    })
}

/// This Quatrelle, once asked for: before, it has handed nothing over.
pub(crate) fn instance_taken() -> Option<&'static Instance> {
    INSTANCE.get()
}

/// A tag no other Quatrelle has: the process id, and the time to the nanosecond.
fn new_tag() -> String {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    format!("{}-{:x}{:08x}", std::process::id(), since.as_secs(), since.subsec_nanos())
}

/// Whether `name` is a tag ([`new_tag`]): digits, `-`, hexadecimal digits.
pub(crate) fn is_tag(name: &str) -> bool {
    let Some((pid, time)) = name.split_once('-') else { return false };
    name.len() <= TAG_MAX
        && !pid.is_empty()
        && pid.bytes().all(|b| b.is_ascii_digit())
        && !time.is_empty()
        && time.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A new lock file at `path` (never one already there, owner-only on Unix), locked.
fn take_lock(path: &Path) -> Option<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(path).ok()?;
    lock_new(file, path, LOCK_TRIES)
}

/// The lock file just made at `path`, locked within `tries` tries 10 ms apart; removed when it
/// can't be (left there free, it would make this Quatrelle one that ended, its files cleared
/// within minutes while it runs).
pub(crate) fn lock_new(file: fs::File, path: &Path, tries: u32) -> Option<fs::File> {
    for _ in 0..tries {
        match file.try_lock() {
            Ok(()) => return Some(file),
            Err(fs::TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(10)),
            Err(fs::TryLockError::Error(_)) => break,
        }
    }
    drop(file);
    let _ = fs::remove_file(path);
    None
}

/// Clear what was handed to other apps, as the module says: as Quatrelle closes, what this
/// Quatrelle and those that ended handed `older_than` ago or longer ([`JUST_HANDED`]; with
/// [`Duration::ZERO`], everything, for a portable copy or one keeping an account online only,
/// issue #4: then the pictures pasted in a Teams conversation's box too, unless another Quatrelle
/// runs); as it starts, with [`LEFT_OVER`], what those that ended left. The voice recorded goes
/// whatever its age, but this Quatrelle's own as it starts. Nothing in `keep` (the data folders).
/// How many files went.
pub fn clear_scratch(older_than: Duration, keep: &[PathBuf]) -> usize {
    clear_at(&scratch_path, &instance().tag, older_than, keep, SystemTime::now())
}

/// [`clear_scratch`] with the folders where `place` says (the user's, or a test's), as the
/// Quatrelle tagged `own`, at `now`.
pub(crate) fn clear_at(place: &dyn Fn(&str) -> Option<PathBuf>, own: &str, older_than: Duration, keep: &[PathBuf], now: SystemTime) -> usize {
    let mut walk = Walk { keep: keep.iter().filter_map(|k| fs::canonicalize(k).ok()).collect(), now, budget: ENTRIES_MAX, removed: 0 };
    let others_running = walk.sweep(place, own, older_than);
    // The pictures pasted in Teams are kept a week across starts (a message waiting may name one):
    // only a copy leaving nothing behind takes them, and not while another Quatrelle may need them.
    if older_than.is_zero()
        && !others_running
        && let Some(teams) = place("teams").filter(|d| real_dir(d))
    {
        walk.clear(&teams, Duration::ZERO, 0);
    }
    walk.removed
}

/// Whether `path` is a folder itself, not a link or a junction to one.
fn real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_dir())
}

/// Whether a file dated `at` is `older` old or more at `now` (or dated that much after it: a clock
/// put back since).
fn aged(now: SystemTime, at: SystemTime, older: Duration) -> bool {
    match now.duration_since(at) {
        Ok(age) => age >= older,
        Err(ahead) => ahead.duration() > older,
    }
}

/// A clear under way: the data folders it never touches, its clock, what it may still look at,
/// and what it removed.
struct Walk {
    keep: Vec<PathBuf>,
    now: SystemTime,
    budget: usize,
    removed: usize,
}

/// The other Quatrelles that have a lock: those running (or starting: a lock just made), and
/// those that ended, whose locks this clear holds until it's done, with their paths.
#[derive(Default)]
struct Others {
    running: HashSet<String>,
    ended: HashMap<String, (fs::File, PathBuf)>,
}

impl Walk {
    /// One more entry looked at, if there's room.
    fn spend(&mut self) -> bool {
        match self.budget.checked_sub(1) {
            Some(left) => {
                self.budget = left;
                true
            }
            None => false,
        }
    }

    /// Whether `dir` is in a data folder, or can't be told.
    fn kept(&self, dir: &Path) -> bool {
        fs::canonicalize(dir).map_or(true, |d| self.keep.iter().any(|k| d.starts_with(k)))
    }

    /// The kinds' folders cleared; whether another Quatrelle runs.
    fn sweep(&mut self, place: &dyn Fn(&str) -> Option<PathBuf>, own: &str, older_than: Duration) -> bool {
        let others = place(LOCKS).filter(|d| real_dir(d)).map(|d| self.others(&d, own, place(VOICE).as_deref())).unwrap_or_default();
        let unknown = older_than.max(LEFT_OVER);
        let mut left: HashSet<String> = HashSet::new();
        for kind in HANDED.into_iter().chain([VOICE]) {
            let Some(dir) = place(kind).filter(|d| real_dir(d) && !self.kept(d)) else { continue };
            let Ok(entries) = fs::read_dir(&dir) else { continue };
            for e in entries.flatten() {
                if !self.spend() {
                    break;
                }
                let Ok(kind_of) = e.file_type() else { continue };
                let path = e.path();
                if !kind_of.is_dir() {
                    // A file or a link of its own there (an older Quatrelle's): by its own date.
                    self.remove_if_old(&path, unknown);
                    continue;
                }
                let name = e.file_name().to_string_lossy().into_owned();
                if others.running.contains(&name) {
                    continue;
                }
                // This Quatrelle's own folder stays (it may hand another file yet); another's goes
                // once empty.
                let voice = kind == VOICE;
                let (older, depth) = if name == own {
                    // As it starts, its own recordings are of now.
                    (if voice && older_than < LEFT_OVER { Duration::ZERO } else { older_than }, 0)
                } else if others.ended.contains_key(&name) {
                    (if voice { Duration::ZERO } else { older_than }, 1)
                } else {
                    (unknown, 1)
                };
                self.clear(&path, older, depth);
                if fs::symlink_metadata(&path).is_ok() {
                    left.insert(name);
                }
            }
        }
        // An ended Quatrelle's lock (never one just made, see `others`) goes with the last of its
        // folders. Their locks are let go as `others` goes, after.
        for (tag, (_, path)) in &others.ended {
            if !left.contains(tag) {
                let _ = fs::remove_file(path);
            }
        }
        !others.running.is_empty()
    }

    /// The other Quatrelles with a lock file in `dir`; `voices` is where they keep their recordings.
    fn others(&mut self, dir: &Path, own: &str, voices: Option<&Path>) -> Others {
        let mut others = Others::default();
        let Ok(entries) = fs::read_dir(dir) else { return others };
        for e in entries.flatten() {
            if !self.spend() {
                break;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(tag) = name.strip_suffix(".lock").filter(|t| is_tag(t) && *t != own) else { continue };
            // A lock is a file of its own, never one reached through a link.
            if !e.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            // One made a moment ago may be a Quatrelle starting, about to take it: left alone
            // (held here, it would leave that one without), its folders kept as a running one's. Not
            // where it has recorded: it had taken it before.
            let made = fs::symlink_metadata(e.path()).and_then(|m| m.modified());
            let took = voices.is_some_and(|v| real_dir(v) && real_dir(&v.join(tag)));
            if !took && made.map_or(true, |at| !aged(self.now, at, JUST_HANDED)) {
                others.running.insert(tag.to_string());
                continue;
            }
            let Ok(lock) = fs::File::open(e.path()) else { continue };
            match lock.try_lock() {
                Ok(()) => {
                    others.ended.insert(tag.to_string(), (lock, e.path()));
                }
                Err(fs::TryLockError::WouldBlock) => {
                    others.running.insert(tag.to_string());
                }
                // No locks here: neither, its folders cleared once a day old.
                Err(fs::TryLockError::Error(_)) => {}
            }
        }
        others
    }

    /// The files under `dir` `older` old or more, then each folder that leaves empty (`dir` too,
    /// unless `depth` is 0). Only real folders are walked, [`DEPTH_MAX`] deep; nothing in a data
    /// folder.
    fn clear(&mut self, dir: &Path, older: Duration, depth: usize) {
        if self.kept(dir) {
            return;
        }
        if let Ok(entries) = fs::read_dir(dir) {
            for e in entries.flatten() {
                if !self.spend() {
                    break;
                }
                let Ok(kind_of) = e.file_type() else { continue };
                if kind_of.is_dir() {
                    if depth < DEPTH_MAX {
                        self.clear(&e.path(), older, depth.saturating_add(1));
                    }
                } else {
                    self.remove_if_old(&e.path(), older);
                }
            }
        }
        // Refused while anything is still in it.
        if depth > 0 {
            let _ = fs::remove_dir(dir);
        }
    }

    /// `path` removed when it's `older` old or more by its own date: a link's, never what it
    /// names. One the system won't let go (an app has it open, on Windows) stays.
    fn remove_if_old(&mut self, path: &Path, older: Duration) {
        let old = fs::symlink_metadata(path).and_then(|m| m.modified()).is_ok_and(|at| aged(self.now, at, older));
        if old && (fs::remove_file(path).is_ok() || (cfg!(windows) && writable(path) && fs::remove_file(path).is_ok())) {
            self.removed = self.removed.saturating_add(1);
        }
    }
}

/// A read-only file (an attachment is handed over read-only) made writable, for Windows to remove
/// it where it won't otherwise (a disk but NTFS's, a network share's); never through a link.
/// Whether it was.
fn writable(path: &Path) -> bool {
    let Ok(m) = fs::symlink_metadata(path) else { return false };
    if !m.is_file() || !m.permissions().readonly() {
        return false;
    }
    let mut perms = m.permissions();
    // Only on Windows, where it clears the file's read-only attribute (on Unix it would make the
    // file everyone's to write).
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    fs::set_permissions(path, perms).is_ok()
}
