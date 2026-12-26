// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What drawing a PDF takes besides its streams: its pictures, given room by the size they say
//! they have, the pictures written in the middle of a page's content, and the letters that are
//! drawings themselves.

use hayro_syntax::Filter;
use hayro_syntax::content::UntypedIter;
use hayro_syntax::object::dict::keys::{CHAR_PROCS, COLUMNS, F, FILTER, H, HEIGHT, ROWS, W, WIDTH};
use hayro_syntax::object::{Array, Dict, MaybeRef, Name, Object, Stream};
use hayro_syntax::reader::{Reader, ReaderExt};

use super::chain::{Meter, Refused, unpack};
use super::streams::{Packed, params};
use super::{MAX_FORM, MAX_STREAM, SafePdf};

/// Most pixels of a picture: a sheet of 80 × 60 cm at 400 dots an inch.
const MAX_PIXELS: u64 = 128 << 20;
/// Most samples (a pixel times its colours), each a byte once unpacked.
const MAX_SAMPLES: u64 = 512 << 20;
/// Of a JPEG 2000 picture, which takes four bytes for each.
const MAX_WAVES: u64 = 160 << 20;
/// How deep what is written in an object is followed.
const MAX_DEPTH: usize = 32;
/// How many `ID` are tried as the end of what a picture in a page's content says of itself.
const MAX_ENDS: usize = 64;

/// The size a picture's own bytes say: `content` is what is under its other packings.
pub(super) fn picture_fits(picture: Option<Filter>, content: &[u8]) -> Result<(), Refused> {
    let fits = match picture {
        Some(Filter::Jbig2Decode) => {
            // (One that can't be read isn't drawn either.)
            hayro_jbig2::Page::new_embedded(content, None, &hayro_jbig2::DecodeSettings::default())
                .is_ok_and(|p| u64::from(p.width()) * u64::from(p.height()) > MAX_PIXELS)
        }
        Some(Filter::JpxDecode) => memchr::memmem::find_iter(content, b"\xff\x4f\xff\x51").any(|at| waves(content, at + 4) > MAX_WAVES),
        _ => false,
    };
    if fits { Err(Refused) } else { Ok(()) }
}

/// The samples a JPEG 2000 picture says it has, at the marker that says so.
fn waves(content: &[u8], at: usize) -> u64 {
    let number = |from: usize, len: usize| {
        let bytes = content.get(at + from..at + from + len).unwrap_or_default();
        bytes.iter().fold(0u64, |n, b| n << 8 | u64::from(*b))
    };
    let area = number(4, 4).saturating_mul(number(8, 4));
    // Tiles take room too, each with all of the colours.
    let tiles = (number(4, 4) / number(20, 4).max(1) + 1).saturating_mul(number(8, 4) / number(24, 4).max(1) + 1);
    area.max(tiles.saturating_mul(1024)).saturating_mul(number(36, 2))
}

/// The pictures written in the middle of a content (`BI … ID … EI`), unpacked in their turn.
/// Looked for in everything that unpacks: any stream may be named as a page's content.
pub(super) fn pictures_within(content: &[u8], m: &mut Meter<'_>) -> Result<(), Refused> {
    for sign in [&b"BI"[..], b"B#49", b"#42I", b"#42#49"] {
        for at in memchr::memmem::find_iter(content, sign) {
            let after = at + sign.len();
            let mut r = Reader::new(content.get(after..).unwrap_or_default());
            r.skip_white_spaces_and_comments();
            match r.peek_byte() {
                Some(b'/') => {}
                // Cut there, the rest of it may be in the page's next stream.
                None => return Err(Refused),
                // It says nothing of itself, or it's something else.
                Some(_) => continue,
            }
            m.count(0)?;
            picture_within(content.get(at..).unwrap_or_default(), sign.len(), m)?;
        }
    }
    Ok(())
}

/// One of them, where it begins.
fn picture_within(text: &[u8], from: usize, m: &mut Meter<'_>) -> Result<(), Refused> {
    let ends = memchr::memmem::find_iter(text.get(from..).unwrap_or_default(), b"ID");
    for (n, end) in ends.enumerate() {
        let end = from + end + 2;
        if n >= MAX_ENDS {
            break;
        }
        // hayro reads it itself, given an end right there.
        let mut one = text.get(..end).unwrap_or_default().to_vec();
        one.extend(b" EI ");
        let mut all = UntypedIter::new(&one);
        let Some(said) = all.next() else { continue };
        let Some(Object::Stream(s)) = said.operands().next() else { continue };
        let dict = s.dict();
        if area(dict, 4) > MAX_SAMPLES {
            return Err(Refused);
        }
        if !dict.contains_key(F) && !dict.contains_key(FILTER) {
            return Ok(());
        }
        let packed = Packed::of(dict)?;
        let data = text.get(end + 1..).unwrap_or_default();
        for packings in packed.ways.iter().filter(|w| !w.is_empty()) {
            let mut kept = Vec::new();
            let mut keep = |b: &[u8]| {
                if packed.picture.is_some() {
                    kept.extend_from_slice(b);
                }
            };
            // Not at its end when the stream is: the rest may be in the page's next one.
            if unpack(data, packings, MAX_STREAM, m, &mut keep)?.cut {
                return Err(Refused);
            }
            picture_fits(packed.picture, &kept)?;
        }
        return if packed.ways.iter().all(Vec::is_empty) { picture_fits(packed.picture, data) } else { Ok(()) };
    }
    // What it says of itself has no end here. Something else, or it goes on in the next stream.
    Err(Refused)
}

/// The samples a picture says it has, of `colours` a pixel; the most there may be when it's too
/// big whatever they are.
fn area(dict: &Dict<'_>, colours: u64) -> u64 {
    let number = |d: &Dict<'_>, short: &[u8], long: &[u8]| d.get::<u32>(short).or_else(|| d.get::<u32>(long)).map_or(0, u64::from);
    // (`W` is a table's too, and no number there.)
    let (mut w, mut h) = (number(dict, W, WIDTH), number(dict, H, HEIGHT));
    for p in params(dict) {
        // A fax says its own; hayro has 1728 when it doesn't.
        w = w.max(number(&p, COLUMNS, COLUMNS));
        h = h.max(number(&p, ROWS, ROWS));
    }
    let area = w.max(1728).saturating_mul(h);
    if area > MAX_PIXELS { u64::MAX } else { area.saturating_mul(colours) }
}

/// Whether the pictures of a PDF, and the letters it draws, take no more room than they may. Asked
/// once the file is open: a size may be an object of its own.
pub(super) fn fits(safe: &SafePdf, on: &mut dyn FnMut() -> bool) -> bool {
    let mut seen = Seen { safe, colours: 4, letters: true };
    for o in safe.pdf.objects() {
        seen.object(&o, 0);
        if !seen.letters || !on() {
            return false;
        }
    }
    safe.pdf.objects().into_iter().all(|o| match o {
        Object::Stream(s) => on() && area(s.dict(), seen.colours) <= MAX_SAMPLES,
        _ => true,
    })
}

struct Seen<'a> {
    safe: &'a SafePdf,
    /// The most colours a pixel of the file may have.
    colours: u64,
    /// Every letter that is a drawing is small enough: they may be one in the other.
    letters: bool,
}

impl Seen<'_> {
    fn object(&mut self, o: &Object<'_>, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        match o {
            Object::Dict(d) => self.dict(d, depth),
            Object::Stream(s) => self.dict(s.dict(), depth),
            Object::Array(a) => {
                let mut items = a.flex_iter();
                if items.next::<Name<'_>>().is_some_and(|n| n.as_ref() == b"DeviceN") {
                    let names = items.next::<Array<'_>>().map_or(0, |names| names.raw_iter().count());
                    self.colours = self.colours.max(u64::try_from(names).unwrap_or(u64::MAX));
                }
                for item in a.raw_iter() {
                    if let MaybeRef::NotRef(o) = item {
                        self.object(&o, depth + 1);
                    }
                }
            }
            _ => {}
        }
    }

    fn dict(&mut self, d: &Dict<'_>, depth: usize) {
        if let Some(letters) = d.get::<Dict<'_>>(CHAR_PROCS) {
            self.letters &=
                letters.keys().filter_map(|k| letters.get::<Stream<'_>>(k.as_ref())).all(|s| self.safe.size_of(&s).is_some_and(|n| n <= MAX_FORM));
        }
        for (_, value) in d.entries() {
            if let MaybeRef::NotRef(o) = value {
                self.object(&o, depth + 1);
            }
        }
    }
}
