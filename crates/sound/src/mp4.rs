// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! MP4 (ISO/IEC 14496-12 and -14): the first AAC sound track of a file, its configuration and where
//! its frames are. Nothing is copied but the configuration.
//!
//! The path to a track is written out here: eight boxes deep at most, and no box is looked into
//! because the file says so. Files made of fragments (a live recording's) aren't read.

use std::ops::Range;

use crate::bytes::{be16, be32, be64};
use crate::frames::Frame;
use crate::{MAX_CHANNELS, Unreadable};

/// The most entries read in each of a track's tables, its frames among them.
pub(crate) const MAX_ENTRIES: usize = 200_000;
/// The boxes looked at in a file, wherever they are.
const MAX_BOXES: usize = 4_096;
/// The descriptors looked at in a track's configuration.
const MAX_DESCRIPTORS: usize = 16;
/// The bytes a decoder's configuration takes at most: AAC-LC's takes 2 to 7.
const MAX_CONFIG: usize = 64;
/// The longest an AAC frame can be: 6,144 bits a channel. A longer one is given as empty.
const MAX_FRAME: u32 = 768 * MAX_CHANNELS as u32;
/// MPEG-4 AAC, among the kinds of stream a configuration names.
const AAC: u8 = 0x40;

/// A sound track.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Track {
    /// The decoder's configuration (an `AudioSpecificConfig`).
    pub config: Vec<u8>,
    pub frames: Vec<Frame>,
    /// The units of a second the next two are in, never 0.
    pub scale: u32,
    /// Where what is heard starts: after what the encoder added, when the file says how much.
    pub start: u64,
    /// How long it is heard.
    pub len: u64,
}

pub(crate) fn is(bytes: &[u8]) -> bool {
    bytes.get(4..8) == Some(b"ftyp")
}

/// The first sound track. One of another codec than AAC is [`Unreadable::NoDecoder`].
pub(crate) fn track(bytes: &[u8]) -> Result<Track, Unreadable> {
    let mut boxes = Boxes { bytes, left: MAX_BOXES };
    let moov = boxes.find(0..bytes.len(), b"moov")?.ok_or(Unreadable::Damaged)?;
    let movie_scale = match boxes.find(moov.clone(), b"mvhd")? {
        Some(header) => boxes.scale(&header).unwrap_or(0),
        None => 0,
    };
    let mut at = moov.start;
    while let Some((kind, body)) = boxes.next(&mut at, moov.end)? {
        if &kind == b"trak"
            && let Some(track) = boxes.sound_track(body, movie_scale)?
        {
            return Ok(track);
        }
    }
    // A film without sound, or one made of fragments.
    Err(Unreadable::NoDecoder)
}

struct Boxes<'a> {
    bytes: &'a [u8],
    /// How many more may be looked at.
    left: usize,
}

impl<'a> Boxes<'a> {
    /// The box at `at`, its kind and its contents, `at` moved past it; `None` at `end`. A box that
    /// says it goes past `end` stops there.
    fn next(&mut self, at: &mut usize, end: usize) -> Result<Option<([u8; 4], Range<usize>)>, Unreadable> {
        let start = *at;
        if end.saturating_sub(start) < 8 {
            return Ok(None);
        }
        self.left = self.left.checked_sub(1).ok_or(Unreadable::OutOfBounds)?;
        let size = be32(self.bytes, start).ok_or(Unreadable::Damaged)?;
        let kind = be32(self.bytes, start + 4).ok_or(Unreadable::Damaged)?.to_be_bytes();
        let (header, size) = match size {
            0 => (8, end - start),
            1 => (16, usize::try_from(be64(self.bytes, start + 8).ok_or(Unreadable::Damaged)?).unwrap_or(usize::MAX)),
            n => (8, n as usize),
        };
        if size < header {
            return Err(Unreadable::Damaged);
        }
        let stop = start.saturating_add(size).min(end);
        *at = stop;
        Ok(Some((kind, (start + header).min(stop)..stop)))
    }

    /// The first box of a kind among those directly inside `within`.
    fn find(&mut self, within: Range<usize>, wanted: &[u8; 4]) -> Result<Option<Range<usize>>, Unreadable> {
        let mut at = within.start;
        while let Some((kind, body)) = self.next(&mut at, within.end)? {
            if &kind == wanted {
                return Ok(Some(body));
            }
        }
        Ok(None)
    }

    /// The box at the end of a path, each one inside the one before; damaged when one isn't there.
    fn path(&mut self, mut within: Range<usize>, path: &[&[u8; 4]]) -> Result<Range<usize>, Unreadable> {
        for wanted in path {
            within = self.find(within, wanted)?.ok_or(Unreadable::Damaged)?;
        }
        Ok(within)
    }

    /// The time scale in a film's or a track's header, which start alike.
    fn scale(&self, header: &Range<usize>) -> Option<u32> {
        self.field(header, if self.field(header, 0)? >> 24 == 0 { 12 } else { 20 })
    }

    /// A `trak` box read whole, `None` when it isn't sound.
    fn sound_track(&mut self, trak: Range<usize>, movie_scale: u32) -> Result<Option<Track>, Unreadable> {
        let mdia = self.path(trak.clone(), &[b"mdia"])?;
        let handler = self.path(mdia.clone(), &[b"hdlr"])?;
        if self.field(&handler, 8) != Some(u32::from_be_bytes(*b"soun")) {
            return Ok(None);
        }
        let header = self.path(mdia.clone(), &[b"mdhd"])?;
        let scale = self.scale(&header).filter(|&s| s > 0).ok_or(Unreadable::Damaged)?;
        let stbl = self.path(mdia, &[b"minf", b"stbl"])?;
        let config = self.config(stbl.clone())?;
        let ticks = self.ticks(stbl.clone())?;
        let (start, shown) = self.edit(trak)?.unwrap_or_default();
        let mut len = ticks.saturating_sub(start);
        if shown > 0 && movie_scale > 0 {
            len = len.min(u64::try_from(u128::from(shown) * u128::from(scale) / u128::from(movie_scale)).unwrap_or(u64::MAX));
        }
        let frames = self.frames(stbl)?;
        Ok(Some(Track { config, frames, scale, start, len }))
    }

    /// The part of the track to play, when the file says it in one piece: where it starts, in the
    /// track's time scale, and how long it is, in the film's. Any other edit is left aside.
    fn edit(&mut self, trak: Range<usize>) -> Result<Option<(u64, u64)>, Unreadable> {
        let Some(edits) = self.find(trak, b"edts")? else { return Ok(None) };
        let Some(list) = self.find(edits, b"elst")? else { return Ok(None) };
        let list = self.bytes.get(list).unwrap_or_default();
        let one = || match (be32(list, 0)? >> 24, be32(list, 4)?) {
            (0, 1) => Some((be32(list, 12)? as i32 as i64, u64::from(be32(list, 8)?))),
            (1, 1) => Some((be64(list, 16)? as i64, be64(list, 8)?)),
            _ => None,
        };
        Ok(one().and_then(|(start, shown)| Some((u64::try_from(start).ok()?, shown))))
    }

    /// Four bytes at a place in a box.
    fn field(&self, body: &Range<usize>, at: usize) -> Option<u32> {
        be32(self.bytes.get(body.clone())?, at)
    }

    /// The decoder's configuration, from the sample description.
    fn config(&mut self, stbl: Range<usize>) -> Result<Vec<u8>, Unreadable> {
        let stsd = self.path(stbl, &[b"stsd"])?;
        // Its version and its count, then its entries: the first is the track's.
        let (kind, entry) = self.next(&mut (stsd.start + 8), stsd.end)?.ok_or(Unreadable::Damaged)?;
        if &kind != b"mp4a" {
            return Err(Unreadable::NoDecoder);
        }
        // QuickTime's first version adds four numbers to the sound's description.
        let described = match self.bytes.get(entry.clone()).and_then(|b| be16(b, 8)) {
            Some(0) => 28,
            Some(1) => 44,
            _ => return Err(Unreadable::NoDecoder),
        };
        let esds = self.find(entry.start + described..entry.end, b"esds")?.ok_or(Unreadable::NoDecoder)?;
        let esds = self.bytes.get(esds.start + 4..esds.end).ok_or(Unreadable::Damaged)?;
        decoder_config(esds)
    }

    /// A table's entries, `width` bytes each: how many its header says, and those that are there.
    fn table(&mut self, stbl: &Range<usize>, kind: &[u8; 4], fixed: usize, width: usize) -> Result<(usize, &'a [u8]), Unreadable> {
        let bytes = self.bytes;
        let body = self.path(stbl.clone(), &[kind])?;
        let count = self.field(&body, fixed).ok_or(Unreadable::Damaged)? as usize;
        if count > MAX_ENTRIES {
            return Err(Unreadable::OutOfBounds);
        }
        let entries = bytes.get(body).and_then(|b| b.get(fixed + 4..)).unwrap_or_default();
        Ok((count, entries.get(..count * width).unwrap_or(entries)))
    }

    /// How long the track's frames last, in its own time scale.
    fn ticks(&mut self, stbl: Range<usize>) -> Result<u64, Unreadable> {
        let (_, entries) = self.table(&stbl, b"stts", 4, 8)?;
        let one = |e: &[u8; 8]| Some(u64::from(be32(e, 0)?).saturating_mul(u64::from(be32(e, 4)?)));
        Ok(entries.as_chunks::<8>().0.iter().filter_map(one).fold(0, u64::saturating_add))
    }

    /// Where the frames are: they follow one another in chunks, whose places are given. The list
    /// stops at the first frame that isn't in the file. Frames that together are longer than it
    /// share their bytes: a few kilobytes that would take hours to decode, refused.
    fn frames(&mut self, stbl: Range<usize>) -> Result<Vec<Frame>, Unreadable> {
        let end = self.bytes.len();
        // One length for all, or each its own.
        let one_len = self.path(stbl.clone(), &[b"stsz"])?;
        let one_len = self.field(&one_len, 4).ok_or(Unreadable::Damaged)?;
        let (count, lens) = self.table(&stbl, b"stsz", 8, if one_len == 0 { 4 } else { 0 })?;
        let mut lens = words(lens).chain(std::iter::repeat_n(one_len, if one_len == 0 { 0 } else { count }));
        // Each run of chunks: its first chunk (from 1) and the frames in every one of them.
        let (_, runs) = self.table(&stbl, b"stsc", 4, 12)?;
        let runs: Vec<(usize, usize)> = runs.as_chunks::<12>().0.iter().filter_map(|e| Some((be32(e, 0)? as usize, be32(e, 4)? as usize))).collect();
        let places: Vec<usize> = if self.find(stbl.clone(), b"stco")?.is_some() {
            words(self.table(&stbl, b"stco", 4, 4)?.1).map(|p| p as usize).collect()
        } else {
            let wide = self.table(&stbl, b"co64", 4, 8)?.1;
            wide.as_chunks::<8>().0.iter().filter_map(|e| be64(e, 0)).map(|p| usize::try_from(p).unwrap_or(usize::MAX)).collect()
        };
        let mut frames = Vec::new();
        let mut run = 0;
        let mut all = 0_usize;
        for (chunk, mut at) in (1..).zip(places) {
            while runs.get(run + 1).is_some_and(|&(first, _)| first <= chunk) {
                run += 1;
            }
            let in_chunk = runs.get(run).ok_or(Unreadable::Damaged)?.1;
            for _ in 0..in_chunk {
                let Some(len) = lens.next() else { return Ok(frames) };
                let next = at.saturating_add(len as usize);
                if next > end {
                    return Ok(frames);
                }
                all = all.saturating_add(len as usize);
                if all > end {
                    return Err(Unreadable::OutOfBounds);
                }
                frames.push(Frame { at: at as u32, len: if len > MAX_FRAME { 0 } else { len } });
                at = next;
            }
        }
        Ok(frames)
    }
}

/// Every four bytes, as a number.
fn words(bytes: &[u8]) -> impl Iterator<Item = u32> {
    bytes.as_chunks::<4>().0.iter().filter_map(|w| be32(w, 0))
}

/// The configuration in an `esds` box's descriptors, one inside another (ISO/IEC 14496-1, 7.2.6).
fn decoder_config(mut bytes: &[u8]) -> Result<Vec<u8>, Unreadable> {
    for _ in 0..MAX_DESCRIPTORS {
        let Some((&tag, mut rest)) = bytes.split_first() else { break };
        // Its length: seven bits a byte, four bytes at most.
        let mut len = 0;
        for _ in 0..4 {
            let (&byte, after) = rest.split_first().ok_or(Unreadable::Damaged)?;
            rest = after;
            len = len << 7 | usize::from(byte & 0x7F);
            if byte & 0x80 == 0 {
                break;
            }
        }
        let body = rest.get(..len).unwrap_or(rest);
        bytes = match tag {
            // The stream: a number, then what its flags say is there.
            0x03 => {
                let flags = body.get(2).ok_or(Unreadable::Damaged)?;
                let url = if flags & 0x40 == 0 { 0 } else { 1 + usize::from(*body.get(3 + usize::from(flags >> 7) * 2).unwrap_or(&0)) };
                body.get(3 + usize::from(flags >> 7) * 2 + url + usize::from(flags >> 5 & 1) * 2..).ok_or(Unreadable::Damaged)?
            }
            // The decoder: what it decodes, its buffer and its bit rates.
            0x04 if body.first() == Some(&AAC) => body.get(13..).ok_or(Unreadable::Damaged)?,
            0x04 => return Err(Unreadable::NoDecoder),
            0x05 if body.len() > MAX_CONFIG => return Err(Unreadable::OutOfBounds),
            0x05 => return Ok(body.to_vec()),
            _ => rest.get(len..).unwrap_or_default(),
        };
    }
    Err(Unreadable::Damaged)
}
