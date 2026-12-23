// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The microphone recorded to a file of the user's own.
//!
//! The file is made before the microphone is opened, by a name nobody has and for the user alone
//! (0600), in a folder of this Quatrelle's own ([`VOICE`]). It is written as the microphone hears.
//!
//! **No voice stays where nobody sees it.** A recording is shown by the window that made it and by no
//! other: what is left as Quatrelle closes is deleted there, and what one left that was killed at
//! the next start (`store/scratch/handed.rs`, which knows which Quatrelles run).

use std::fs::{File, OpenOptions};
use std::io;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use quatrelle_engine::store::{VOICE, scratch_dir};
use quatrelle_sound::{Format, Resampler, VOICE_RATE, WavWriter, level, remix};
use quatrelle_ui_egui::{Recording, Trouble};

use super::{Bench, Ear, contained, lock};

/// How long a microphone gives perfect silence, in milliseconds, before the user is told that it may
/// be muted: one that is gives zeros rather than an error, which an open one never hears. Some take
/// up to two seconds to wake and give zeros meanwhile, and those that filter the noise out give
/// zeros between two sentences: said sooner, it would come and go as one speaks. Where the system
/// says itself that it is muted, nothing is waited for.
const HUSHED: u64 = 3_000;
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
    /// Where in the recording the perfect silence heard now began, in milliseconds; none while
    /// something is heard.
    hushed: Option<u64>,
    /// The system says the microphone is muted, and nothing was heard since.
    muted: bool,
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
            hushed: Some(0),
            muted: false,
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
        (!s.over && s.opening.is_none()).then(|| Recording { ms: s.ms(), level: s.level, quiet: s.quiet() })
    }

    /// Stops, and gives the file.
    pub(super) fn stop(self) -> Result<PathBuf, Trouble> {
        let mut s = lock(&self.0);
        s.close();
        let path = s.path.take().ok_or(s.trouble.unwrap_or(Trouble::Lost))?;
        if s.silent {
            // No voice in it: why, rather than a message of silence.
            let _ = std::fs::remove_file(&path);
            return Err(if s.muted { Trouble::Muted } else { Trouble::Silent });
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

    fn muted(&mut self, muted: bool) {
        let mut s = lock(self.state);
        if s.muted != muted {
            log::info!("the system says the microphone is {}", if muted { "muted" } else { "on" });
        }
        if std::mem::replace(&mut s.muted, muted) && !muted {
            // Turned on: it has the time to wake.
            s.hushed = Some(s.ms());
        }
    }
}

impl State {
    /// How long what was recorded is, in milliseconds.
    fn ms(&self) -> u64 {
        self.out.as_ref().map_or(0, WavWriter::duration)
    }

    /// What is said of a microphone that gives nothing but silence, once it is sure enough.
    fn quiet(&self) -> Option<Trouble> {
        let since = self.hushed?;
        if self.muted {
            return Some(Trouble::Muted);
        }
        (self.ms().saturating_sub(since) >= HUSHED).then_some(Trouble::Silent)
    }

    /// Adds what was heard to the file; past the longest a recording may be, it is over.
    fn write(&mut self, format: Format, samples: &[f32]) -> Result<(), Trouble> {
        let mono = remix(samples, format.channels, 1);
        if mono.iter().all(|&s| s == 0.0) {
            self.hushed = self.hushed.or(Some(self.ms()));
        } else {
            (self.silent, self.hushed, self.muted) = (false, None, false);
        }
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

/// This Quatrelle's own folder for recordings, made when missing; none when the user's, which it is
/// in, is a link to another.
fn folder_of_the_user() -> Option<PathBuf> {
    scratch_dir(VOICE).filter(|own| own.parent().is_some_and(is_folder))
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
