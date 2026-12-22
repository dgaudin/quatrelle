// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A sound played: decoded a piece at a time as the speakers ask for it, on a thread of its own.
//!
//! Paused, it has no thread and the speakers are closed; it goes on in a new one. A sound's thread
//! has a number, and stops as soon as the sound has another.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use quatrelle_sound::{Format, MAX_BYTES, Reader, Resampler, open, remix};
use quatrelle_ui_egui::{Playing, Trouble};

use super::{Bench, Next, Voice, contained, lock};

/// The sound played last.
pub(super) struct Play(pub(super) Arc<Mutex<State>>);

pub(super) struct State {
    /// What the window calls it.
    id: String,
    sound: Arc<[u8]>,
    /// What is heard now and the whole length, in milliseconds.
    at: u64,
    total: u64,
    paused: bool,
    ended: bool,
    /// In hundredths.
    speed: u16,
    /// Where it is to go on from, asked while it plays.
    go: Option<u64>,
    /// The number of the thread that plays it.
    pub(super) run: u64,
    /// Since when the speakers are being opened; `None` once they are.
    opening: Option<Instant>,
}

impl State {
    /// Whether a thread plays it, or is about to.
    fn going(&self) -> bool {
        !self.paused && !self.ended
    }

    /// The thread that plays it stops at its next look.
    fn halt(&mut self) {
        self.run = self.run.wrapping_add(1);
        (self.go, self.opening) = (None, None);
    }

    /// It stopped on its own, and can be gone on with from there.
    fn fail(&mut self, t: Trouble, bench: &Bench) {
        self.halt();
        self.paused = true;
        bench.say(t);
    }
}

impl Play {
    pub(super) fn new(id: &str, sound: Arc<[u8]>, from_ms: u64, speed: u16) -> Self {
        let state = State { id: id.into(), sound, at: from_ms, total: 0, paused: true, ended: false, speed, go: None, run: 0, opening: None };
        Self(Arc::new(Mutex::new(state)))
    }

    /// Opens the speakers on a new thread and plays from where the sound is.
    pub(super) fn start(&self, bench: &Bench) -> Result<(), Trouble> {
        let mut s = lock(&self.0);
        if s.sound.len() > MAX_BYTES {
            return Err(Trouble::Unreadable);
        }
        s.halt();
        let (shared, theirs, mine) = (self.0.clone(), bench.clone(), s.run);
        let work = move || play(&shared, &theirs, mine);
        std::thread::Builder::new().name("sound-speakers".into()).spawn(work).map_err(|_| Trouble::NoSound)?;
        let now = Instant::now();
        (s.paused, s.ended, s.opening) = (false, false, Some(now));
        bench.never_opens(now);
        Ok(())
    }

    pub(super) fn pause(&self) {
        let mut s = lock(&self.0);
        if s.going() {
            s.halt();
            s.paused = true;
        }
    }

    pub(super) fn resume(&self, bench: &Bench) -> Result<(), Trouble> {
        {
            let mut s = lock(&self.0);
            if s.going() {
                return Ok(());
            }
            if s.ended {
                s.at = 0;
            }
        }
        self.start(bench)
    }

    /// Goes to `ms`: played or paused, it stays so; one that was over is played from there.
    pub(super) fn seek(&self, bench: &Bench, ms: u64) -> Result<(), Trouble> {
        {
            let mut s = lock(&self.0);
            s.at = if s.total > 0 { ms.min(s.total) } else { ms };
            if s.going() {
                s.go = Some(s.at);
            }
            if s.paused || !s.ended {
                return Ok(());
            }
        }
        self.start(bench)
    }

    pub(super) fn speed(&self, percent: u16) {
        let mut s = lock(&self.0);
        s.speed = percent;
        if s.going() {
            s.go = s.go.or(Some(s.at));
        }
    }

    pub(super) fn now(&self) -> Playing {
        let s = lock(&self.0);
        Playing { id: s.id.clone(), ms: s.at, total: s.total, paused: s.paused, ended: s.ended }
    }

    /// Speakers that aren't open yet and should be: their thread may be stuck for ever.
    pub(super) fn give_up_if_never_open(&self, bench: &Bench) {
        let mut s = lock(&self.0);
        if s.opening.is_some_and(|since| bench.never_opens(since)) {
            s.fail(Trouble::NoSound, bench);
        }
    }
}

/// The sound opened for its thread number `mine`: it has nothing more to give as soon as that
/// thread is to stop, in the middle of a piece too, so a file made to cost holds no thread that
/// nobody listens to. It looks at `state`: not to be read with that locked.
pub(super) fn opened(state: &Arc<Mutex<State>>, mine: u64) -> Result<Reader, Trouble> {
    let sound = lock(state).sound.clone();
    let mut reader = open(sound).map_err(|why| {
        log::info!("a sound isn't played: {why}");
        Trouble::Unreadable
    })?;
    let theirs = state.clone();
    reader.stop_when(move || lock(&theirs).run != mine);
    Ok(reader)
}

/// The thread number `mine` of a sound.
fn play(state: &Arc<Mutex<State>>, bench: &Bench, mine: u64) {
    let ended = contained(|| {
        let mut reader = opened(state, mine)?;
        let speed = {
            let mut s = lock(state);
            if s.run != mine {
                return Ok(());
            }
            s.total = reader.duration();
            s.at = s.at.min(s.total);
            reader.seek(s.at);
            s.speed
        };
        let from = reader.at_ms();
        let mut speaker = Speaker { state, bench, mine, reader, speed, from, given: 0, fit: None, ready: Vec::new(), over: false, moved: None };
        bench.device.speak(&mut speaker)
    });
    let mut s = lock(state);
    // One that was told to stop, or came to its end, has another number by now.
    if s.run == mine {
        s.fail(ended.err().unwrap_or(Trouble::Lost), bench);
    }
}

struct Speaker<'a> {
    state: &'a Mutex<State>,
    bench: &'a Bench,
    mine: u64,
    reader: Reader,
    speed: u16,
    /// Where in the sound what was given starts, in milliseconds, and how many samples (for each
    /// channel) of the speakers' were given since.
    from: u64,
    given: u64,
    /// To the speakers' rate.
    fit: Option<(Format, Resampler)>,
    /// Decoded and fitted, not given yet.
    ready: Vec<f32>,
    /// The sound has no more.
    over: bool,
    /// How many of the samples given were heard, and since when no other was.
    moved: Option<(u64, Instant)>,
}

impl Voice for Speaker<'_> {
    fn turn(&mut self, format: Format, waiting: usize, room: usize) -> Next {
        let heard = self.given.saturating_sub(waiting as u64);
        {
            let mut s = lock(self.state);
            if s.run != self.mine {
                return Next::Stop;
            }
            if s.opening.take().is_some() {
                self.bench.wake_now();
            }
            if let Some(to) = s.go.take() {
                let to = to.min(s.total);
                (s.at, self.speed) = (to, s.speed);
                drop(s);
                self.go(to);
                return Next::Forget;
            }
            s.at = s.at.max(self.place(format, heard)).min(s.total);
            let moved = self.moved.get_or_insert_with(|| (heard, Instant::now()));
            if moved.0 != heard {
                *moved = (heard, Instant::now());
            } else if waiting > 0 && moved.1.elapsed() > if heard > 0 { self.bench.limits.still } else { self.bench.limits.open } {
                s.fail(Trouble::Lost, self.bench);
                return Next::Stop;
            }
        }
        let more = match self.decode(format, room) {
            Ok(more) => more,
            Err(t) => {
                self.end(|s, bench| s.fail(t, bench));
                return Next::Stop;
            }
        };
        if !more.is_empty() || !self.over || !self.ready.is_empty() {
            return Next::More(more);
        }
        if self.given == 0 && self.reader.at_ms() < self.reader.duration() {
            // Not one sample could be decoded.
            self.end(|s, bench| s.fail(Trouble::Unreadable, bench));
            return Next::Stop;
        }
        if waiting > 0 {
            return Next::Over;
        }
        self.end(|s, bench| {
            s.halt();
            (s.at, s.ended) = (s.total, true);
            bench.wake_now();
        });
        Next::Stop
    }
}

impl Speaker<'_> {
    /// Changes the sound's state, unless it was given to another thread meanwhile.
    fn end(&self, change: impl FnOnce(&mut State, &Bench)) {
        let mut s = lock(self.state);
        if s.run == self.mine {
            change(&mut s, self.bench);
        }
    }

    /// Goes on from another place, or at another speed.
    fn go(&mut self, to: u64) {
        self.reader.seek(to);
        (self.from, self.given, self.fit, self.over, self.moved) = (to, 0, None, false, None);
        self.ready.clear();
    }

    /// Where in the sound the speakers are, `heard` samples after where they started.
    fn place(&self, format: Format, heard: u64) -> u64 {
        let ms = heard.saturating_mul(1000) / u64::from(format.rate.max(1));
        self.from.saturating_add(ms.saturating_mul(u64::from(self.speed)) / 100)
    }

    /// Up to `room` samples (for each channel) for the speakers.
    fn decode(&mut self, format: Format, room: usize) -> Result<Vec<f32>, Trouble> {
        let channels = usize::from(format.channels.max(1));
        let want = room.saturating_mul(channels);
        while self.ready.len() < want && !self.over {
            if self.fit.as_ref().is_none_or(|(f, _)| *f != format) {
                // Said to come faster than it does, it plays faster.
                let rate = self.reader.format().rate.saturating_mul(self.speed.into()) / 100;
                self.fit = Some((format, Resampler::new(rate, format.rate, format.channels).ok_or(Trouble::NoSound)?));
            }
            let Some((_, fit)) = &mut self.fit else { break };
            match self.reader.next() {
                Some(b) => self.ready.extend(fit.push(&remix(&b.samples, b.format.channels, format.channels))),
                None => {
                    self.ready.extend(fit.finish());
                    self.over = true;
                }
            }
        }
        let some = want.min(self.ready.len());
        let more: Vec<f32> = self.ready.drain(..some - some % channels).collect();
        self.given = self.given.saturating_add((more.len() / channels) as u64);
        Ok(more)
    }
}
