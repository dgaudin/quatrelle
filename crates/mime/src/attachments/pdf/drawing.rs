// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What drawing a PDF takes besides its streams: its pictures, given room by the size they say
//! they have, the pictures written in the middle of a page's content, and the letters that are
//! drawings themselves.

use std::collections::HashSet;

use hayro_syntax::content::UntypedIter;
use hayro_syntax::object::dict::keys::{BBOX, CHAR_PROCS, COLUMNS, F, FILTER, H, HEIGHT, ROWS, W, WIDTH};
use hayro_syntax::object::{Array, Dict, MaybeRef, Name, Object, ObjectIdentifier, Stream};
use hayro_syntax::reader::{Reader, ReaderExt};
use hayro_syntax::{Filter, Pdf};

use super::chain::{Meter, Refused, unpack};
use super::streams::{LOOKS, Packed, params};
use super::{MAX_ALL, MAX_FORM, MAX_STREAM, SafePdf};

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
/// Most letters that are drawings looked at, as often as a font names them.
const MAX_LETTERS: usize = 2_000_000;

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
/// Looked for in the bytes of everything that may be a page's content, whatever they are and
/// whatever comes before or after them there: when it's fine here, no page that has it needs another
/// look. What isn't may only look like one, and is told by [`pictures_drawn`].
pub(super) fn pictures_within(content: &[u8], m: &mut Meter<'_>) -> Result<(), Refused> {
    // Beginnings one in the other would each be read to the end.
    let mut looks = content.len().saturating_mul(LOOKS).saturating_add(4 << 20);
    for sign in [&b"BI"[..], b"B#49", b"#42I", b"#42#49"] {
        for at in memchr::memmem::find_iter(content, sign) {
            let after = at + sign.len();
            let mut r = Reader::new(content.get(after..).unwrap_or_default());
            r.skip_white_spaces_and_comments();
            looks = looks.checked_sub(r.offset()).ok_or(Refused)?;
            match r.peek_byte() {
                Some(b'/') => {}
                // Cut there, the rest of it may be in the page's next stream.
                None => return Err(Refused),
                // It says nothing of itself, or it's something else.
                Some(_) => continue,
            }
            m.count(0)?;
            picture_within(content.get(at..).unwrap_or_default(), sign.len(), &mut looks, m)?;
        }
    }
    Ok(())
}

/// One of them, where it begins.
fn picture_within(text: &[u8], from: usize, looks: &mut usize, m: &mut Meter<'_>) -> Result<(), Refused> {
    let mut look = |n: usize| {
        *looks = looks.checked_sub(n).ok_or(Refused)?;
        Ok(())
    };
    let ends = memchr::memmem::find_iter(text.get(from..).unwrap_or_default(), b"ID");
    for (n, end) in ends.enumerate() {
        let end = from + end + 2;
        if n >= MAX_ENDS {
            break;
        }
        // hayro reads it itself, given an end right there.
        look(end)?;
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
            let came = unpack(data, packings, MAX_STREAM, m, &mut keep)?;
            look(came.read)?;
            if came.cut {
                return Err(Refused);
            }
            picture_fits(packed.picture, &kept)?;
        }
        if packed.ways.iter().all(Vec::is_empty) && packed.picture.is_some() {
            look(data.len())?;
            picture_fits(packed.picture, data)?;
        }
        return Ok(());
    }
    // What it says of itself has no end here. Something else, or it goes on in the next stream.
    Err(Refused)
}

/// The pictures in the middle of a content, as hayro has them when it draws it: `content` is all of
/// what it's given, a page's streams together. Never less than it unpacks.
pub(super) fn pictures_drawn(content: &[u8], m: &mut Meter<'_>) -> Result<(), Refused> {
    let mut all = UntypedIter::new(content);
    while let Some(one) = all.next() {
        m.count(0)?;
        for o in one.operands() {
            let Object::Stream(s) = o else { continue };
            let dict = s.dict();
            if area(dict, 4) > MAX_SAMPLES {
                return Err(Refused);
            }
            if !dict.contains_key(F) && !dict.contains_key(FILTER) {
                continue;
            }
            let packed = Packed::of(dict)?;
            for packings in &packed.ways {
                let mut kept = Vec::new();
                let mut keep = |b: &[u8]| {
                    if packed.picture.is_some() {
                        kept.extend_from_slice(b);
                    }
                };
                if packings.is_empty() {
                    keep(&s.raw_data());
                } else {
                    unpack(&s.raw_data(), packings, MAX_STREAM, m, &mut keep)?;
                }
                picture_fits(packed.picture, &kept)?;
            }
        }
    }
    Ok(())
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

/// An entry of its table found wrong has hayro make the table again, once, from all the file has:
/// done here if it's ever to be, so what is looked at after this is what is drawn. An entry is found
/// wrong when what is asked for isn't read there and nothing else is: each object that is named is
/// asked for as two things it can't both be.
pub(super) fn settle(pdf: &Pdf, on: &mut dyn FnMut() -> bool) -> Result<(), Refused> {
    let mut named = HashSet::new();
    for o in pdf.objects() {
        names(&o, 0, &mut named)?;
        if !on() {
            return Err(Refused);
        }
    }
    let table = pdf.xref();
    for id in named {
        let _ = (table.get::<Stream<'_>>(id), table.get::<Array<'_>>(id));
        if !on() {
            return Err(Refused);
        }
    }
    Ok(())
}

/// The objects one names.
fn names(o: &Object<'_>, depth: usize, named: &mut HashSet<ObjectIdentifier>) -> Result<(), Refused> {
    if depth > MAX_DEPTH {
        return Err(Refused);
    }
    let mut one = |o: MaybeRef<Object<'_>>| match o {
        MaybeRef::Ref(r) => {
            named.insert(r.into());
            Ok(())
        }
        MaybeRef::NotRef(o) => names(&o, depth + 1, named),
    };
    match o {
        Object::Dict(d) => d.entries().try_for_each(|(_, o)| one(o)),
        Object::Stream(s) => s.dict().entries().try_for_each(|(_, o)| one(o)),
        Object::Array(a) => a.raw_iter().try_for_each(one),
        _ => Ok(()),
    }
}

/// Whether the pictures of a PDF, and the letters it draws, take no more room than they may. Asked
/// once the file is open: a size may be an object of its own.
pub(super) fn fits(safe: &SafePdf, on: &mut dyn FnMut() -> bool) -> bool {
    let mut m = Meter::new(MAX_ALL, on);
    let mut seen = Seen { safe, colours: 4, letters: MAX_LETTERS, known: HashSet::new() };
    for o in safe.pdf.objects() {
        if m.count(0).is_err() || seen.object(&o, 0, &mut m).is_err() {
            return false;
        }
    }
    safe.pdf.objects().into_iter().all(|o| match o {
        Object::Stream(s) => m.count(0).is_ok() && area(s.dict(), seen.colours) <= MAX_SAMPLES,
        _ => true,
    })
}

/// Whether a stream has nothing too big in it when it's drawn as a form, a pattern or a letter.
pub(super) fn content_fits(safe: &SafePdf, s: &Stream<'_>, m: &mut Meter<'_>) -> Result<(), Refused> {
    if !safe.size_of(s).ok_or(Refused)?.doubt {
        return Ok(());
    }
    // (As hayro has it to draw it: one it can't unpack, or a picture, isn't.)
    s.decoded_data().map_or(Ok(()), |content| pictures_drawn(&content, m))
}

struct Seen<'a> {
    safe: &'a SafePdf,
    /// The most colours a pixel of the file may have.
    colours: u64,
    /// How many letters may still be looked at.
    letters: usize,
    /// Those that are fine, by where their bytes begin.
    known: HashSet<usize>,
}

impl Seen<'_> {
    /// Refused: a letter that is a drawing too big (they may be one in the other), or a form, a
    /// pattern or a letter with a picture in it that is.
    fn object(&mut self, o: &Object<'_>, depth: usize, m: &mut Meter<'_>) -> Result<(), Refused> {
        // hayro goes further: what is in there would be drawn unseen.
        if depth > MAX_DEPTH {
            return Err(Refused);
        }
        match o {
            Object::Dict(d) => self.dict(d, depth, m)?,
            Object::Stream(s) => {
                // What hayro draws besides a page's content and the letters says its box.
                if s.dict().contains_key(BBOX) {
                    content_fits(self.safe, s, m)?;
                }
                self.dict(s.dict(), depth, m)?;
            }
            Object::Array(a) => {
                let mut items = a.flex_iter();
                if items.next::<Name<'_>>().is_some_and(|n| n.as_ref() == b"DeviceN") {
                    let names = items.next::<Array<'_>>().map_or(0, |names| names.raw_iter().count());
                    self.colours = self.colours.max(u64::try_from(names).unwrap_or(u64::MAX));
                }
                for item in a.raw_iter() {
                    if let MaybeRef::NotRef(o) = item {
                        self.object(&o, depth + 1, m)?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn dict(&mut self, d: &Dict<'_>, depth: usize, m: &mut Meter<'_>) -> Result<(), Refused> {
        if let Some(letters) = d.get::<Dict<'_>>(CHAR_PROCS) {
            for s in letters.keys().filter_map(|k| letters.get::<Stream<'_>>(k.as_ref())) {
                self.letters = self.letters.checked_sub(1).ok_or(Refused)?;
                m.count(0)?;
                let at = self.safe.place_of(&s).ok_or(Refused)?;
                if self.known.contains(&at) {
                    continue;
                }
                if self.safe.size_of(&s).is_none_or(|n| n.bytes > MAX_FORM) {
                    return Err(Refused);
                }
                content_fits(self.safe, &s, m)?;
                self.known.insert(at);
            }
        }
        for (_, value) in d.entries() {
            if let MaybeRef::NotRef(o) = value {
                self.object(&o, depth + 1, m)?;
            }
        }
        Ok(())
    }
}
