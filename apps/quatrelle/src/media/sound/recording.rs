// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The microphone recorded to a file of the user's own.
//!
//! The file is made before the microphone is opened, by a name nobody has and for the user alone
//! (0600). It is written as the microphone hears, so what was said before a crash is there and
//! reads (its header then says its length isn't known).

use std::fs::{File, OpenOptions};
use std::io;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use quatrelle_engine::store::{remove_older, scratch_dir};
use quatrelle_sound::{Format, Resampler, VOICE_RATE, WavWriter, level, remix};
use quatrelle_ui_egui::{Recording, Trouble};

use super::{Bench, Ear, contained, lock};

/// How long a recording nobody sent is kept.
const KEPT: Duration = Duration::from_secs(7 * 86_400);
/// How long a recording is, in milliseconds, before nothing but silence in it means the system
/// keeps the microphone from Quatrelle: macOS and a muted microphone give perfect silence rather
/// than an error, which no open one does.
const SILENCED: u64 = 1_000;
/// How much of the level shown is left at the next piece heard: a word is seen, not a flicker.
const FADE: f32 = 0.8;

/// A recording, under way or stopped on its own and not taken yet.
pub(super) struct Take(Arc<Mutex<State>>);

struct State {
    /// Since when the microphone is being opened; `None` once it is.
    opening: Option<Instant>,
    /// The microphone is to be closed, if it isn't yet.
    over: bool,
    /// The file, while there is one worth having.
    path: Option<PathBuf>,
    out: Option<WavWriter<File>>,
    /// From the microphone's rate to the file's.
    fit: Option<(Format, Resampler)>,
    level: f32,
    /// Nothing but perfect silence was heard.
    silent: bool,
    /// How long the recording may be, and how long it was once over, in milliseconds.
    longest: u64,
    was: u64,
    trouble: Option<Trouble>,
}

impl Take {
    /// Opens the microphone on a thread of its own, and records to a new file in `folder` (the
    /// user's own when `None`).
    pub(super) fn start(bench: &Bench, folder: Option<PathBuf>) -> Result<Self, Trouble> {
        let now = Instant::now();
        let state = Arc::new(Mutex::new(State {
            opening: Some(now),
            over: false,
            path: None,
            out: None,
            fit: None,
            level: 0.0,
            silent: true,
            longest: bench.limits.longest,
            was: 0,
            trouble: None,
        }));
        let (shared, theirs) = (state.clone(), bench.clone());
        let work = move || record(&shared, &theirs, folder);
        std::thread::Builder::new().name("sound-microphone".into()).spawn(work).map_err(|_| Trouble::NoSound)?;
        bench.never_opens(now);
        Ok(Self(state))
    }

    /// Whether the microphone is open, or being opened.
    pub(super) fn going(&self) -> bool {
        !lock(&self.0).over
    }

    pub(super) fn now(&self) -> Option<Recording> {
        let s = lock(&self.0);
        (!s.over && s.opening.is_none()).then(|| Recording { ms: s.ms(), level: s.level })
    }

    /// Stops, and gives the file.
    pub(super) fn stop(self) -> Result<PathBuf, Trouble> {
        let mut s = lock(&self.0);
        s.close();
        let path = s.path.take().ok_or(s.trouble.unwrap_or(Trouble::Lost))?;
        if s.silent && s.was >= SILENCED {
            let _ = std::fs::remove_file(&path);
            return Err(Trouble::Refused);
        }
        Ok(path)
    }

    /// Stops, and deletes the file.
    pub(super) fn discard(self) {
        let mut s = lock(&self.0);
        s.close();
        if let Some(path) = s.path.take() {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Stops, and leaves the file where it is.
    pub(super) fn leave(self) {
        lock(&self.0).close();
    }

    /// A microphone that isn't open yet and should be: its thread may be stuck for ever, and closes
    /// it if it opens after all.
    pub(super) fn give_up_if_never_open(&self, bench: &Bench) {
        let mut s = lock(&self.0);
        if s.opening.is_some_and(|since| bench.never_opens(since)) {
            s.fail(Trouble::NoSound, bench);
        }
    }
}

/// The recording's thread.
fn record(state: &Mutex<State>, bench: &Bench, folder: Option<PathBuf>) {
    let folder = folder.or_else(folder_of_the_user).filter(|f| is_folder(f));
    let (path, out) = match folder.ok_or_else(|| io::ErrorKind::NotFound.into()).and_then(|f| new_file(&f)) {
        Ok(made) => made,
        Err(e) => {
            log::warn!("no file to record to: {e}");
            lock(state).fail(Trouble::Disk, bench);
            return;
        }
    };
    {
        let mut s = lock(state);
        if s.over {
            let _ = std::fs::remove_file(path);
            return;
        }
        (s.path, s.out) = (Some(path), Some(out));
    }
    let mut ear = Listener { state, bench, looked: (bench.clock)(), last: None, patience: bench.limits.open };
    let ended = contained(|| bench.device.listen(&mut ear));
    if ear.last.is_some() {
        log::info!("the microphone is closed");
    }
    let mut s = lock(state);
    if s.over {
        // Told to stop, or long enough: the window looks at which.
        bench.wake_now();
    } else {
        s.fail(ended.err().unwrap_or(Trouble::Lost), bench);
    }
}

struct Listener<'a> {
    state: &'a Mutex<State>,
    bench: &'a Bench,
    /// When this was last looked at, by both clocks.
    looked: (Instant, SystemTime),
    /// When something was last heard, from when the microphone opened, and how long it may be
    /// before something is again.
    last: Option<Instant>,
    patience: Duration,
}

impl Ear for Listener<'_> {
    fn wanted(&self) -> bool {
        let mut s = lock(self.state);
        if !s.over && self.bench.slept(self.looked, (self.bench.clock)()) {
            s.fail(Trouble::Slept, self.bench);
        }
        !s.over
    }

    fn heard(&mut self, format: Format, samples: &[f32]) -> ControlFlow<()> {
        let mut s = lock(self.state);
        if s.over {
            return ControlFlow::Break(());
        }
        let now = (self.bench.clock)();
        if self.bench.slept(std::mem::replace(&mut self.looked, now), now) {
            // What comes with this is of after: the user may not be the one who woke it.
            log::info!("the computer slept while the microphone was open");
            s.fail(Trouble::Slept, self.bench);
            return ControlFlow::Break(());
        }
        if s.opening.take().is_some() {
            log::info!("the microphone is open: {} Hz, channels: {}", format.rate, format.channels);
            self.bench.wake_now();
        }
        let last = *self.last.get_or_insert_with(Instant::now);
        if !samples.is_empty() {
            (self.last, self.patience) = (Some(Instant::now()), self.bench.limits.still);
            if let Err(t) = s.write(format, samples) {
                s.fail(t, self.bench);
            }
        } else if last.elapsed() > self.patience {
            s.fail(Trouble::Lost, self.bench);
        }
        if s.over { ControlFlow::Break(()) } else { ControlFlow::Continue(()) }
    }
}

impl State {
    /// How long what was recorded is, in milliseconds.
    fn ms(&self) -> u64 {
        self.out.as_ref().map_or(0, WavWriter::duration)
    }

    /// Adds what was heard to the file; past the longest a recording may be, it is over.
    fn write(&mut self, format: Format, samples: &[f32]) -> Result<(), Trouble> {
        let mono = remix(samples, format.channels, 1);
        self.silent &= mono.iter().all(|&s| s == 0.0);
        self.level = level(&mono).max(self.level * FADE);
        if self.fit.as_ref().is_none_or(|(f, _)| *f != format) {
            self.fit = Some((format, Resampler::new(format.rate, VOICE_RATE, 1).ok_or(Trouble::NoSound)?));
        }
        let voice = self.fit.as_mut().map(|(_, fit)| fit.push(&mono)).unwrap_or_default();
        self.append(voice)?;
        if self.ms() >= self.longest {
            self.close();
        }
        Ok(())
    }

    fn append(&mut self, mut voice: Vec<f32>) -> Result<(), Trouble> {
        let Some(out) = &mut self.out else { return Ok(()) };
        let room = self.longest.saturating_sub(out.duration()).saturating_mul(u64::from(VOICE_RATE)) / 1000;
        voice.truncate(usize::try_from(room).unwrap_or(usize::MAX));
        out.write(&voice).map_err(|e| {
            log::warn!("the recording can't be written: {e}");
            Trouble::Disk
        })
    }

    /// The recording is over: its file is made whole, and the microphone's thread closes it at its
    /// next look. A file with nothing in it goes.
    fn close(&mut self) {
        (self.over, self.opening, self.level) = (true, None, 0.0);
        if let Some((_, mut fit)) = self.fit.take() {
            // A few hundredths of a second: lost with the disk full, not missed.
            let _ = self.append(fit.finish());
        }
        let Some(out) = self.out.take() else { return };
        self.was = out.duration();
        if let Err(e) = out.finish() {
            log::warn!("the recording's length couldn't be written in its file: {e}");
        }
        if self.was == 0
            && let Some(path) = self.path.take()
        {
            let _ = std::fs::remove_file(path);
        }
    }

    /// It stopped on its own; what was recorded can still be taken.
    fn fail(&mut self, t: Trouble, bench: &Bench) {
        self.close();
        self.trouble = Some(t);
        bench.say(t);
    }
}

/// The user's folder for recordings, made when missing.
fn folder_of_the_user() -> Option<PathBuf> {
    scratch_dir("voice")
}

/// Whether `dir` is a folder, and not a link to one: nothing is written nor deleted elsewhere.
fn is_folder(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir())
}

/// A new file in `folder`, for the user alone. One that is there already, or a link, is never
/// opened.
fn new_file(folder: &Path) -> io::Result<(PathBuf, WavWriter<File>)> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let since = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut tried = 0;
    loop {
        let name = format!("voice-{since}-{}-{}.wav", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let path = folder.join(name);
        match options.open(&path) {
            Ok(file) => {
                return WavWriter::new(file).map(|out| (path.clone(), out)).inspect_err(|_| {
                    let _ = std::fs::remove_file(&path);
                });
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && tried < 100 => tried += 1,
            Err(e) => return Err(e),
        }
    }
}

/// Deletes the recordings of more than a week ago: never sent, or left by a Quatrelle that
/// stopped. Only files of the folder itself: a link isn't followed, a folder in it isn't opened.
pub(crate) fn clear_old_recordings() {
    if let Some(folder) = folder_of_the_user() {
        let gone = clear_old(&folder, SystemTime::now());
        if gone > 0 {
            log::info!("recordings of more than a week ago deleted: {gone}");
        }
    }
}

pub(super) fn clear_old(folder: &Path, now: SystemTime) -> usize {
    if is_folder(folder) { remove_older(folder, KEPT, now) } else { 0 }
}
