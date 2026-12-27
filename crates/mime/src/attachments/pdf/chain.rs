// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A stream's packings undone one into the other as the bytes come, nothing kept: each one's
//! whole output is counted, and goes through the next. Each reads as hayro's does
//! (`hayro-syntax/src/filter/`); where hayro gives up on a damaged one and has nothing, what came
//! until there is counted all the same: never less than it holds.

use zlib_rs::{Inflate, InflateFlush, Status};

use super::MAX_STREAM;

/// More comes out than the caps allow, or whoever waits had enough.
#[derive(Debug)]
pub(super) struct Refused;

/// A packing that can be counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Packing {
    Flate,
    /// Whether its codes grow one early.
    Lzw(bool),
    Runs,
    Hex,
    Base85,
}

/// What counts for all of a file.
pub(super) struct Meter<'a> {
    /// Bytes that may still come out, of all packings together.
    pub left: usize,
    pub on: &'a mut dyn FnMut() -> bool,
    /// None may any more, or whoever waits had enough: nothing else of the file is worth a look.
    pub over: bool,
}

impl<'a> Meter<'a> {
    pub(super) fn new(left: usize, on: &'a mut dyn FnMut() -> bool) -> Meter<'a> {
        Meter { left, on, over: false }
    }

    pub(super) fn count(&mut self, n: usize) -> Result<(), Refused> {
        match self.left.checked_sub(n) {
            Some(left) if (self.on)() => {
                self.left = left;
                Ok(())
            }
            _ => {
                self.over = true;
                Err(Refused)
            }
        }
    }
}

/// How a stream ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Came {
    /// Bytes out of the last packing.
    pub bytes: usize,
    /// Bytes given to the first one.
    pub read: usize,
    /// It asked for more than there was, at its first packing.
    pub cut: bool,
}

/// Unpacks `data`, each piece that comes out of the last packing given to `last`; `max`: the most
/// of them.
pub(super) fn unpack(data: &[u8], packings: &[Packing], max: usize, m: &mut Meter<'_>, last: &mut dyn FnMut(&[u8])) -> Result<Came, Refused> {
    let mut stages: Vec<Stage> = packings.iter().map(|p| Stage::new(*p)).collect();
    let mut out = Out { bytes: 0, max, last };
    let mut read = 0;
    for piece in data.chunks(INPUT) {
        if stages.first().is_none_or(|s| s.done) {
            break;
        }
        read += piece.len();
        feed(&mut stages, piece, m, &mut out)?;
    }
    let cut = stages.first().is_some_and(|s| !s.done);
    end(&mut stages, m, &mut out)?;
    Ok(Came { bytes: out.bytes, read, cut })
}

/// Bytes given to the first packing at once.
const INPUT: usize = 32 << 10;
/// Bytes a packing gives before they go on.
const PIECE: usize = 32 << 10;
/// What repeats from before a stream's beginning repeats zeros, as hayro has it.
static ZEROS: [u8; 32 << 10] = [0; 32 << 10];

struct Out<'a> {
    bytes: usize,
    max: usize,
    last: &'a mut dyn FnMut(&[u8]),
}

struct Stage {
    kind: Kind,
    /// Bytes it gave.
    made: usize,
    /// It reached its end, or broke: what follows isn't its own.
    done: bool,
}

enum Kind {
    /// The two bytes a header would take are waited for.
    Head(Vec<u8>),
    Flate(Box<Inflate>),
    Lzw(Box<Lzw>),
    /// Bytes left to copy as they are; or how often the next one comes.
    Runs(usize, usize),
    Hex(Option<u8>),
    Base85(u64, usize),
}

fn feed(stages: &mut [Stage], data: &[u8], m: &mut Meter<'_>, out: &mut Out<'_>) -> Result<(), Refused> {
    let Some((stage, rest)) = stages.split_first_mut() else {
        out.bytes = out.bytes.saturating_add(data.len());
        if out.bytes > out.max {
            return Err(Refused);
        }
        (out.last)(data);
        return Ok(());
    };
    if stage.done {
        return Ok(());
    }
    let made = &mut stage.made;
    let done = stage.kind.push(data, &mut |bytes| {
        *made = made.saturating_add(bytes.len());
        if *made > MAX_STREAM {
            return Err(Refused);
        }
        m.count(bytes.len())?;
        feed(rest, bytes, m, out)
    })?;
    stage.done = done;
    Ok(())
}

/// No more comes: what each one still holds goes through the next.
fn end(stages: &mut [Stage], m: &mut Meter<'_>, out: &mut Out<'_>) -> Result<(), Refused> {
    let Some((stage, rest)) = stages.split_first_mut() else { return Ok(()) };
    if !stage.done {
        let mut left = Vec::new();
        stage.kind.end(&mut left);
        stage.done = true;
        m.count(left.len())?;
        feed(rest, &left, m, out)?;
    }
    end(rest, m, out)
}

type Give<'a> = &'a mut dyn FnMut(&[u8]) -> Result<(), Refused>;

impl Stage {
    fn new(p: Packing) -> Stage {
        let kind = match p {
            Packing::Flate => Kind::Head(Vec::new()),
            Packing::Lzw(early) => Kind::Lzw(Box::new(Lzw::new(early))),
            Packing::Runs => Kind::Runs(0, 0),
            Packing::Hex => Kind::Hex(None),
            Packing::Base85 => Kind::Base85(0, 0),
        };
        Stage { kind, made: 0, done: false }
    }
}

impl Kind {
    /// More bytes; whether that was its end.
    fn push(&mut self, data: &[u8], give: Give<'_>) -> Result<bool, Refused> {
        let mut out = Vec::with_capacity(PIECE + 1024);
        match self {
            Kind::Head(head) => {
                let need = 2usize.saturating_sub(head.len()).min(data.len());
                let (first, after) = data.split_at_checked(need).unwrap_or((data, &[]));
                head.extend_from_slice(first);
                let [cmf, flg] = head.as_slice() else { return Ok(false) };
                // zlib's two bytes, when they are.
                let header = cmf & 0x0f == 8 && (u16::from(*cmf) << 8 | u16::from(*flg)).is_multiple_of(31) && flg & 0x20 == 0;
                let first = std::mem::take(head);
                let mut inflate = Box::new(Inflate::new(false, 15));
                let _ = inflate.set_dictionary(&ZEROS);
                let over = !header && inflated(&mut inflate, &first, give)?;
                let over = over || inflated(&mut inflate, after, give)?;
                *self = Kind::Flate(inflate);
                return Ok(over);
            }
            Kind::Flate(inflate) => return inflated(inflate, data, give),
            Kind::Lzw(lzw) => {
                for b in data {
                    if !lzw.push(*b, &mut out) {
                        give(&out)?;
                        return Ok(true);
                    }
                    if out.len() >= PIECE {
                        give(&out)?;
                        out.clear();
                    }
                }
            }
            Kind::Runs(plain, times) => {
                for b in data {
                    if *plain > 0 {
                        out.push(*b);
                        *plain -= 1;
                    } else if *times > 0 {
                        out.resize(out.len() + *times, *b);
                        *times = 0;
                    } else {
                        match usize::from(*b) {
                            128 => {
                                give(&out)?;
                                return Ok(true);
                            }
                            n @ 0..=127 => *plain = n + 1,
                            n => *times = 257 - n,
                        }
                    }
                    if out.len() >= PIECE {
                        give(&out)?;
                        out.clear();
                    }
                }
            }
            Kind::Hex(high) => {
                for b in data.iter().filter(|b| !blank(**b)) {
                    let Some(d) = char::from(*b).to_digit(16).and_then(|d| u8::try_from(d).ok()) else {
                        out.extend(high.take().map(|h| h << 4));
                        give(&out)?;
                        return Ok(true);
                    };
                    match high.take() {
                        Some(h) => out.push(h << 4 | d),
                        None => *high = Some(d),
                    }
                }
            }
            Kind::Base85(group, n) => {
                for b in data.iter().filter(|b| !blank(**b)) {
                    match b {
                        b'!'..=b'u' => {
                            *group = *group * 85 + u64::from(b - b'!');
                            *n += 1;
                            if *n == 5 {
                                part_of(group, n, &mut out);
                            }
                        }
                        b'z' => {
                            part_of(group, n, &mut out);
                            out.extend([0; 4]);
                        }
                        _ => {
                            part_of(group, n, &mut out);
                            give(&out)?;
                            return Ok(true);
                        }
                    }
                }
            }
        }
        give(&out)?;
        Ok(false)
    }

    fn end(&mut self, out: &mut Vec<u8>) {
        match self {
            Kind::Hex(high) => out.extend(high.take().map(|h| h << 4)),
            Kind::Base85(group, n) => part_of(group, n, out),
            _ => {}
        }
    }
}

fn blank(b: u8) -> bool {
    matches!(b, 0 | b'\t' | b'\n' | 0x0c | b'\r' | b' ')
}

/// The bytes a group of base 85 says, whole or not.
fn part_of(group: &mut u64, n: &mut usize, out: &mut Vec<u8>) {
    let (mut value, had) = (std::mem::take(group), std::mem::take(n));
    if had > 1 {
        for _ in had..5 {
            value = value * 85 + 84;
        }
        let bytes = u32::try_from(value).unwrap_or(u32::MAX).to_be_bytes();
        out.extend(bytes.iter().take(had - 1));
    }
}

/// `data` inflated; whether the stream ended, or broke.
fn inflated(inflate: &mut Inflate, mut data: &[u8], give: Give<'_>) -> Result<bool, Refused> {
    let mut out = vec![0; PIECE];
    loop {
        let (read, wrote) = (inflate.total_in(), inflate.total_out());
        let status = inflate.decompress(data, &mut out, InflateFlush::NoFlush);
        let read = usize::try_from(inflate.total_in() - read).unwrap_or(usize::MAX);
        let wrote = usize::try_from(inflate.total_out() - wrote).unwrap_or(usize::MAX);
        give(out.get(..wrote).unwrap_or_default())?;
        data = data.get(read..).unwrap_or_default();
        match status {
            Ok(Status::Ok | Status::BufError) if read == 0 && wrote == 0 => return Ok(false),
            Ok(Status::Ok | Status::BufError) => {}
            Ok(Status::StreamEnd) | Err(_) => return Ok(true),
        }
    }
}

/// LZW's table: each entry the one it goes on from, and its last byte.
struct Lzw {
    early: bool,
    /// (Entries 256 and 257 are its two orders.)
    entries: Vec<(u16, u8, u16)>,
    prev: Option<u16>,
    bits: u32,
    held: u32,
}

const CLEAR: u16 = 256;
const END: u16 = 257;
const ENTRIES: usize = 4096;

impl Lzw {
    fn new(early: bool) -> Lzw {
        let entries = (0..258u16).map(|n| (0, u8::try_from(n).unwrap_or(0), 1)).collect();
        Lzw { early, entries, prev: None, bits: 0, held: 0 }
    }

    fn width(&self) -> u32 {
        match self.entries.len() + usize::from(self.early) {
            2048.. => 12,
            1024.. => 11,
            512.. => 10,
            _ => 9,
        }
    }

    fn push(&mut self, b: u8, out: &mut Vec<u8>) -> bool {
        self.held = self.held << 8 | u32::from(b);
        self.bits += 8;
        let width = self.width();
        if self.bits < width {
            return true;
        }
        self.bits -= width;
        let code = u16::try_from(self.held >> self.bits & ((1 << width) - 1)).unwrap_or(END);
        self.held &= (1 << self.bits) - 1;
        self.code(code, out)
    }

    /// One code; whether it goes on.
    fn code(&mut self, code: u16, out: &mut Vec<u8>) -> bool {
        if code == CLEAR {
            self.entries.truncate(258);
            self.prev = None;
            return true;
        }
        if code == END {
            return false;
        }
        let known = usize::from(code) < self.entries.len();
        if !known && (usize::from(code) > self.entries.len() || self.entries.len() >= ENTRIES || self.prev.is_none()) {
            return false;
        }
        let from = out.len();
        if known {
            self.write(code, out);
        }
        if let Some(prev) = self.prev {
            let first = if known { out.get(from).copied() } else { self.first(prev) };
            if self.entries.len() < ENTRIES {
                let len = self.entries.get(usize::from(prev)).map_or(0, |e| e.2);
                self.entries.push((prev, first.unwrap_or(0), len.saturating_add(1)));
            }
        }
        if !known {
            self.write(code, out);
        }
        self.prev = Some(code);
        true
    }

    fn first(&self, code: u16) -> Option<u8> {
        let mut e = self.entries.get(usize::from(code))?;
        while e.2 > 1 {
            e = self.entries.get(usize::from(e.0))?;
        }
        Some(e.1)
    }

    fn write(&self, code: u16, out: &mut Vec<u8>) {
        let from = out.len();
        let mut at = self.entries.get(usize::from(code));
        while let Some((prev, last, len)) = at {
            out.push(*last);
            at = if *len > 1 { self.entries.get(usize::from(*prev)) } else { None };
        }
        if let Some(written) = out.get_mut(from..) {
            written.reverse();
        }
    }
}
