// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A sound made of frames, each decoded on its own: what MP3 and AAC share. The frames are given in
//! order; a seek starts a little before its place, for what a frame takes from those before it. So
//! does the sound itself, whose file says where it starts, anywhere in it: at most
//! [`LEAD_FRAMES`] frames (a few seconds of sound) are ever decoded to be thrown away.

use std::sync::Arc;

use crate::{Format, Source};

/// Frames in a row that say nothing (damaged, empty) after which the sound is over.
pub(crate) const MAX_BAD_FRAMES: usize = 1_000;
/// What is decoded before the place sought, in bytes of frames: an MP3 frame takes up to 511 bytes
/// of sound from the frames before it, which hold little more than their headers at the lowest rates.
const LEAD_BYTES: usize = 1_200;
/// And in frames, at least and at most: each one ends in the next.
const LEAD_FRAMES: std::ops::RangeInclusive<usize> = 2..=64;

/// Where a frame is in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Frame {
    pub at: u32,
    pub len: u32,
}

/// Decodes one frame at a time.
pub(crate) trait Codec {
    /// Adds a frame's samples to `out`, interleaved; `false` when it holds no sound.
    fn decode(&mut self, frame: &[u8], out: &mut Vec<f32>) -> bool;
    /// Forgets the frames decoded so far: the next one isn't their following one.
    fn reset(&mut self);
}

pub(crate) struct Framed<C> {
    bytes: Arc<[u8]>,
    frames: Vec<Frame>,
    codec: C,
    channels: usize,
    /// Samples (for each channel) in a frame.
    per_frame: usize,
    /// Samples the encoder added before the sound.
    delay: u64,
    /// The next frame to decode.
    next: usize,
    /// Samples to throw away before the place to read from.
    discard: u64,
    /// The last frame's samples, and how many of them (every channel counted) were given.
    ready: Vec<f32>,
    given: usize,
    bad: usize,
}

impl<C: Codec> Framed<C> {
    /// `delay`: the samples the encoder added before the sound, never given.
    pub fn new(bytes: Arc<[u8]>, frames: Vec<Frame>, codec: C, format: Format, per_frame: usize, delay: u64) -> Self {
        let channels = usize::from(format.channels).max(1);
        let per_frame = per_frame.max(1);
        let mut made = Self { bytes, frames, codec, channels, per_frame, delay, next: 0, discard: 0, ready: Vec::new(), given: 0, bad: 0 };
        made.go(0);
        made
    }

    /// The next frame to decode, and what to throw away, for the sound to be read from `to`.
    fn go(&mut self, to: u64) {
        let per_frame = self.per_frame as u64;
        let raw = to.saturating_add(self.delay);
        let target = usize::try_from(raw / per_frame).unwrap_or(usize::MAX).min(self.frames.len());
        self.next = self.lead(target);
        self.discard = raw - (self.next as u64).saturating_mul(per_frame).min(raw);
    }

    /// Decodes up to the next frame that has something to give; `false` at the end, or once `stop`
    /// says so, asked before each frame. A frame that holds no sound counts as silence, so the time
    /// stays right.
    fn refill(&mut self, stop: &dyn Fn() -> bool) -> bool {
        self.given = 0;
        while let Some(frame) = self.frames.get(self.next) {
            if stop() {
                break;
            }
            self.next += 1;
            self.ready.clear();
            let (at, len) = (frame.at as usize, frame.len as usize);
            let data = self.bytes.get(at..).and_then(|b| b.get(..len)).unwrap_or_default();
            if !data.is_empty() && self.codec.decode(data, &mut self.ready) {
                self.bad = 0;
            } else {
                self.ready.clear();
                self.bad += 1;
                if self.bad >= MAX_BAD_FRAMES {
                    self.next = self.frames.len();
                    return false;
                }
            }
            self.ready.resize(self.per_frame * self.channels, 0.0);
            let per_frame = self.per_frame as u64;
            if self.discard < per_frame {
                self.given = self.discard as usize * self.channels;
                self.discard = 0;
                return true;
            }
            self.discard -= per_frame;
        }
        self.ready.clear();
        false
    }

    /// The frame to start from so that `target` is decoded right.
    fn lead(&self, target: usize) -> usize {
        let mut from = target;
        let mut bytes = 0;
        while from > 0 && target - from < *LEAD_FRAMES.end() && (target - from < *LEAD_FRAMES.start() || bytes < LEAD_BYTES) {
            from -= 1;
            bytes += self.frames.get(from).map_or(0, |f| f.len as usize);
        }
        from
    }
}

impl<C: Codec> Source for Framed<C> {
    fn read(&mut self, want: usize, out: &mut Vec<f32>, stop: &dyn Fn() -> bool) -> usize {
        let mut got = 0;
        while got < want {
            let left = self.ready.get(self.given..).unwrap_or_default();
            if left.is_empty() {
                if !self.refill(stop) {
                    break;
                }
                continue;
            }
            let count = (left.len() / self.channels).min(want - got);
            out.extend(left.iter().take(count * self.channels));
            self.given += count * self.channels;
            got += count;
        }
        got
    }

    fn seek(&mut self, to: u64) {
        self.go(to);
        self.ready.clear();
        self.given = 0;
        self.bad = 0;
        self.codec.reset();
    }
}
