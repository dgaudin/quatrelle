// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Whether a PDF may be given to hayro without anyone having asked to see it. hayro unpacks a
//! stream whole, however big it comes out: one of 20 MB can say 20 GB, and memory that runs out
//! ends the app, which no guard catches. So every stream is unpacked here first, into nothing,
//! and counted, by what its bytes are rather than by what its dictionary says of them.
//!
//! Refused with it: an enciphered PDF (its streams can't be counted, and a protected file isn't
//! read), and the two old packings that aren't counted here, LZW and run lengths, which no
//! program has written text with for twenty years.

use miniz_oxide::inflate::TINFLStatus;
use miniz_oxide::inflate::core::{DecompressorOxide, decompress};

/// Most bytes one stream may unpack to, and all of them together (the time they take).
const MAX_STREAM: usize = 96 << 20;
const MAX_ALL: usize = 1 << 30;
/// Most streams looked at.
const MAX_STREAMS: usize = 200_000;
/// How many packings, one in the other, are followed.
const MAX_LAYERS: usize = 4;
/// How much of what a stream unpacks to is looked at for another packing inside.
const LOOKED: usize = 32 << 10;
/// Bytes an inner packing may give from what is looked at before the stream is refused: text
/// and drawings read as one break off at once.
const INNER: usize = 4 << 10;
/// A power of two, as the unpacking wants it.
const RING: usize = 64 << 10;

/// How many times over its own size a PDF may be gone through for where its streams end: hayro
/// looks for the end of one whose length is wrong, and a file of beginnings with a single end far
/// off would keep it looking for hours.
const MAX_LOOKS: usize = 4;

/// Whether no stream of the PDF unpacks past the caps, and none is packed in a way that can't be
/// told. `on` is asked now and then whether to go on.
pub(super) fn safe(data: &[u8], on: &mut dyn FnMut() -> bool) -> bool {
    if refused_names(data) {
        return false;
    }
    let ends = memchr::memmem::Finder::new(b"endstream");
    let (mut total, mut looked, mut end) = (0usize, 0usize, 0usize);
    let mut meter = Meter::new(on);
    for (n, at) in memchr::memmem::find_iter(data, b"stream").enumerate() {
        // `endstream` holds the word too: what follows it is no stream.
        if at.checked_sub(3).and_then(|s| data.get(s..at)) == Some(b"end") {
            continue;
        }
        if n > MAX_STREAMS || !(meter.on)() {
            return false;
        }
        let Some(body) = data.get(at + 6..) else { continue };
        if end <= at {
            end = ends.find(body).map_or(data.len(), |e| at + 6 + e);
        }
        looked = looked.saturating_add(end - at);
        if looked > data.len().saturating_mul(MAX_LOOKS).saturating_add(1 << 20) {
            return false;
        }
        // Its bytes begin after the line's end, as hayro looks for it: with none, it's no stream.
        let blanks = body.iter().take_while(|b| matches!(b, b' ' | b'\t')).count();
        let start = match body.get(blanks..) {
            Some([b'\r', b'\n', ..]) => blanks + 2,
            Some([b'\r' | b'\n', ..]) => blanks + 1,
            _ => continue,
        };
        let Some(size) = meter.unpacked(body.get(start..).unwrap_or_default(), 0) else { return false };
        total = total.saturating_add(size);
        if total > MAX_ALL {
            return false;
        }
    }
    true
}

/// The names of what isn't read: written plainly, or with their letters as `#4c`.
fn refused_names(data: &[u8]) -> bool {
    const LONG: [&[u8]; 3] = [b"/Encrypt", b"/LZWDecode", b"/RunLengthDecode"];
    if LONG.iter().any(|n| memchr::memmem::find(data, n).is_some()) {
        return true;
    }
    // Their short forms: three letters turn up by chance in a packed picture, so only as a name
    // stands in a dictionary.
    let ends = |b: Option<&u8>| b.is_none_or(|b| b.is_ascii_whitespace() || matches!(b, b'/' | b']' | b'>' | b'%'));
    let begins = |at: usize| {
        at.checked_sub(1)
            .and_then(|i| data.get(i))
            .is_none_or(|b| b.is_ascii_whitespace() || matches!(b, b'[' | b'/' | b'>' | b'r' | b'F' | b'E' | b'e'))
    };
    for short in [&b"/LZW"[..], b"/RL"] {
        if memchr::memmem::find_iter(data, short).any(|at| begins(at) && ends(data.get(at + short.len()))) {
            return true;
        }
    }
    memchr::memchr_iter(b'#', data).any(|at| {
        let from = at.saturating_sub(48);
        let Some(slash) = data.get(from..at).and_then(|b| b.iter().rposition(|c| *c == b'/')) else { return false };
        let name = data.get(from + slash..).unwrap_or_default();
        let name = plain_name(name.get(..name.len().min(64)).unwrap_or_default());
        [&b"Encrypt"[..], b"LZWDecode", b"RunLengthDecode", b"LZW", b"RL"].contains(&name.as_slice())
    })
}

/// A name with its `#4c` as letters, up to where it ends.
fn plain_name(name: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut rest = name.get(1..).unwrap_or_default();
    while let [c, after @ ..] = rest {
        if c.is_ascii_whitespace() || matches!(c, b'/' | b'<' | b'>' | b'[' | b']' | b'(' | b')' | b'%') {
            break;
        }
        let hex = |b: &u8| char::from(*b).to_digit(16).and_then(|d| u8::try_from(d).ok());
        match (c, after) {
            (b'#', [a, b, tail @ ..]) if hex(a).is_some() && hex(b).is_some() => {
                out.push(hex(a).unwrap_or(0) * 16 + hex(b).unwrap_or(0));
                rest = tail;
            }
            _ => {
                out.push(*c);
                rest = after;
            }
        }
    }
    out
}

/// Streams unpacked into nothing, one after the other.
struct Meter<'a> {
    state: Box<DecompressorOxide>,
    /// The last 32 KB written are what a stream repeats from: a ring twice as big.
    ring: Vec<u8>,
    on: &'a mut dyn FnMut() -> bool,
}

impl<'a> Meter<'a> {
    fn new(on: &'a mut dyn FnMut() -> bool) -> Meter<'a> {
        Meter { state: Box::default(), ring: vec![0; RING], on }
    }

    /// How many bytes a stream unpacks to at most, whichever way it's packed (none: 0); `None`
    /// when that's past the cap, or when another packing is inside.
    fn unpacked(&mut self, data: &[u8], layer: usize) -> Option<usize> {
        if layer >= MAX_LAYERS {
            return None;
        }
        let mut most = 0usize;
        // As hayro takes it: without its two bytes of header when they are one, else from the
        // start. Tried both ways, the header being the stream's to write.
        for skip in [2, 0] {
            let mut head = Vec::new();
            most = most.max(self.inflated(data.get(skip..).unwrap_or_default(), MAX_STREAM, &mut head)?);
            if head.is_empty() {
                continue;
            }
            // Packed again inside: text and drawings, read so, break off at once.
            for inner in [2, 0] {
                self.inflated(head.get(inner..).unwrap_or_default(), INNER, &mut Vec::new())?;
            }
            if let Some(written) = as_letters(&head) {
                self.unpacked(&written, layer + 1)?;
            }
        }
        // Written as letters (base 85, or hexadecimal) over a packing: what those letters say.
        if most == 0
            && let Some(written) = as_letters(data)
        {
            most = written.len().saturating_add(self.unpacked(&written, layer + 1)?);
        }
        Some(most)
    }

    /// How many bytes `data` inflates to (0 when it isn't deflated), the first ones in `head`;
    /// `None` past `max`. What it repeats from before its start is let through, as hayro does.
    fn inflated(&mut self, data: &[u8], max: usize, head: &mut Vec<u8>) -> Option<usize> {
        self.state.init();
        let (mut input, mut at, mut total) = (data, 0usize, 0usize);
        loop {
            let (status, read, wrote) = decompress(&mut self.state, input, &mut self.ring, at, 0);
            if head.len() < LOOKED {
                let new = self.ring.get(at..at.saturating_add(wrote)).unwrap_or_default();
                head.extend_from_slice(new.get(..new.len().min(LOOKED - head.len())).unwrap_or_default());
            }
            input = input.get(read..).unwrap_or_default();
            total = total.saturating_add(wrote);
            at = at.saturating_add(wrote) & (RING - 1);
            if total > max || !(self.on)() {
                return None;
            }
            if status != TINFLStatus::HasMoreOutput {
                return Some(total);
            }
        }
    }
}

/// What a stream written in letters says: base 85 (`<~…~>`) or hexadecimal; `None` when its
/// first bytes are neither.
fn as_letters(data: &[u8]) -> Option<Vec<u8>> {
    let blank = |b: &u8| b.is_ascii_whitespace() || *b == 0;
    let start = data.iter().take_while(|b| blank(b)).count();
    let data = data.get(start..)?;
    let data = data.strip_prefix(b"<~").unwrap_or(data);
    let first = data.get(..data.len().min(48))?;
    if first.is_empty() {
        return None;
    }
    if first.iter().take_while(|b| **b != b'>').all(|b| b.is_ascii_hexdigit() || blank(b)) {
        let mut out = Vec::with_capacity(data.len() / 2);
        let mut high = None;
        for d in data.iter().take_while(|b| **b != b'>').filter_map(|b| char::from(*b).to_digit(16)) {
            let d = u8::try_from(d).unwrap_or(0);
            match high.take() {
                Some(h) => out.push(h * 16 + d),
                None => high = Some(d),
            }
        }
        return Some(out);
    }
    if !first.iter().take_while(|b| **b != b'~').all(|b| matches!(b, b'!'..=b'u' | b'z') || blank(b)) {
        return None;
    }
    let mut out = Vec::with_capacity(data.len() / 5 * 4);
    let (mut group, mut n) = (0u32, 0usize);
    for b in data.iter().take_while(|b| **b != b'~') {
        match b {
            b'z' if n == 0 => out.extend([0; 4]),
            b'!'..=b'u' => {
                group = group.wrapping_mul(85).wrapping_add(u32::from(b - b'!'));
                n += 1;
                if n == 5 {
                    out.extend(group.to_be_bytes());
                    (group, n) = (0, 0);
                }
            }
            _ => {}
        }
        if out.len() > MAX_STREAM {
            break;
        }
    }
    if n > 1 {
        for _ in n..5 {
            group = group.wrapping_mul(85).wrapping_add(84);
        }
        out.extend(group.to_be_bytes().iter().take(n - 1));
    }
    Some(out)
}
