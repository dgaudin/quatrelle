// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The computer's sound on a made-up device ([`Fake`]): no test opens a real microphone, nor is
//! heard. A test waits for a state, never for a while.

use std::path::Path;
use std::sync::Condvar;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

mod playing;
mod recording;

/// A microphone and speakers that do as the test says.
#[derive(Default)]
struct Fake {
    now: Mutex<Now>,
    changed: Condvar,
    /// How many times one was asked to open, how many times each did, how many are open, and how
    /// many times the microphone wasn't opened, nobody wanting it any more.
    asked: AtomicUsize,
    passed: AtomicUsize,
    listened: AtomicUsize,
    spoke: AtomicUsize,
    open: AtomicUsize,
}

#[derive(Default)]
struct Now {
    /// The device doesn't answer.
    stuck: bool,
    /// It can't be opened.
    refuse: Option<Trouble>,
    /// It goes away, or its code panics.
    gone: bool,
    broken: bool,
    /// What the microphone hears next, and what the system says of it.
    heard: Vec<f32>,
    muted: Option<bool>,
    /// What the speakers were given and haven't played, what they played, and how many more
    /// samples (for each channel) they may play: the time that goes by.
    waiting: Vec<f32>,
    played: Vec<f32>,
    time: usize,
    /// What the speakers were told to forget.
    forgotten: usize,
}

/// The made-up device's shape: not a recording's, nor the sounds' of these tests.
const SHAPE: Format = Format { channels: 2, rate: 48_000 };
/// How much the made-up speakers take ahead, in samples: 200 ms.
const TAKEN: usize = 9_600;

/// Counts a device as open for as long as it is.
struct Open<'a>(&'a AtomicUsize);

impl<'a> Open<'a> {
    fn new(open: &'a AtomicUsize) -> Self {
        open.fetch_add(1, Ordering::SeqCst);
        Self(open)
    }
}

impl Drop for Open<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Fake {
    fn set(&self, change: impl FnOnce(&mut Now)) {
        change(&mut lock(&self.now));
        self.changed.notify_all();
    }

    /// Answers as the test says.
    fn answers(&self) -> Result<(), Trouble> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let now = self.changed.wait_while(lock(&self.now), |n| n.stuck).unwrap_or_else(PoisonError::into_inner);
        now.refuse.map_or(Ok(()), Err)
    }

    /// Opens.
    fn opened(&self, count: &AtomicUsize) -> Open<'_> {
        count.fetch_add(1, Ordering::SeqCst);
        Open::new(&self.open)
    }

    /// The device's next look at the test, or the test's next change.
    fn next(&self) -> Result<MutexGuard<'_, Now>, Trouble> {
        let (now, _) = self.changed.wait_timeout(lock(&self.now), Duration::from_millis(1)).unwrap_or_else(PoisonError::into_inner);
        assert!(!now.broken, "the made-up device panics, as the test says");
        if now.gone { Err(Trouble::Lost) } else { Ok(now) }
    }

    fn is_open(&self) -> bool {
        self.open.load(Ordering::SeqCst) > 0
    }

    /// The microphone hears `ms` milliseconds of a voice.
    fn hear(&self, ms: usize) {
        self.set(|n| n.heard.extend(voice(SHAPE.rate as usize * ms / 1000).into_iter().flat_map(|s| [s, s])));
    }

    /// The microphone gives `ms` milliseconds of perfect silence.
    fn hush(&self, ms: usize) {
        self.set(|n| n.heard.extend(vec![0.0; SHAPE.rate as usize * ms / 1000 * 2]));
    }

    /// `ms` milliseconds go by for the speakers.
    fn pass(&self, ms: usize) {
        self.set(|n| n.time += SHAPE.rate as usize * ms / 1000);
    }

    /// How much was played, in milliseconds.
    fn played(&self) -> usize {
        lock(&self.now).played.len() / 2 * 1000 / SHAPE.rate as usize
    }
}

impl Device for Fake {
    fn listen(&self, ear: &mut dyn Ear) -> Result<(), Trouble> {
        self.answers()?;
        if !ear.wanted() {
            self.passed.fetch_add(1, Ordering::SeqCst);
            return Ok(());
        }
        let _open = self.opened(&self.listened);
        loop {
            let (heard, muted) = {
                let mut now = self.next()?;
                (std::mem::take(&mut now.heard), now.muted.take())
            };
            if let Some(muted) = muted {
                ear.muted(muted);
            }
            if ear.heard(SHAPE, &heard).is_break() {
                return Ok(());
            }
        }
    }

    fn speak(&self, voice: &mut dyn Voice) -> Result<(), Trouble> {
        self.answers()?;
        let _open = self.opened(&self.spoke);
        lock(&self.now).waiting.clear();
        loop {
            let waiting = {
                let mut now = self.next()?;
                let some = now.time.min(now.waiting.len() / 2);
                now.time -= some;
                let heard: Vec<f32> = now.waiting.drain(..some * 2).collect();
                now.played.extend(heard);
                now.waiting.len() / 2
            };
            let room = TAKEN.saturating_sub(waiting);
            match voice.turn(SHAPE, waiting, room) {
                Next::More(samples) => {
                    assert!(samples.len() <= room * 2 && samples.len() % 2 == 0, "more than there was room for");
                    lock(&self.now).waiting.extend(samples);
                }
                Next::Forget => {
                    let mut now = lock(&self.now);
                    now.forgotten += now.waiting.len() / 2;
                    now.waiting.clear();
                }
                Next::Over => {}
                Next::Stop => return Ok(()),
            }
        }
    }
}

/// `samples` of something that isn't silence, at half the loudness there can be.
fn voice(samples: usize) -> Vec<f32> {
    (0..samples).map(|n| 0.5 * (n as f32 * 0.05).sin()).collect()
}

/// A sound of `ms` milliseconds, as a file's bytes.
fn sound(ms: usize) -> Arc<[u8]> {
    let mut out = quatrelle_sound::WavWriter::new(std::io::Cursor::new(Vec::new())).unwrap();
    out.write(&voice(16 * ms)).unwrap();
    out.finish().unwrap().into_inner().into()
}

/// Waits for `what`, however slow the computer is.
fn until(what: &str, mut is: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !is() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Limits no test reaches, unless it asks for it.
const SLOW: Limits = Limits { open: Duration::from_secs(600), still: Duration::from_secs(600), asleep: Duration::from_secs(600), longest: 600_000 };
const AT_ONCE: Duration = Duration::from_millis(1);

/// A folder of the test's own, gone with it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("quatrelle-sound-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn files(&self) -> Vec<PathBuf> {
        files(&self.0)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn files(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect()
}

/// The computer's sound, on the made-up device.
fn computer(limits: Limits, folder: &Folder) -> (Arc<Fake>, Sound) {
    let fake = Arc::new(Fake::default());
    let sound = Sound::new(fake.clone(), limits, Some(folder.0.clone()), Arc::new(|_| {}));
    (fake, sound)
}

/// The tests have no way to a real microphone.
#[test]
fn the_tests_have_no_microphone() {
    assert!(Sound::of_this_computer(&egui::Context::default()).is_none());
    assert!(quatrelle_ui_egui::Services::audio(&mut crate::desktop::Desktop::default()).is_none());
}

/// The window is woken when a device opens and when something goes wrong, and again when one that
/// isn't open by then never will be: it draws nothing by itself while it waits.
#[test]
fn the_window_is_woken() {
    let folder = Folder::new("woken");
    let woken = Arc::new(Mutex::new(Vec::new()));
    let fake = Arc::new(Fake::default());
    let theirs = woken.clone();
    let mut s = Sound::new(fake.clone(), SLOW, Some(folder.0.clone()), Arc::new(move |after| lock(&theirs).push(after)));
    fake.set(|n| n.stuck = true);
    s.record().unwrap();
    let soon_enough = |after: &Duration| *after > Duration::ZERO && *after <= SLOW.open + TICK;
    assert!(std::mem::take(&mut *lock(&woken)).iter().any(soon_enough));
    // At each frame again: one drawn meanwhile forgets it.
    assert_eq!(s.take_trouble(), None);
    assert!(std::mem::take(&mut *lock(&woken)).iter().any(soon_enough));
    fake.set(|n| n.stuck = false);
    until("the window woken as the microphone opens", || lock(&woken).contains(&Duration::ZERO));
    assert!(s.recording().is_some());
    lock(&woken).clear();
    fake.set(|n| n.gone = true);
    until("the window woken as it is lost", || lock(&woken).contains(&Duration::ZERO));
}
