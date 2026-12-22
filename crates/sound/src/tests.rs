// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Sounds made here: an A (440 Hz) of one second, written by the code or, for MP3 and AAC, by an
//! encoder from that same A (`tests/data`, see `ATTRIBUTION.md`). Never a voice.

use std::io::Cursor;

use proptest::prelude::*;

use super::*;

#[cfg(feature = "aac")]
mod aac;
mod framed;
mod mp3;
mod mp4;
mod resample;
mod wav;

const TONE_MP3: &[u8] = include_bytes!("../tests/data/tone.mp3");
const TONE_STEREO_MP3: &[u8] = include_bytes!("../tests/data/tone-stereo.mp3");
/// As phones send them: AAC in MP4, named `.mp3`.
const PHONE: &[u8] = include_bytes!("../tests/data/phone.mp3");
const PHONE_STEREO: &[u8] = include_bytes!("../tests/data/phone-stereo.mp3");

/// An A of 440 Hz at half volume.
fn tone(rate: u32, ms: u64) -> Vec<f32> {
    let count = ms * u64::from(rate) / 1000;
    (0..count).map(|n| (n as f64 * 440.0 * std::f64::consts::TAU / f64::from(rate)).sin() as f32 * 0.5).collect()
}

/// A WAV file of whatever shape is asked for, its samples as they are given.
fn wav_file(code: u16, channels: u16, rate: u32, bits: u16, data: &[u8]) -> Vec<u8> {
    let step = u32::from(channels) * u32::from(bits / 8);
    let mut out = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0".to_vec();
    out.extend(code.to_le_bytes());
    out.extend(channels.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend(rate.wrapping_mul(step).to_le_bytes());
    out.extend((step as u16).to_le_bytes());
    out.extend(bits.to_le_bytes());
    out.extend(b"data");
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    out
}

/// A voice message, as it is recorded.
fn voice(mono: &[f32]) -> Vec<u8> {
    let mut out = WavWriter::new(Cursor::new(Vec::new())).unwrap();
    out.write(mono).unwrap();
    out.finish().unwrap().into_inner()
}

/// Everything a reader gives from where it stands, its blocks held to the caps.
fn all(reader: &mut Reader) -> Vec<f32> {
    let mut out = Vec::new();
    for block in reader.by_ref() {
        assert_kept(&block);
        out.extend(block.samples);
    }
    assert!(reader.next().is_none(), "over is over");
    out
}

fn assert_kept(block: &Block) {
    let channels = usize::from(block.format.channels);
    assert!(!block.samples.is_empty() && block.samples.len().is_multiple_of(channels));
    assert!(block.samples.len() / channels <= block.format.samples(BLOCK_MS) as usize, "a block is short");
    assert!(block.samples.iter().all(|s| s.is_finite() && s.abs() <= 1.0), "finite and within ±1");
}

/// How strong a frequency is in one channel's samples (0.5 for our A at 440 Hz).
fn strength(samples: &[f32], rate: u32, hz: f64) -> f64 {
    let turn = |n: usize| n as f64 * hz * std::f64::consts::TAU / f64::from(rate);
    let (re, im) =
        samples.iter().enumerate().fold((0.0, 0.0), |(re, im), (n, &s)| (re + f64::from(s) * turn(n).cos(), im + f64::from(s) * turn(n).sin()));
    2.0 * re.hypot(im) / samples.len() as f64
}

fn assert_an_a(samples: &[f32], rate: u32, loud: f64) {
    let (heard, other) = (strength(samples, rate, 440.0), strength(samples, rate, 1_000.0));
    assert!((heard - loud).abs() < loud * 0.05 && other < loud * 0.05, "440 Hz: {heard}, 1 kHz: {other}");
}

fn refused(bytes: impl Into<Arc<[u8]>>) -> Option<Unreadable> {
    open(bytes).err()
}

#[test]
fn a_sound_is_known_by_its_first_bytes() {
    assert!(open(voice(&tone(VOICE_RATE, 100))).is_ok());
    assert!(open(TONE_MP3).is_ok() && open(TONE_STEREO_MP3).is_ok());
    for (what, bytes) in [
        ("nothing", &b""[..]),
        ("text", b"RIFF is a word, and WAVE another"),
        ("Ogg", b"OggS\0\x02\0\0\0\0\0\0\0\0"),
        ("AAC on its own", b"\xFF\xF1\x50\x80\x02\x1F\xFC\0\0\0"),
    ] {
        assert_eq!(refused(bytes), Some(Unreadable::Unknown), "{what}");
    }
    // Two bytes that look like an MP3 frame's aren't one: nothing follows it.
    let mut lone = TONE_MP3[..40].to_vec();
    lone.resize(4_000, 0);
    assert_eq!(refused(lone), Some(Unreadable::Unknown));
}

#[test]
fn a_file_too_large_is_refused() {
    let mut bytes = wav_file(1, 1, 96_000, 16, &[]);
    let len = bytes.len();
    bytes[len - 4..].copy_from_slice(&u32::MAX.to_le_bytes());
    bytes.resize(MAX_BYTES, 0);
    assert!(open(bytes.clone()).is_ok());
    bytes.push(0);
    assert_eq!(refused(bytes), Some(Unreadable::TooBig));
}

#[test]
fn a_seek_goes_to_its_place_and_no_further_than_the_end() {
    let mono = tone(VOICE_RATE, 1_000);
    let mut reader = open(voice(&mono)).unwrap();
    let whole = all(&mut reader);
    assert_eq!((whole.len(), reader.duration(), reader.at_ms()), (16_000, 1_000, 1_000));
    reader.seek(250);
    let block = reader.next().unwrap();
    assert_eq!((block.at_ms, block.samples[0]), (250, whole[4_000]));
    assert_eq!(reader.at_ms(), 250 + BLOCK_MS);
    for past in [1_000, 1_001, u64::MAX] {
        reader.seek(past);
        assert_eq!((reader.at_ms(), reader.next()), (1_000, None));
    }
    reader.seek(0);
    assert_eq!(all(&mut reader), whole);
}

/// A decoder that panics once, as a third party's may on what it wasn't tried with, and is left in
/// no state to be trusted.
struct Panics(bool);

impl Source for Panics {
    fn read(&mut self, want: usize, out: &mut Vec<f32>, _: &dyn Fn() -> bool) -> usize {
        assert!(std::mem::replace(&mut self.0, true), "a decoder's own mistake");
        out.resize(want, 0.5);
        want
    }
    fn seek(&mut self, _: u64) {}
}

#[test]
fn a_decoder_that_panics_ends_the_sound_and_nothing_else() {
    let mut reader = Reader::new(Box::new(Panics(false)), Format { channels: 1, rate: 8_000 }, 8_000).unwrap();
    assert!(reader.next().is_none() && reader.next().is_none());
    reader.seek(0);
    assert!(reader.next().is_none(), "never called again");
}

/// A decoder that says it gave what it didn't, and gives what no loudspeaker should get.
struct Lies(Vec<f32>);

impl Source for Lies {
    fn read(&mut self, want: usize, out: &mut Vec<f32>, _: &dyn Fn() -> bool) -> usize {
        out.extend(&self.0);
        want
    }
    fn seek(&mut self, _: u64) {}
}

#[test]
fn a_block_is_whole_finite_and_within_bounds_whatever_the_decoder_gives() {
    let odd = vec![f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30, -1e30, 0.25, 0.5];
    let mut reader = Reader::new(Box::new(Lies(odd)), Format { channels: 2, rate: 8_000 }, 8_000).unwrap();
    let block = reader.next().unwrap();
    assert_eq!(block.samples, [0.0, 0.0, 0.0, 1.0, -1.0, 0.25]);
    // More than was asked.
    let mut reader = Reader::new(Box::new(Lies(vec![0.0; 1 << 20])), Format { channels: 2, rate: 8_000 }, 8_000).unwrap();
    assert_kept(&reader.next().unwrap());
    // Two hours, and a little more.
    let long = |ms| Reader::new(Box::new(Lies(Vec::new())), Format { channels: 1, rate: 8_000 }, ms * 8).err();
    assert_eq!((long(MAX_MS), long(MAX_MS + 1)), (None, Some(Unreadable::OutOfBounds)));
}

#[test]
fn a_level_is_between_silence_and_full() {
    assert_eq!((level(&[]), level(&[0.0; 100]), level(&[1.0; 100])), (0.0, 0.0, 1.0));
    let (low, high) = (level(&[0.01; 100]), level(&[0.1; 100]));
    assert!(0.3 < low && low < high && high < 0.7, "{low} {high}");
    assert_eq!(level(&[f32::NAN, f32::INFINITY]), 0.0);
    assert_eq!(level(&[1e38; 4]), 1.0);
}

#[test]
fn a_reader_goes_to_a_thread_of_its_own() {
    fn sent<T: Send>() {}
    sent::<Reader>();
    sent::<Resampler>();
}

proptest! {
    /// Junk behind each kind's first bytes: read or refused, never a crash, and within the caps.
    #[test]
    fn junk_never_crashes(kind in 0usize..5, junk in prop::collection::vec(any::<u8>(), 0..2_000), at in 0u64..5_000) {
        let start: &[u8] = match kind {
            0 => b"RIFF\0\0\0\0WAVE",
            1 => b"\0\0\0\x08ftyp",
            2 => b"ID3\x03\0\0\0\0\0\0",
            3 => &TONE_MP3[..2_000],
            _ => &PHONE[..4_600],
        };
        let mut bytes = start.to_vec();
        bytes.extend(junk);
        if let Ok(mut reader) = open(bytes) {
            prop_assert!(reader.duration() <= MAX_MS);
            all(&mut reader);
            reader.seek(at);
            all(&mut reader);
        }
    }

    /// A real file with some of its bytes changed.
    #[test]
    fn damage_never_crashes(which in 0usize..4, changes in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..20)) {
        let mut bytes = [TONE_MP3, TONE_STEREO_MP3, PHONE, PHONE_STEREO][which].to_vec();
        for (place, value) in changes {
            let at = place.index(bytes.len());
            bytes[at] = value;
        }
        if let Ok(mut reader) = open(bytes) {
            all(&mut reader);
        }
    }
}
