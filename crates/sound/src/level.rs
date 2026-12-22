// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! How loud a piece of sound is, for the bars shown while recording.

use crate::clean;

/// What is shown as silence, in decibels under full scale: a quiet room's microphone.
const FLOOR_DB: f32 = -60.0;

/// How loud `samples` are, from 0 (silence) to 1 (as loud as a sound can be), on a scale of
/// decibels, as the ear hears: a voice at a normal distance is about the middle. Whatever the
/// samples hold, the answer is within 0 and 1.
pub fn level(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let power = samples.iter().map(|&s| f64::from(clean(s)).powi(2)).sum::<f64>() / samples.len() as f64;
    let db = 10.0 * power.log10() as f32;
    if db.is_finite() { (1.0 - db / FLOOR_DB).clamp(0.0, 1.0) } else { 0.0 }
}
