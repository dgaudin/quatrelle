// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A sound received (WAV, MP3, AAC in MP4), whatever its name says: opened, decoded to its end,
//! sought and decoded again, each piece within the caps, then fitted to a device.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_sound::{BLOCK_MS, MAX_BYTES, MAX_CHANNELS, MAX_MS, RATES, Reader, Resampler, level, open, remix};

/// Plays a sound to its end: what a loudspeaker would be given.
fn play(reader: &mut Reader) {
    let format = reader.format();
    let channels = usize::from(format.channels);
    let mut at = reader.at_ms();
    for (n, block) in reader.by_ref().enumerate() {
        assert_eq!((block.format, block.samples.len() % channels), (format, 0));
        assert!(!block.samples.is_empty() && (block.samples.len() / channels) as u64 * 1000 <= BLOCK_MS * u64::from(format.rate));
        assert!(block.samples.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
        assert!(block.at_ms >= at && block.at_ms <= MAX_MS);
        at = block.at_ms;
        // Fitted to a device: a little of it, for this is most of the work.
        if n == 0 {
            assert!((0.0..=1.0).contains(&level(&block.samples)));
            let some = &block.samples[..block.samples.len().min(64 * channels)];
            let mut device = Resampler::new(format.rate, 48_000, 2).expect("a file's rates are all taken");
            let mut played = device.push(&remix(some, format.channels, 2));
            played.extend(device.finish());
            assert!(played.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
            assert_eq!(played.len(), 2 * (some.len() / channels * 48_000).div_ceil(format.rate as usize));
        }
    }
    assert!(reader.at_ms() <= reader.duration() && reader.next().is_none());
}

fuzz_target!(|data: &[u8]| {
    let Ok(mut reader) = open(data) else { return };
    let format = reader.format();
    assert!(data.len() <= MAX_BYTES && (1..=MAX_CHANNELS).contains(&format.channels) && RATES.contains(&format.rate));
    assert!(reader.duration() <= MAX_MS);
    play(&mut reader);
    // Somewhere in the sound, or past its end.
    let place = data.iter().rev().take(4).fold(0, |n, b| n << 8 | u64::from(*b));
    reader.seek(place % (reader.duration() + 100));
    play(&mut reader);
});
