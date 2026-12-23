// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A computer's sound for the window's tests: nothing is heard nor recorded, its time goes on
//! only when the test says ([`Sound::pass`]), and it has the trouble the test gives it.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use super::{Audio, Playing, Recording, Trouble};
use crate::Services;

/// What it was asked and where it stands.
#[derive(Default)]
struct State {
    recording: Option<Recording>,
    playing: Option<Playing>,
    trouble: Option<Trouble>,
    /// What the next [`Audio::record`], [`Audio::stop`] or [`Audio::play`] is refused with.
    refuse: Option<Trouble>,
    /// How long the sounds given are.
    total: u64,
    file: PathBuf,
    speed: u16,
    asked: Vec<String>,
    /// How loud the microphone hears, and what is said of its silence.
    level: f32,
    quiet: Option<Trouble>,
    /// The microphone takes its time ([`Sound::slow`]), and is being opened.
    slow: bool,
    opening: bool,
}

/// The test's hold on it: a clone is the same computer.
#[derive(Clone, Default)]
pub(crate) struct Sound(Rc<RefCell<State>>);

impl Sound {
    /// One whose recordings are the file `file`, and whose sounds last `total` milliseconds.
    pub(crate) fn new(file: &Path, total: u64) -> Sound {
        Sound(Rc::new(RefCell::new(State { file: file.to_path_buf(), total, speed: 100, level: 0.5, ..State::default() })))
    }

    /// `ms` milliseconds go by.
    pub(crate) fn pass(&self, ms: u64) {
        let mut s = self.0.borrow_mut();
        let (speed, level, quiet) = (u64::from(s.speed), s.level, s.quiet);
        if let Some(r) = s.recording.as_mut() {
            (r.ms, r.level, r.quiet) = (r.ms.saturating_add(ms), level, quiet);
        }
        if let Some(p) = s.playing.as_mut().filter(|p| !p.paused && !p.ended) {
            p.ms = p.ms.saturating_add(ms.saturating_mul(speed) / 100).min(p.total);
            p.ended = p.ms == p.total;
        }
    }

    /// The next thing asked is refused with `t`.
    pub(crate) fn refuse(&self, t: Trouble) {
        self.0.borrow_mut().refuse = Some(t);
    }

    /// What is under way stops on its own, with `t`.
    pub(crate) fn lose(&self, t: Trouble) {
        let mut s = self.0.borrow_mut();
        (s.recording, s.playing, s.trouble, s.opening) = (None, None, Some(t), false);
    }

    /// The recording is long enough: it stops, and nothing is wrong.
    pub(crate) fn runs_out(&self) {
        self.0.borrow_mut().recording = None;
    }

    /// The microphone hears this loud from now on.
    pub(crate) fn loud(&self, level: f32) {
        self.0.borrow_mut().level = level;
    }

    /// From now on only silence comes from the microphone, for that reason; or no longer.
    pub(crate) fn quiet(&self, why: Option<Trouble>) {
        self.0.borrow_mut().quiet = why;
    }

    /// From now on the microphone is asked for, and only then opens ([`Sound::opens`]).
    pub(crate) fn slow(&self) {
        self.0.borrow_mut().slow = true;
    }

    pub(crate) fn opens(&self) {
        let mut s = self.0.borrow_mut();
        if std::mem::take(&mut s.opening) {
            s.recording = Some(Recording::default());
        }
    }

    /// Whether the microphone is open, or being opened.
    pub(crate) fn listening(&self) -> bool {
        let s = self.0.borrow();
        s.recording.is_some() || s.opening
    }

    /// What it was asked since the last call, in order (`record`, `play a@0`…).
    pub(crate) fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.0.borrow_mut().asked)
    }
}

impl State {
    fn ask(&mut self, what: String) -> Result<(), Trouble> {
        self.asked.push(what);
        self.refuse.take().map_or(Ok(()), Err)
    }
}

impl Audio for Sound {
    fn record(&mut self) -> Result<(), Trouble> {
        self.pause();
        let mut s = self.0.borrow_mut();
        s.ask("record".into())?;
        s.opening = s.slow;
        s.recording = (!s.slow).then(Recording::default);
        Ok(())
    }

    fn recording(&self) -> Option<Recording> {
        self.0.borrow().recording
    }

    fn stop(&mut self) -> Result<PathBuf, Trouble> {
        let mut s = self.0.borrow_mut();
        (s.recording, s.opening) = (None, false);
        s.ask("stop".into())?;
        Ok(s.file.clone())
    }

    fn discard(&mut self) {
        let mut s = self.0.borrow_mut();
        s.asked.push("discard".into());
        (s.recording, s.opening) = (None, false);
    }

    fn play(&mut self, id: &str, _sound: Arc<[u8]>, from_ms: u64) -> Result<(), Trouble> {
        let mut s = self.0.borrow_mut();
        s.ask(format!("play {id}@{from_ms}"))?;
        let total = s.total;
        s.playing = Some(Playing { id: id.into(), ms: from_ms.min(total), total, paused: false, ended: false });
        Ok(())
    }

    fn pause(&mut self) {
        let mut s = self.0.borrow_mut();
        if let Some(p) = s.playing.as_mut().filter(|p| !p.paused) {
            p.paused = true;
            s.asked.push("pause".into());
        }
    }

    fn resume(&mut self) {
        let mut s = self.0.borrow_mut();
        if let Some(p) = s.playing.as_mut() {
            p.paused = false;
            s.asked.push("resume".into());
        }
    }

    fn seek(&mut self, ms: u64) {
        let mut s = self.0.borrow_mut();
        s.asked.push(format!("seek {ms}"));
        if let Some(p) = s.playing.as_mut() {
            p.ms = ms.min(p.total);
            p.ended = false;
        }
    }

    fn speed(&mut self, percent: u16) {
        let mut s = self.0.borrow_mut();
        s.asked.push(format!("speed {percent}"));
        s.speed = percent;
    }

    fn playing(&self) -> Option<Playing> {
        self.0.borrow().playing.clone()
    }

    fn take_trouble(&mut self) -> Option<Trouble> {
        self.0.borrow_mut().trouble.take()
    }
}

/// The tests' services with a sound: a fixed clock, no dialogs.
pub(crate) struct WithSound(pub(crate) i64, pub(crate) Sound);

impl Services for WithSound {
    fn clock(&self) -> (i64, i32) {
        (self.0, 0)
    }

    fn open_path(&mut self, _: &Path) -> Result<(), String> {
        Err("not available".into())
    }

    fn audio(&mut self) -> Option<&mut dyn Audio> {
        Some(&mut self.1)
    }
}

/// The fake is one that can be relied on: its time is the test's, and each trouble is had once.
#[test]
fn the_fake_sound_goes_as_the_test_says() {
    let (mut a, sound) = {
        let s = Sound::new(Path::new("/nowhere/a.wav"), 1_000);
        (s.clone(), s)
    };
    sound.refuse(Trouble::NoMicrophone);
    assert_eq!(a.record(), Err(Trouble::NoMicrophone));
    assert!(!sound.listening());
    a.play("a", Arc::from([0u8].as_slice()), 0).unwrap();
    assert_eq!(a.record(), Ok(()));
    assert!(sound.listening() && a.playing().is_some_and(|p| p.paused), "the sound pauses while recording");
    sound.pass(300);
    assert_eq!(a.recording().map(|r| r.ms), Some(300));
    assert_eq!(a.stop(), Ok(PathBuf::from("/nowhere/a.wav")));
    a.resume();
    a.speed(200);
    sound.pass(400);
    assert_eq!(a.playing().map(|p| (p.ms, p.ended)), Some((800, false)));
    sound.pass(400);
    assert_eq!(a.playing().map(|p| (p.ms, p.ended)), Some((1_000, true)));
    a.seek(10);
    assert_eq!(a.playing().map(|p| (p.ms, p.ended)), Some((10, false)));
    sound.lose(Trouble::Lost);
    assert_eq!((a.playing(), a.take_trouble(), a.take_trouble()), (None, Some(Trouble::Lost), None));
    assert_eq!(sound.asked(), ["record", "play a@0", "pause", "record", "stop", "resume", "speed 200", "seek 10"]);
}

#[test]
fn every_trouble_is_said() {
    let said: std::collections::HashSet<&str> = Trouble::ALL.iter().map(|t| t.said()).collect();
    assert_eq!(said.len(), Trouble::ALL.len());
}
