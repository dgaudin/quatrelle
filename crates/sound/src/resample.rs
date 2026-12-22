// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A sound made to fit a device: its sample rate and its channels.

use std::f64::consts::PI;
use std::ops::RangeInclusive;

use crate::clean;

/// The rates taken and given, in Hz: a device's may be above a file's, and so is a sound played
/// twice as fast.
const RATES: RangeInclusive<u32> = 8_000..=384_000;
/// How many zero crossings of the filter there are on each side: how sharp it is.
const CROSSINGS: f64 = 16.0;
/// Where the filter starts to cut, as a part of the lower of the two rates' halves.
const ROLL_OFF: f64 = 0.92;
/// The places between two samples the filter is worked out for; between them it is a straight line.
const PHASES: usize = 256;

/// Changes a sound's sample rate, a piece at a time, without what a higher rate held folding back
/// into the sound.
///
/// Said to come from a rate 1.5 or 2 times its own, a sound plays as much faster (and higher).
pub struct Resampler {
    from: u64,
    to: u64,
    channels: usize,
    /// Samples taken into account on each side of a place.
    half: usize,
    /// `PHASES + 1` rows of `2 * half` weights.
    weights: Vec<f32>,
    /// Interleaved samples still needed.
    kept: Vec<f32>,
    /// The place of the next sample to give: whole samples into `kept`, and `part / to` of one.
    whole: usize,
    part: u64,
    taken: u64,
    given: u64,
}

impl Resampler {
    /// From a rate to another, within 8 and 384 kHz, for `channels` interleaved channels (1 to 64);
    /// `None` outside of these.
    pub fn new(from: u32, to: u32, channels: u16) -> Option<Self> {
        if !RATES.contains(&from) || !RATES.contains(&to) || !(1..=64).contains(&channels) {
            return None;
        }
        let channels = usize::from(channels);
        let cut = (f64::from(to) / f64::from(from)).min(1.0);
        let half = if from == to { 0 } else { (CROSSINGS / cut).ceil() as usize };
        let mut weights = Vec::with_capacity((PHASES + 1) * 2 * half);
        for phase in 0..=PHASES {
            let row: Vec<f64> = (0..2 * half)
                .map(|n| {
                    let x = n as f64 - (half as f64 - 1.0) - phase as f64 / PHASES as f64;
                    let turn = PI * x / half as f64;
                    let window = if x.abs() < half as f64 { 0.42 + 0.5 * turn.cos() + 0.08 * (2.0 * turn).cos() } else { 0.0 };
                    sinc(x * cut * ROLL_OFF) * window
                })
                .collect();
            // A steady level stays the same.
            let sum: f64 = row.iter().sum();
            weights.extend(row.iter().map(|w| (w / sum) as f32));
        }
        let lead = half.saturating_sub(1);
        let kept = vec![0.0; lead * channels];
        Some(Self { from: from.into(), to: to.into(), channels, half, weights, kept, whole: lead, part: 0, taken: 0, given: 0 })
    }

    /// Takes samples (whole for every channel; a rest that isn't is left out) and gives those they
    /// settle, clipped to ±1. The last ones come from [`Resampler::finish`].
    pub fn push(&mut self, samples: &[f32]) -> Vec<f32> {
        let samples = samples.get(..samples.len() - samples.len() % self.channels).unwrap_or_default();
        self.taken = self.taken.saturating_add((samples.len() / self.channels) as u64);
        if self.half == 0 {
            return samples.iter().map(|&s| clean(s)).collect();
        }
        self.kept.extend(samples.iter().map(|&s| clean(s)));
        self.settle(u64::MAX)
    }

    /// The sound is over: gives its last samples, and is ready for another.
    pub fn finish(&mut self) -> Vec<f32> {
        let mut out = Vec::new();
        if self.half > 0 {
            self.kept.resize(self.kept.len() + (self.half + 1) * self.channels, 0.0);
            out = self.settle((self.taken.saturating_mul(self.to)).div_ceil(self.from));
        }
        let lead = self.half.saturating_sub(1);
        self.kept.clear();
        self.kept.resize(lead * self.channels, 0.0);
        (self.whole, self.part, self.taken, self.given) = (lead, 0, 0, 0);
        out
    }

    /// Works out the samples that what is kept allows, up to `most` since the start.
    fn settle(&mut self, most: u64) -> Vec<f32> {
        let mut out = Vec::new();
        let row = 2 * self.half;
        while self.given < most {
            let start = (self.whole + 1).saturating_sub(self.half) * self.channels;
            let Some(around) = self.kept.get(start..start + row * self.channels) else { break };
            let place = self.part as f64 / self.to as f64 * PHASES as f64;
            let phase = place as usize;
            let between = (place - phase as f64) as f32;
            let near = self.weights.get(phase * row..(phase + 1) * row).unwrap_or_default();
            let far = self.weights.get((phase + 1) * row..(phase + 2) * row).unwrap_or(near);
            for channel in 0..self.channels {
                let heard = around.iter().skip(channel).step_by(self.channels);
                let sum: f32 = heard.zip(near.iter().zip(far)).map(|(s, (a, b))| s * (a + (b - a) * between)).sum();
                out.push(clean(sum));
            }
            self.given += 1;
            self.part += self.from;
            self.whole += (self.part / self.to) as usize;
            self.part %= self.to;
        }
        // Forgets what no later sample needs.
        let before = (self.whole + 1).saturating_sub(self.half).min(self.kept.len() / self.channels);
        self.kept.drain(..before * self.channels);
        self.whole -= before;
        out
    }
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 { 1.0 } else { (PI * x).sin() / (PI * x) }
}

/// Fits interleaved samples to another number of channels: one is heard in all, all are mixed into
/// one; of more than two, the first two stay left and right and the others go to both. A count of 0
/// gives nothing.
pub fn remix(samples: &[f32], from: u16, to: u16) -> Vec<f32> {
    if from == 0 || to == 0 {
        return Vec::new();
    }
    let (from, to) = (usize::from(from), usize::from(to));
    let mut out = Vec::with_capacity((samples.len() / from).saturating_mul(to));
    for heard in samples.chunks_exact(from) {
        match (heard, to) {
            (heard, _) if from == to => out.extend(heard),
            (&[one], _) => out.extend(std::iter::repeat_n(one, to)),
            (heard, 1) => out.push(heard.iter().sum::<f32>() / from as f32),
            (&[left, right, ref others @ ..], _) => {
                let shared = others.iter().sum::<f32>() / 2.0;
                let loud = 1.0 + others.len() as f32 / 2.0;
                out.extend([(left + shared) / loud, (right + shared) / loud]);
                out.extend(std::iter::repeat_n(0.0, to - 2));
            }
            _ => {}
        }
    }
    out
}
