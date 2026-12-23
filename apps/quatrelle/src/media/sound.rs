// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The computer's microphone and speakers, as the window asks for them ([`Audio`]).
//!
//! * [`Sound`] is what the window holds. It never waits: a recording (`sound/recording.rs`) and a
//!   sound played (`sound/playing.rs`) each have a thread, which opens the device, works with it and
//!   closes it. A device that isn't there after a few seconds is [`Trouble::NoSound`], whatever
//!   its thread is stuck in.
//! * A [`Device`] is the way to the hardware: the sound server's own protocol on Linux and the
//!   BSDs (`sound/pulse.rs`), so no library of the system is linked; WASAPI on Windows
//!   (`sound/cpal.rs`). **None on macOS yet**: every release of `cpal` that has what this needs
//!   links two functions macOS has only had since 14.2, and an app that links them doesn't start
//!   on the older ones Quatrelle runs on.
//!
//! **The microphone** is opened by [`Audio::record`] only, which the window calls on the user's
//! click. It is closed as soon as the recording is stopped, let go, long enough or in trouble, and
//! when [`Sound`] is dropped: the thread looks every [`TICK`]. So it is once the computer slept
//! ([`Limits::asleep`]): it may wake locked, with nobody there. No command, option or variable
//! opens it, and in the tests there is no way to the real one ([`Sound::of_this_computer`]).
#![cfg_attr(target_os = "macos", allow(dead_code))]

use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use quatrelle_sound::Format;
use quatrelle_ui_egui::{Audio, Playing, Recording, SPEEDS, Trouble};

#[cfg(windows)]
mod cpal;
mod playing;
#[cfg(all(unix, not(target_os = "macos")))]
mod pulse;
mod recording;
#[cfg(test)]
mod tests;

/// How often a device's thread looks at whether it is to go on.
const TICK: Duration = Duration::from_millis(20);
/// How much of a sound a device is given ahead of what is heard: enough for a busy computer, short
/// enough for its place on the screen to be the one heard.
#[cfg(not(target_os = "macos"))]
const AHEAD: Duration = Duration::from_millis(200);

/// Wakes the window, after a while. Called with a recording's or a sound's lock held: it asks
/// nothing of [`Sound`].
type Wake = Arc<dyn Fn(Duration) + Send + Sync>;
/// The time, by the clock that only goes on and by the system's. While the computer sleeps the first
/// stands still on Linux and goes on on Windows; the second always goes on.
type Clock = Arc<dyn Fn() -> (Instant, SystemTime) + Send + Sync>;

/// The way to a computer's microphone and speakers. Each call works on the thread it is made on,
/// and has closed the device when it returns.
trait Device: Send + Sync {
    /// Opens the microphone and gives `ear` what it hears, until that says to stop.
    fn listen(&self, ear: &mut dyn Ear) -> Result<(), Trouble>;
    /// Opens the speakers and plays what `voice` gives, until that says to stop.
    fn speak(&self, voice: &mut dyn Voice) -> Result<(), Trouble>;
}

/// Takes what a microphone hears.
trait Ear {
    /// Whether the microphone is still to be opened: it was let go, or given up, while the device
    /// took its time. Asked last thing before it is.
    fn wanted(&self) -> bool;
    /// What was heard since the last call, interleaved. Called at least every [`TICK`] once the
    /// microphone is open, with nothing when nothing was heard.
    fn heard(&mut self, format: Format, samples: &[f32]) -> ControlFlow<()>;
    /// The system says whether the microphone is muted. Windows isn't asked.
    #[cfg_attr(windows, allow(dead_code))]
    fn muted(&mut self, muted: bool);
}

/// Gives what is to be heard.
trait Voice {
    /// `waiting` of the samples given (for each channel) aren't heard yet, and there is room for
    /// `room` more. Called at least every [`TICK`] once the speakers are open.
    fn turn(&mut self, format: Format, waiting: usize, room: usize) -> Next;
}

/// What the speakers are to do.
#[derive(Debug, PartialEq)]
enum Next {
    /// Play these after the others: interleaved, no more than there was room for.
    More(Vec<f32>),
    /// Forget what was given and isn't heard yet: the sound goes on from another place.
    Forget,
    /// The sound is over: play what is left, and say when nothing is waiting any more.
    Over,
    /// Close.
    Stop,
}

/// How long things may take.
#[derive(Clone, Copy, Debug)]
struct Limits {
    /// A device to open, and an open one to give or take something for the first time: wireless
    /// headphones take a while.
    open: Duration,
    /// One that did to give or take nothing more, before it is held to be gone: PipeWire says
    /// nothing of a microphone unplugged.
    still: Duration,
    /// Between two looks of the microphone's thread, before it is held that the computer slept. Far
    /// past a [`TICK`], for a computer too busy to give the thread its turn.
    asleep: Duration,
    /// A recording, in milliseconds.
    longest: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self { open: Duration::from_secs(5), still: Duration::from_secs(2), asleep: Duration::from_secs(6), longest: 10 * 60 * 1000 }
    }
}

/// What a recording's or a sound's thread needs besides its own state.
#[derive(Clone)]
struct Bench {
    device: Arc<dyn Device>,
    limits: Limits,
    wake: Wake,
    clock: Clock,
    /// What went wrong and the window hasn't been told.
    trouble: Arc<Mutex<Option<Trouble>>>,
}

impl Bench {
    /// Something went wrong: the window is woken to say it.
    fn say(&self, t: Trouble) {
        lock(&self.trouble).get_or_insert(t);
        self.wake_now();
    }

    fn wake_now(&self) {
        (self.wake)(Duration::ZERO);
    }

    /// Whether a device being opened since then never will be. Until that is known the window is to
    /// look again: asked at each frame, as a frame drawn meanwhile forgets the one asked before.
    fn never_opens(&self, since: Instant) -> bool {
        let left = self.limits.open.saturating_sub(since.elapsed());
        if !left.is_zero() {
            (self.wake)(left + TICK);
        }
        left.is_zero()
    }

    /// Whether the computer slept between these two looks: by either clock, as it depends on the
    /// system which one goes on meanwhile. A clock set back says nothing.
    fn slept(&self, before: (Instant, SystemTime), now: (Instant, SystemTime)) -> bool {
        let (gone, by_the_wall) = (now.0.saturating_duration_since(before.0), now.1.duration_since(before.1).unwrap_or_default());
        gone.max(by_the_wall) > self.limits.asleep
    }
}

/// The computer's sound: one recording and one sound at a time.
pub(crate) struct Sound {
    bench: Bench,
    /// Where recordings are written: the user's own folder for them when `None`.
    folder: Option<PathBuf>,
    recording: Option<recording::Take>,
    playing: Option<playing::Play>,
    speed: u16,
}

impl Sound {
    /// The sound of the computer Quatrelle runs on, if there is a way to it here; it wakes the
    /// window of `ctx`. In the tests there is none, so that no test opens a real microphone or is
    /// heard.
    pub(crate) fn of_this_computer(ctx: &egui::Context) -> Option<Self> {
        if cfg!(test) {
            return None;
        }
        let ctx = ctx.clone();
        this_computer().map(|device| Self::new(device, Limits::default(), None, Arc::new(move |after| ctx.request_repaint_after(after))))
    }

    fn new(device: Arc<dyn Device>, limits: Limits, folder: Option<PathBuf>, wake: Wake) -> Self {
        let clock: Clock = Arc::new(|| (Instant::now(), SystemTime::now()));
        let bench = Bench { device, limits, wake, clock, trouble: Arc::default() };
        Self { bench, folder, recording: None, playing: None, speed: SPEEDS[0] }
    }

    /// A trouble the caller is told of isn't told again.
    fn told(&self, t: Trouble) -> Trouble {
        let mut waiting = lock(&self.bench.trouble);
        if *waiting == Some(t) {
            *waiting = None;
        }
        t
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn this_computer() -> Option<Arc<dyn Device>> {
    Some(Arc::new(pulse::Pulse::default()))
}

#[cfg(windows)]
fn this_computer() -> Option<Arc<dyn Device>> {
    Some(Arc::new(cpal::Wasapi))
}

#[cfg(target_os = "macos")]
fn this_computer() -> Option<Arc<dyn Device>> {
    None
}

impl Audio for Sound {
    fn record(&mut self) -> Result<(), Trouble> {
        self.pause();
        if self.recording.as_ref().is_some_and(recording::Take::going) {
            return Ok(());
        }
        // One that stopped on its own and that nobody took.
        self.discard();
        self.recording = Some(recording::Take::start(&self.bench, self.folder.clone())?);
        Ok(())
    }

    fn recording(&self) -> Option<Recording> {
        self.recording.as_ref().and_then(recording::Take::now)
    }

    fn stop(&mut self) -> Result<PathBuf, Trouble> {
        let Some(take) = self.recording.take() else { return Err(Trouble::Lost) };
        take.stop().map_err(|t| self.told(t))
    }

    fn discard(&mut self) {
        if let Some(take) = self.recording.take() {
            take.discard();
        }
    }

    fn play(&mut self, id: &str, sound: Arc<[u8]>, from_ms: u64) -> Result<(), Trouble> {
        self.pause();
        let play = self.playing.insert(playing::Play::new(id, sound, from_ms, self.speed));
        play.start(&self.bench)
    }

    fn pause(&mut self) {
        if let Some(p) = &self.playing {
            p.pause();
        }
    }

    fn resume(&mut self) {
        if let Some(p) = &self.playing
            && let Err(t) = p.resume(&self.bench)
        {
            self.bench.say(t);
        }
    }

    fn seek(&mut self, ms: u64) {
        if let Some(p) = &self.playing
            && let Err(t) = p.seek(&self.bench, ms)
        {
            self.bench.say(t);
        }
    }

    fn speed(&mut self, percent: u16) {
        if SPEEDS.contains(&percent) {
            self.speed = percent;
            if let Some(p) = &self.playing {
                p.speed(percent);
            }
        }
    }

    fn playing(&self) -> Option<Playing> {
        self.playing.as_ref().map(playing::Play::now)
    }

    /// Asked at each frame: this is where a device that never opened is given up.
    fn take_trouble(&mut self) -> Option<Trouble> {
        if let Some(r) = &self.recording {
            r.give_up_if_never_open(&self.bench);
        }
        if let Some(p) = &self.playing {
            p.give_up_if_never_open(&self.bench);
        }
        lock(&self.bench.trouble).take()
    }
}

impl Drop for Sound {
    /// The microphone and the speakers are closed, and what was being recorded is deleted: no
    /// window is there any more to show it.
    fn drop(&mut self) {
        self.pause();
        self.discard();
    }
}

/// Runs a device's work, a third party's code in it: one that panics is a device lost.
fn contained(work: impl FnOnce() -> Result<(), Trouble>) -> Result<(), Trouble> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or(Err(Trouble::Lost))
}

/// A thread that panicked with the lock held left nothing half done that matters here.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
