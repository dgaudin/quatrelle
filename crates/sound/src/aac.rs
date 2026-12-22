// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! AAC, what phones record: a track's configuration read and checked, and no decoder yet.
//!
//! `rusty_aac` (Apache-2.0) was looked at and not taken: built without its SIMD, version 2.3.1 still
//! runs an `unsafe` block on every frame of AAC-LC it decodes (`dsp.rs`, a scratch buffer left
//! uninitialised), which no feature turns off. A decoder that fits goes behind [`open`]: AAC-LC only
//! ([`lc`]), given to [`crate::frames::Framed`] with the track's frames, 1,024 samples each.

use crate::mp4::Track;
use crate::{Format, MAX_MS, Reader, Unreadable};

/// Low complexity, the one kind of AAC phones record with.
const AAC_LC: u32 = 2;
/// The rates a configuration names by their place (ISO/IEC 14496-3, 1.6.3.4).
const RATES: [u32; 12] = [96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000];

/// Opens an MP4's sound track: one that breaks a cap or is damaged is said to be so, and any other
/// is [`Unreadable::NoDecoder`].
pub(crate) fn open(track: Track) -> Result<Reader, Unreadable> {
    lc(&track.config)?;
    if track.ms > MAX_MS {
        return Err(Unreadable::OutOfBounds);
    }
    if track.frames.is_empty() {
        return Err(Unreadable::Damaged);
    }
    Err(Unreadable::NoDecoder)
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
