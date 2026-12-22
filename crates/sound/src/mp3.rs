// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! MP3: the frames are found here, within the caps, and each is given on its own to `nanomp3`, which
//! so never searches a hostile file for them.

use std::sync::Arc;

use crate::bytes::be32;
use crate::frames::{Codec, Frame, Framed};
use crate::{Format, Reader, Unreadable, contained, remix};

/// The bit rates of layer III, in kbit/s, by their place in a header: MPEG-1's, then the others'.
/// The first place (a rate of one's own) and the last (forbidden) aren't read.
const KBITS: [[u32; 14]; 2] =
    [[32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320], [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160]];
/// The samples the decoder itself adds before the sound, on top of the encoder's.
const DECODER_DELAY: u64 = 529;

/// The four bytes a frame starts with, read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Header {
    /// 1 for MPEG-1, 2 for MPEG-2, 4 for MPEG-2.5: what the rates are divided by.
    version: u32,
    rate: u32,
    channels: u16,
    /// The whole frame's length, its header included.
    len: usize,
}

impl Header {
    fn read(word: u32) -> Option<Self> {
        let version = match word >> 19 & 3 {
            0 => 4,
            2 => 2,
            3 => 1,
            _ => return None,
        };
        if word >> 21 != 0x7FF || word >> 17 & 3 != 1 {
            return None;
        }
        let kbits = KBITS.get(usize::from(version > 1))?.get((word >> 12 & 15).checked_sub(1)? as usize)?;
        let rate = [44_100, 48_000, 32_000].get((word >> 10 & 3) as usize)? / version;
        let channels = if word >> 6 & 3 == 3 { 1 } else { 2 };
        let len = Self::samples(version) * kbits * 125 / rate + (word >> 9 & 1);
        Some(Self { version, rate, channels, len: len as usize })
    }

    fn at(bytes: &[u8], at: usize) -> Option<Self> {
        Self::read(be32(bytes, at)?)
    }

    /// The samples (for each channel) a frame holds.
    fn samples(version: u32) -> u32 {
        if version == 1 { 1_152 } else { 576 }
    }

    /// Both may be of one sound: only the channels and the bit rate change on the way.
    fn goes_with(&self, other: &Self) -> bool {
        (self.version, self.rate) == (other.version, other.rate)
    }

    /// The frame that starts at `at` ends where another starts, or where the file does: what tells a
    /// frame from bytes that look like one.
    fn followed(&self, bytes: &[u8], at: usize) -> bool {
        let end = at + self.len;
        end == bytes.len() || Self::at(bytes, end).is_some_and(|next| next.goes_with(self))
    }
}

pub(crate) fn is(bytes: &[u8]) -> bool {
    bytes.starts_with(b"ID3") || Header::at(bytes, 0).is_some_and(|h| h.followed(bytes, 0))
}

/// The length of the ID3v2 tag (title, cover) a file starts with, 0 without one.
fn tag_len(bytes: &[u8]) -> usize {
    let (true, Some(flags), Some(size)) = (bytes.starts_with(b"ID3"), bytes.get(5), bytes.get(6..10)) else { return 0 };
    let size = size.iter().fold(0, |n, b| n << 7 | usize::from(b & 0x7F));
    10 + size + if flags & 0x10 == 0 { 0 } else { 10 }
}

/// Every frame of the sound, in one pass; what lies between them is passed over. The smallest takes
/// 24 bytes, so the file's size caps the list.
fn index(bytes: &[u8]) -> Result<(Header, Vec<Frame>), Unreadable> {
    let mut first: Option<Header> = None;
    let mut frames: Vec<Frame> = Vec::new();
    let mut at = tag_len(bytes);
    let mut in_step = false;
    while at < bytes.len() {
        let header = Header::at(bytes, at).filter(|h| first.is_none_or(|f| f.goes_with(h)));
        match header {
            Some(h) if at + h.len <= bytes.len() && (in_step || h.followed(bytes, at)) => {
                first.get_or_insert(h);
                frames.push(Frame { at: at as u32, len: h.len as u32 });
                in_step = true;
                at += h.len;
            }
            _ => {
                in_step = false;
                at += 1;
            }
        }
    }
    Ok((first.ok_or(Unreadable::Damaged)?, frames))
}

pub(crate) fn open(bytes: Arc<[u8]>) -> Result<Reader, Unreadable> {
    let (first, mut frames) = index(&bytes)?;
    let format = Format::within_caps(first.channels, first.rate)?;
    let per_frame = Header::samples(first.version);
    // Most encoders start with a frame that holds no sound but says what they added around it.
    let start = frames.first().and_then(|f| bytes.get(f.at as usize..)?.get(..f.len as usize)).unwrap_or_default();
    let (mut before, mut after) = (0, 0);
    if let Some(tag) = contained(|| nanomp3::VbrTag::parse(start)).flatten() {
        frames.remove(0);
        if let Some((delay, padding)) = tag.encoder_delay_padding {
            before = u64::from(delay) + DECODER_DELAY;
            after = u64::from(padding).saturating_sub(DECODER_DELAY);
        }
    }
    let total = (frames.len() as u64 * u64::from(per_frame)).saturating_sub(before + after);
    let codec = Mp3 { decoder: Box::default(), pcm: vec![0.0; nanomp3::MAX_SAMPLES_PER_FRAME], channels: format.channels };
    Reader::new(Box::new(Framed::new(bytes, frames, codec, format, per_frame as usize, before)), format, total)
}

struct Mp3 {
    decoder: Box<nanomp3::Decoder>,
    pcm: Vec<f32>,
    /// The first frame's channels: a later one with others is made to fit.
    channels: u16,
}

impl Codec for Mp3 {
    fn decode(&mut self, frame: &[u8], out: &mut Vec<f32>) -> bool {
        let (_, Ok(info)) = self.decoder.decode(frame, &mut self.pcm) else { return false };
        let channels = u16::from(info.channels.num());
        let pcm = self.pcm.get(..info.samples_produced * usize::from(channels)).unwrap_or_default();
        if channels == self.channels {
            out.extend(pcm);
        } else {
            out.extend(remix(pcm, channels, self.channels));
        }
        !pcm.is_empty()
    }

    fn reset(&mut self) {
        *self.decoder = nanomp3::Decoder::new();
    }
}
