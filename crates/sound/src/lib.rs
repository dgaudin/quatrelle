// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Quatrelle's sounds, read and written, without any device: what a conversation's voice message
//! is played from and recorded into.
//!
//! * [`open`] tells a sound's kind by its first bytes, never by its name, and gives a [`Reader`]:
//!   an iterator of [`Block`]s, each a fraction of a second, so a sound is never decoded whole.
//! * [`WavWriter`] writes what a microphone gave as Talk takes a voice message: WAV, 16 kHz, mono,
//!   16 bits.
//! * [`Resampler`], [`remix`] and [`level`] fit a sound to a device and show how loud it is.
//!
//! WAV, MP3 and AAC-LC in MP4 (what phones record) are read; AAC's decoder is behind the `aac`
//! feature, on by default, and without it such a sound is [`Unreadable::NoDecoder`].
//!
//! **A sound received is hostile.** Its size, length, channels, rate and tables are capped
//! ([`MAX_BYTES`], [`MAX_MS`], [`MAX_CHANNELS`], [`RATES`]), its samples are always finite and
//! within ±1, a run of frames that say nothing ends it, frames that share their bytes are refused,
//! a start late in the file is gone to rather than decoded to, and a decoder that
//! panics is contained: the sound ends there. Native only: the browser has no Talk.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::ops::RangeInclusive;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

mod aac;
mod bytes;
mod frames;
mod level;
mod mp3;
mod mp4;
mod resample;
mod wav;

#[cfg(test)]
mod tests;

pub use level::level;
pub use resample::{Resampler, remix};
pub use wav::{VOICE_RATE, WavWriter};

/// The largest sound file read.
pub const MAX_BYTES: usize = 25 * 1024 * 1024;
/// The longest sound played, in milliseconds: two hours.
pub const MAX_MS: u64 = 2 * 60 * 60 * 1000;
/// The most channels a sound may have.
pub const MAX_CHANNELS: u16 = 8;
/// The sample rates read, in Hz.
pub const RATES: RangeInclusive<u32> = 8_000..=96_000;
/// How much sound a [`Block`] holds at most, in milliseconds: short enough for a pause or a seek to
/// be heard at once.
pub const BLOCK_MS: u64 = 200;

/// Why a sound isn't played here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Unreadable {
    #[error("the sound is larger than {MAX_BYTES} bytes")]
    TooBig,
    #[error("the file doesn't start like a sound that is read here")]
    Unknown,
    #[error("the sound's file is damaged")]
    Damaged,
    #[error("the sound is longer than two hours, or its channels, its rate or its tables are past the caps")]
    OutOfBounds,
    #[error("there is no decoder for this kind of sound")]
    NoDecoder,
}

/// A sound's shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    /// 1 to [`MAX_CHANNELS`].
    pub channels: u16,
    /// Samples a second for each channel, within [`RATES`].
    pub rate: u32,
}

impl Format {
    /// The shape, when it is within the caps.
    fn within_caps(channels: u16, rate: u32) -> Result<Self, Unreadable> {
        if (1..=MAX_CHANNELS).contains(&channels) && RATES.contains(&rate) { Ok(Self { channels, rate }) } else { Err(Unreadable::OutOfBounds) }
    }

    /// How long `samples` (for each channel) last, in milliseconds.
    fn ms(self, samples: u64) -> u64 {
        samples.saturating_mul(1000) / u64::from(self.rate.max(1))
    }

    /// The samples (for each channel) in `ms` milliseconds.
    fn samples(self, ms: u64) -> u64 {
        ms.saturating_mul(u64::from(self.rate)) / 1000
    }
}

/// A piece of sound, [`BLOCK_MS`] at most.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub format: Format,
    /// Where the piece starts in the sound, in milliseconds.
    pub at_ms: u64,
    /// Interleaved, whole for every channel, always finite and within ±1.
    pub samples: Vec<f32>,
}

/// What gives a kind of sound's samples. Lengths and places count samples for each channel.
trait Source {
    /// Adds up to `want` samples to `out`, and says how many; fewer than asked is the end. A source
    /// that decodes looks at `stop` as it goes, and gives what it has once that says so.
    fn read(&mut self, want: usize, out: &mut Vec<f32>, stop: &dyn Fn() -> bool) -> usize;
    /// Goes to a place, at most the sound's length.
    fn seek(&mut self, to: u64);
}

/// A sound being read: an iterator of its [`Block`]s, from where it stands to its end.
pub struct Reader {
    source: Box<dyn Source + Send>,
    format: Format,
    total: u64,
    at: u64,
    over: bool,
    /// The decoder panicked: it isn't called again.
    broken: bool,
    /// Whether nobody wants the sound any more ([`Reader::stop_when`]).
    stop: Box<dyn Fn() -> bool + Send>,
}

/// Opens a sound, whatever its name says it is: the kind is told by its first bytes.
///
/// Its frames are found and counted (so [`Reader::duration`] is known), none is decoded. Work grows
/// with the file's size only, but it is best done off the window's thread.
pub fn open(bytes: impl Into<Arc<[u8]>>) -> Result<Reader, Unreadable> {
    let bytes = bytes.into();
    if bytes.len() > MAX_BYTES {
        return Err(Unreadable::TooBig);
    }
    if wav::is(&bytes) {
        wav::open(bytes)
    } else if mp4::is(&bytes) {
        let track = mp4::track(&bytes)?;
        aac::open(bytes, track)
    } else if mp3::is(&bytes) {
        mp3::open(bytes)
    } else {
        Err(Unreadable::Unknown)
    }
}

impl Reader {
    fn new(source: Box<dyn Source + Send>, format: Format, total: u64) -> Result<Self, Unreadable> {
        if format.ms(total) > MAX_MS {
            return Err(Unreadable::OutOfBounds);
        }
        Ok(Self { source, format, total, at: 0, over: false, broken: false, stop: Box::new(|| false) })
    }

    /// Looks at `stop` before each frame it decodes: once that says so the sound is over there,
    /// whatever its file would still have decoded before the next piece.
    pub fn stop_when(&mut self, stop: impl Fn() -> bool + Send + 'static) {
        self.stop = Box::new(stop);
    }

    pub fn format(&self) -> Format {
        self.format
    }

    /// The whole sound's length, in milliseconds.
    pub fn duration(&self) -> u64 {
        self.format.ms(self.total)
    }

    /// Where the next block starts, in milliseconds.
    pub fn at_ms(&self) -> u64 {
        self.format.ms(self.at)
    }

    /// Goes to a place in the sound, in milliseconds; past the end is the end. A sound that was over
    /// is read again from there.
    pub fn seek(&mut self, ms: u64) {
        self.at = self.format.samples(ms).min(self.total);
        self.over = false;
        let at = self.at;
        if !self.broken && contained(|| self.source.seek(at)).is_none() {
            self.broken = true;
        }
    }
}

impl Iterator for Reader {
    type Item = Block;

    fn next(&mut self) -> Option<Block> {
        if self.over || self.broken || (self.stop)() {
            return None;
        }
        let want = self.format.samples(BLOCK_MS).min(self.total.saturating_sub(self.at));
        let channels = usize::from(self.format.channels);
        let want = usize::try_from(want).unwrap_or(0);
        let mut samples = Vec::with_capacity(want.saturating_mul(channels));
        let Some(got) = contained(|| self.source.read(want, &mut samples, &*self.stop)) else {
            self.broken = true;
            return None;
        };
        self.over = got < want || got == 0;
        // Whole for every channel, and no more than was asked, whatever the source did.
        samples.truncate(got.min(want).saturating_mul(channels));
        samples.truncate(samples.len() - samples.len() % channels);
        if samples.is_empty() {
            self.over = true;
            return None;
        }
        samples.iter_mut().for_each(|s| *s = clean(*s));
        let at_ms = self.at_ms();
        self.at = self.at.saturating_add((samples.len() / channels) as u64).min(self.total);
        Some(Block { format: self.format, at_ms, samples })
    }
}

/// A sample a loudspeaker can be given: silence for what isn't a number, clipped to ±1.
fn clean(sample: f32) -> f32 {
    if sample.is_finite() { sample.clamp(-1.0, 1.0) } else { 0.0 }
}

/// Runs a third party's decoder: `None` when it panicked.
fn contained<T>(work: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(work)).ok()
}
