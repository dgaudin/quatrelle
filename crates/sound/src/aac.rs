// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! AAC-LC, what phones record, in MP4: a track's configuration read and checked here, its frames
//! decoded by `rusty_aac` when the `aac` feature is on.
//!
//! The decoder knows more kinds of AAC than this, and is never shown them: its configuration is
//! made here from the two things [`lc`] lets through, a rate and a number of channels, and it is
//! told there is nothing of HE-AAC to look for (a file that hides some plays without it). A frame
//! that doesn't give 1,024 samples of that very shape is one that holds no sound.

use std::sync::Arc;

use crate::mp4::Track;
use crate::{Format, Reader, Unreadable};

/// Low complexity, the one kind of AAC phones record with.
const AAC_LC: u32 = 2;
/// The samples (for each channel) in a frame.
const PER_FRAME: u32 = 1_024;
/// The rates a configuration names by their place (ISO/IEC 14496-3, 1.6.3.4).
const RATES: [u32; 12] = [96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000];

/// Opens an MP4's sound track.
pub(crate) fn open(bytes: Arc<[u8]>, track: Track) -> Result<Reader, Unreadable> {
    let format = lc(&track.config)?;
    let samples = |ticks: u64| u64::try_from(u128::from(ticks) * u128::from(format.rate) / u128::from(track.scale.max(1))).unwrap_or(u64::MAX);
    let delay = samples(track.start);
    let total = samples(track.len).min((track.frames.len() as u64 * u64::from(PER_FRAME)).saturating_sub(delay));
    if total == 0 {
        return Err(Unreadable::Damaged);
    }
    decoded(bytes, track, format, delay, total)
}

#[cfg(not(feature = "aac"))]
fn decoded(_: Arc<[u8]>, _: Track, _: Format, _: u64, _: u64) -> Result<Reader, Unreadable> {
    Err(Unreadable::NoDecoder)
}

#[cfg(feature = "aac")]
fn decoded(bytes: Arc<[u8]>, track: Track, format: Format, delay: u64, total: u64) -> Result<Reader, Unreadable> {
    let source = crate::frames::Framed::new(bytes, track.frames, decoder::Aac::new(format), format, PER_FRAME as usize, delay);
    Reader::new(Box::new(source), format, total)
}

#[cfg(feature = "aac")]
pub(crate) mod decoder {
    use rusty_aac::config::StreamConfig;
    use rusty_aac::decode::Decoder;

    use super::PER_FRAME;
    use crate::Format;
    use crate::frames::Codec;

    pub(crate) struct Aac {
        format: Format,
        /// Made at the first frame, and again after one that was wrong: a damaged frame may leave it
        /// set for another shape.
        decoder: Option<Box<Decoder>>,
    }

    impl Aac {
        pub fn new(format: Format) -> Self {
            Self { format, decoder: None }
        }

        fn sound(&mut self, frame: &[u8]) -> Option<Vec<f32>> {
            let decoder = match &mut self.decoder {
                Some(decoder) => decoder,
                none => {
                    // Eight channels are the seventh layout.
                    let layout = if self.format.channels == 8 { 7 } else { u8::try_from(self.format.channels).ok()? };
                    let mut config = StreamConfig::lc(super::AAC_LC as u8, self.format.rate, layout);
                    config.sbr_explicitly_absent = true;
                    none.insert(Box::new(Decoder::with_stream_config(config).ok()?))
                }
            };
            let sound = decoder.decode(frame, None).ok()?;
            let shaped = (sound.channels, sound.sample_rate) == (self.format.channels, self.format.rate)
                && sound.samples.len() == PER_FRAME as usize * usize::from(sound.channels);
            shaped.then_some(sound.samples)
        }
    }

    impl Codec for Aac {
        fn decode(&mut self, frame: &[u8], out: &mut Vec<f32>) -> bool {
            let sound = self.sound(frame);
            match &sound {
                Some(samples) => out.extend(samples),
                None => self.reset(),
            }
            sound.is_some()
        }

        fn reset(&mut self) {
            self.decoder = None;
        }
    }
}

/// The shape of an AAC-LC sound of 1,024 samples a frame, from its `AudioSpecificConfig`: any other
/// AAC (HE-AAC and its kin, a layout of one's own) has no decoder.
pub(crate) fn lc(config: &[u8]) -> Result<Format, Unreadable> {
    let mut bits = Bits { bytes: config, at: 0 };
    if bits.read(5)? != AAC_LC {
        return Err(Unreadable::NoDecoder);
    }
    let rate = match bits.read(4)? {
        15 => bits.read(24)?,
        place => usize::try_from(place).ok().and_then(|p| RATES.get(p)).copied().ok_or(Unreadable::OutOfBounds)?,
    };
    let channels = match bits.read(4)? {
        0 | 8.. => return Err(Unreadable::NoDecoder),
        7 => 8,
        n => n as u16,
    };
    // Frames of 960 samples, a core coder's, an extension's.
    if bits.read(3)? != 0 {
        return Err(Unreadable::NoDecoder);
    }
    // HE-AAC said the way old players skip: the same sound, but half of it missing.
    if bits.read(11) == Ok(0x2B7) && bits.read(5) == Ok(5) && bits.read(1) == Ok(1) {
        return Err(Unreadable::NoDecoder);
    }
    Format::within_caps(channels, rate)
}

struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    /// The next `count` bits (32 at most), or damaged past the end.
    fn read(&mut self, count: usize) -> Result<u32, Unreadable> {
        let mut value = 0;
        for _ in 0..count {
            let byte = self.bytes.get(self.at / 8).ok_or(Unreadable::Damaged)?;
            value = value << 1 | u32::from(byte >> (7 - self.at % 8) & 1);
            self.at += 1;
        }
        Ok(value)
    }
}
