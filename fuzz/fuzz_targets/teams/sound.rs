// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A sound received (WAV, MP3, AAC in MP4), whatever its name says: opened, decoded to its end,
//! sought and decoded again, each piece within the caps, then fitted to a device. Bytes that are
//! no sound are made the AAC frames of a phone's file, so the decoder gets them whatever they are.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_sound::{BLOCK_MS, MAX_BYTES, MAX_CHANNELS, MAX_MS, RATES, Reader, Resampler, Unreadable, level, open, remix};

fn boxed(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let body = parts.concat();
    [&(body.len() as u32 + 8).to_be_bytes()[..], kind, &body].concat()
}

/// A table: its version, then its numbers.
fn table(kind: &[u8; 4], numbers: impl IntoIterator<Item = u32>) -> Vec<u8> {
    let body: Vec<u8> = numbers.into_iter().flat_map(u32::to_be_bytes).collect();
    boxed(kind, &[&[0; 4], &body])
}

/// A phone's file: a byte says the rate and the channels, then each frame follows its length on two
/// bytes, the lowest first.
fn phone(data: &[u8]) -> Vec<u8> {
    let (&shape, mut rest) = data.split_first().unwrap_or((&0, &[]));
    let (rate, layout) = (shape >> 3 & 15, shape & 7);
    let config = [2 << 3 | rate >> 1, rate << 7 | layout << 3];
    let (mut lens, mut sound) = (Vec::new(), Vec::new());
    while let [low, high, after @ ..] = rest {
        let (frame, after) = after.split_at(after.len().min(usize::from(u16::from_le_bytes([*low, *high]))));
        lens.push(frame.len() as u32);
        sound.extend(frame);
        rest = after;
    }
    let count = lens.len() as u32;
    let esds = [&[0, 0, 0, 0, 3, 24, 0, 1, 0, 4, 17, 0x40][..], &[0; 12], &[5, 2], &config].concat();
    let stsd = boxed(b"stsd", &[&[0, 0, 0, 0, 0, 0, 0, 1], &boxed(b"mp4a", &[&[0; 28], &boxed(b"esds", &[&esds])])]);
    let tables = [
        stsd,
        table(b"stts", [1, count, 1_024]),
        table(b"stsc", [1, 1, count, 1]),
        table(b"stsz", [0, count].into_iter().chain(lens)),
        table(b"stco", [1, 16]),
    ];
    let mdia = boxed(
        b"mdia",
        &[
            &table(b"mdhd", [0, 0, 8_000, 0, 0]),
            &boxed(b"hdlr", &[&[0; 8], b"soun", &[0; 12]]),
            &boxed(b"minf", &[&boxed(b"stbl", &[&tables.concat()])]),
        ],
    );
    [boxed(b"ftyp", &[]), boxed(b"mdat", &[&sound]), boxed(b"moov", &[&boxed(b"trak", &[&mdia])])].concat()
}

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
    let opened = match open(data) {
        Err(Unreadable::Unknown) => open(phone(data)),
        opened => opened,
    };
    let Ok(mut reader) = opened else { return };
    let format = reader.format();
    assert!(data.len() <= MAX_BYTES && (1..=MAX_CHANNELS).contains(&format.channels) && RATES.contains(&format.rate));
    assert!(reader.duration() <= MAX_MS);
    play(&mut reader);
    // Somewhere in the sound, or past its end.
    let place = data.iter().rev().take(4).fold(0, |n, b| n << 8 | u64::from(*b));
    reader.seek(place % (reader.duration() + 100));
    play(&mut reader);
});
