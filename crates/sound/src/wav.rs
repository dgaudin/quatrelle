// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! WAV: read (whole numbers of 8 to 32 bits, floating point of 32 and 64), and written as Talk takes
//! a voice message.

use std::io::{self, ErrorKind, Seek, SeekFrom, Write};
use std::ops::Range;
use std::sync::Arc;

use crate::bytes::{le16, le32};
use crate::{Format, MAX_MS, Reader, Source, Unreadable, clean};

/// The sample rate of the voice messages written, in Hz.
pub const VOICE_RATE: u32 = 16_000;
/// Chunks walked through before the sound's.
const MAX_CHUNKS: usize = 1_000;
/// A length not known when the header was written: a recording cut short, a sound that was streamed.
const UNKNOWN_LEN: u32 = u32::MAX;
/// The bytes before the samples in the files written here.
const HEADER_LEN: u32 = 44;

const PCM: u16 = 1;
const FLOAT: u16 = 3;
const EXTENSIBLE: u16 = 0xFFFE;

pub(crate) fn is(bytes: &[u8]) -> bool {
    bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WAVE")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sample {
    U8,
    I16,
    I24,
    I32,
    F32,
    F64,
}

impl Sample {
    /// How the samples are written, from the `fmt ` chunk's code and its bits a sample.
    fn of(code: u16, bits: u16) -> Result<Self, Unreadable> {
        match (code, bits) {
            (PCM, 8) => Ok(Self::U8),
            (PCM, 16) => Ok(Self::I16),
            (PCM, 24) => Ok(Self::I24),
            (PCM, 32) => Ok(Self::I32),
            (FLOAT, 32) => Ok(Self::F32),
            (FLOAT, 64) => Ok(Self::F64),
            _ => Err(Unreadable::NoDecoder),
        }
    }

    fn len(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::I16 => 2,
            Self::I24 => 3,
            Self::I32 | Self::F32 => 4,
            Self::F64 => 8,
        }
    }

    /// A sample out of its bytes, which are as many as [`Self::len`] says (silence otherwise).
    fn read(self, bytes: &[u8]) -> f32 {
        match (self, bytes) {
            (Self::U8, &[a]) => (f32::from(a) - 128.0) / 128.0,
            (Self::I16, &[a, b]) => f32::from(i16::from_le_bytes([a, b])) / 32_768.0,
            (Self::I24, &[a, b, c]) => i32::from_le_bytes([0, a, b, c]) as f32 / 2_147_483_648.0,
            (Self::I32, &[a, b, c, d]) => i32::from_le_bytes([a, b, c, d]) as f32 / 2_147_483_648.0,
            (Self::F32, &[a, b, c, d]) => f32::from_le_bytes([a, b, c, d]),
            (Self::F64, &[a, b, c, d, e, f, g, h]) => f64::from_le_bytes([a, b, c, d, e, f, g, h]) as f32,
            _ => 0.0,
        }
    }
}

pub(crate) fn open(bytes: Arc<[u8]>) -> Result<Reader, Unreadable> {
    let mut shape = None;
    let mut at = 12;
    for _ in 0..MAX_CHUNKS {
        let (Some(kind), Some(len)) = (bytes.get(at..at + 4), le32(&bytes, at + 4)) else { break };
        let start = at + 8;
        // A chunk cut short holds what is left, and so does one whose length wasn't known.
        let end = start.saturating_add(len as usize).min(bytes.len());
        match kind {
            b"fmt " => shape = Some(read_shape(bytes.get(start..end).unwrap_or_default())?),
            b"data" => {
                let (format, sample) = shape.ok_or(Unreadable::Damaged)?;
                let step = sample.len() * usize::from(format.channels);
                let total = (end - start) / step;
                return Reader::new(Box::new(Wav { bytes, data: start..end, sample, step, at: 0 }), format, total as u64);
            }
            _ => {}
        }
        // Chunks start on even places.
        at = end + (len as usize & 1);
    }
    Err(Unreadable::Damaged)
}

fn read_shape(chunk: &[u8]) -> Result<(Format, Sample), Unreadable> {
    let field = |at| le16(chunk, at).ok_or(Unreadable::Damaged);
    let mut code = field(0)?;
    let format = Format::within_caps(field(2)?, le32(chunk, 4).ok_or(Unreadable::Damaged)?)?;
    let bits = field(14)?;
    if code == EXTENSIBLE {
        // The real code starts the sub-format's identifier.
        code = field(24)?;
    }
    let sample = Sample::of(code, bits)?;
    if usize::from(field(12)?) != sample.len() * usize::from(format.channels) {
        return Err(Unreadable::Damaged);
    }
    Ok((format, sample))
}

struct Wav {
    bytes: Arc<[u8]>,
    data: Range<usize>,
    sample: Sample,
    /// The bytes one sample of every channel takes.
    step: usize,
    /// Samples (for each channel) read so far.
    at: usize,
}

impl Source for Wav {
    fn read(&mut self, want: usize, out: &mut Vec<f32>, _stop: &dyn Fn() -> bool) -> usize {
        let data = self.bytes.get(self.data.clone()).unwrap_or_default();
        let rest = data.get(self.at.saturating_mul(self.step)..).unwrap_or_default();
        let got = want.min(rest.len() / self.step);
        out.extend(rest.chunks_exact(self.sample.len()).take(got * self.step / self.sample.len()).map(|b| self.sample.read(b)));
        self.at += got;
        got
    }

    fn seek(&mut self, to: u64) {
        self.at = usize::try_from(to).unwrap_or(usize::MAX);
    }
}

/// Writes a voice message as it is recorded: WAV, [`VOICE_RATE`], mono, 16 bits.
///
/// The header's lengths are filled in by [`WavWriter::finish`]; a file left before that (the program
/// was stopped) still reads, to its end.
pub struct WavWriter<W> {
    out: W,
    samples: u32,
}

impl<W: Write + Seek> WavWriter<W> {
    /// Starts a file at the beginning of `out`.
    pub fn new(mut out: W) -> io::Result<Self> {
        out.write_all(&header(None))?;
        Ok(Self { out, samples: 0 })
    }

    /// Adds samples at [`VOICE_RATE`], one channel, clipped to ±1. Past two hours nothing is written
    /// and it is an error.
    pub fn write(&mut self, mono: &[f32]) -> io::Result<()> {
        let count = u32::try_from(mono.len()).ok().and_then(|n| self.samples.checked_add(n));
        let count = count.filter(|&n| u64::from(n) * 1000 <= MAX_MS * u64::from(VOICE_RATE)).ok_or(ErrorKind::FileTooLarge)?;
        let mut bytes = Vec::with_capacity(mono.len().saturating_mul(2));
        for &sample in mono {
            bytes.extend(((clean(sample) * 32_767.0).round() as i16).to_le_bytes());
        }
        self.out.write_all(&bytes)?;
        self.samples = count;
        Ok(())
    }

    /// What was written so far, in milliseconds.
    pub fn duration(&self) -> u64 {
        u64::from(self.samples) * 1000 / u64::from(VOICE_RATE)
    }

    /// Writes the lengths into the header and gives the file back, at its end.
    pub fn finish(mut self) -> io::Result<W> {
        self.out.seek(SeekFrom::Start(0))?;
        self.out.write_all(&header(Some(self.samples.saturating_mul(2))))?;
        self.out.seek(SeekFrom::End(0))?;
        self.out.flush()?;
        Ok(self.out)
    }
}

/// The bytes before the samples, which take `len` bytes.
fn header(len: Option<u32>) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_LEN as usize);
    out.extend(b"RIFF");
    out.extend(len.map_or(UNKNOWN_LEN, |n| n.saturating_add(HEADER_LEN - 8)).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(PCM.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(VOICE_RATE.to_le_bytes());
    out.extend((VOICE_RATE * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(len.unwrap_or(UNKNOWN_LEN).to_le_bytes());
    out
}
