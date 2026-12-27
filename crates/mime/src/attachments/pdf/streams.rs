// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Every stream a PDF may have, found wherever a dictionary may begin: the table that says where
//! the objects are is the file's to write, and may point anywhere, inside another stream too.

use std::collections::HashMap;

use hayro_syntax::Filter;
use hayro_syntax::object::dict::keys::{BBOX, DECODE_PARMS, DP, EARLY_CHANGE, ENCRYPT, F, FILTER, LENGTH, PREDICTOR, W};
use hayro_syntax::object::{Array, Dict, MaybeRef, Stream};
use hayro_syntax::reader::{Reader, ReaderContext, ReaderExt};

use super::chain::{Meter, Packing, Refused, unpack};
use super::{MAX_ALL, MAX_FORM, MAX_STREAM, MAX_TABLE, PdfUse, Size, Sizes, drawing};

/// How many times over its own size a PDF may be gone through for its dictionaries and for where
/// its streams end: a file of beginnings with a single end far off would take hours.
pub(super) const LOOKS: usize = 24;

/// What each stream unpacks to, by where its own bytes begin.
pub(super) fn sizes(data: &[u8], to: PdfUse, on: &mut dyn FnMut() -> bool) -> Result<Sizes, Refused> {
    let mut sizes = Sizes::new();
    let mut m = Meter::new(MAX_ALL, on);
    let mut looks = data.len().saturating_mul(LOOKS).saturating_add(4 << 20);
    let mut table = MAX_TABLE;
    let mut lengths = None;
    let ends = memchr::memmem::Finder::new(b"endstream");
    for at in memchr::memmem::find_iter(data, b"<<").flat_map(|at| [at, at + 1]) {
        // (`<<<`: the second and the third may be the ones.)
        if data.get(at..at + 2) != Some(b"<<") {
            continue;
        }
        m.count(0)?;
        let mut r = Reader::new_with(data, at);
        let dict = r.read_with_context::<Dict<'_>>(&ReaderContext::dummy());
        looks = looks.checked_sub(r.offset().saturating_sub(at).max(16)).ok_or(Refused)?;
        let Some(dict) = dict else { continue };
        // Enciphered, its streams can't be counted (to be drawn, it comes here in clear: clear.rs).
        if dict.contains_key(ENCRYPT) {
            return Err(Refused);
        }
        let Some(start) = begins(&mut r) else { continue };
        // (To be drawn, what two dictionaries begin is looked at for both.)
        if to == PdfUse::Text && sizes.contains_key(&start) && !dict.contains_key(FILTER) && !dict.contains_key(F) {
            continue;
        }
        let packed = Packed::of(&dict)?;
        let body = data.get(start..).unwrap_or_default();
        let near = ends.find(body).unwrap_or(body.len());
        looks = looks.checked_sub(near).ok_or(Refused)?;
        let mut most = Size::default();
        for packings in &packed.ways {
            let max = if dict.contains_key(BBOX) { MAX_FORM } else { MAX_STREAM };
            let mut kept = Vec::new();
            let keep = to == PdfUse::Drawing;
            let bytes = if packings.is_empty() {
                // (Said by another object, hayro may know a length nobody can tell from here: what it
                // has is looked at again when it's drawn.)
                most.doubt |= keep && packed.picture.is_none() && dict.get_ref(LENGTH).is_some();
                // As it is: as long as it says, or up to its end.
                let n = plain_length(data, &dict, near, &mut lengths)?.min(body.len());
                m.count(n)?;
                if n > max {
                    return Err(Refused);
                }
                n
            } else {
                // To the file's end: where hayro stops is before it, and less comes out of less.
                let mut keep_it = |b: &[u8]| {
                    if keep {
                        kept.extend_from_slice(b);
                    }
                };
                let came = unpack(body, packings, max, &mut m, &mut keep_it)?;
                looks = looks.checked_sub(came.read).ok_or(Refused)?;
                came.bytes
            };
            if dict.get::<Array<'_>>(W).is_some() {
                table = table.checked_sub(bytes).ok_or(Refused)?;
            }
            if keep {
                let content = if packings.is_empty() { body.get(..bytes).unwrap_or_default() } else { &kept };
                drawing::picture_fits(packed.picture, content)?;
                // (hayro has nothing of a packed picture when it's asked for as a content.)
                if packed.picture.is_none() && drawing::pictures_within(content, &mut m).is_err() {
                    // Seen from its bytes alone, which may be anything's: a font's, a page's words.
                    if m.over {
                        return Err(Refused);
                    }
                    // Read as hayro would if it were a content: a form's, a letter's, whatever has
                    // it. A page may have it after another one, and is looked at again.
                    drawing::pictures_drawn(content, &mut m)?;
                    most.doubt = true;
                }
            }
            most.bytes = most.bytes.max(bytes);
        }
        let known = sizes.entry(start).or_default();
        *known = Size { bytes: known.bytes.max(most.bytes), doubt: known.doubt || most.doubt };
    }
    Ok(sizes)
}

/// Where a stream's bytes begin, after its dictionary; `None` when it isn't a stream's.
pub(super) fn begins(r: &mut Reader<'_>) -> Option<usize> {
    r.skip_white_spaces_and_comments();
    r.forward_tag(b"stream")?;
    while matches!(r.peek_byte(), Some(b' ' | b'\t')) {
        r.forward();
    }
    r.forward_tag(b"\n").or_else(|| r.forward_tag(b"\r\n")).or_else(|| r.forward_tag(b"\r"))?;
    Some(r.offset())
}

/// How a stream is packed.
pub(super) struct Packed {
    /// Its packings; two ways when which of LZW's is meant can't be told.
    pub ways: Vec<Vec<Packing>>,
    /// The picture format under them.
    pub picture: Option<Filter>,
}

impl Packed {
    /// As hayro reads its dictionary. Refused: what is named by reference (the object it names may
    /// be in a stream itself), a picture unpacked again, a packing whose rows are rearranged
    /// before the next one reads them, more than two packings after letters.
    pub(super) fn of(dict: &Dict<'_>) -> Result<Packed, Refused> {
        let plain = |key: &[u8]| -> Result<(), Refused> {
            let by_ref =
                dict.get_ref(key).is_some() || dict.get::<Array<'_>>(key).is_some_and(|a| a.raw_iter().any(|o| matches!(o, MaybeRef::Ref(_))));
            if by_ref { Err(Refused) } else { Ok(()) }
        };
        plain(F)?;
        plain(FILTER)?;
        let filters = filters(dict);
        let (mut one, mut picture, mut lzw) = (Vec::new(), None, false);
        let last = filters.len().saturating_sub(1);
        let mut arranged = false;
        for (i, f) in filters.iter().enumerate() {
            one.push(match f {
                Filter::FlateDecode => Packing::Flate,
                Filter::LzwDecode => Packing::Lzw(true),
                Filter::RunLengthDecode => Packing::Runs,
                Filter::AsciiHexDecode => Packing::Hex,
                Filter::Ascii85Decode => Packing::Base85,
                // Nothing, in a file that isn't enciphered; hayro stops at one further on.
                Filter::Crypt if i == 0 => continue,
                Filter::Crypt => break,
                Filter::DctDecode | Filter::JpxDecode | Filter::Jbig2Decode | Filter::CcittFaxDecode => {
                    if i != last {
                        return Err(Refused);
                    }
                    picture = Some(*f);
                    break;
                }
            });
            lzw |= *f == Filter::LzwDecode;
            arranged |= i != last && matches!(f, Filter::FlateDecode | Filter::LzwDecode);
        }
        // Letters cut in the middle of a byte give hayro another last one than here (it has the
        // stream to its length, not to the file's end): what one byte says is small, and still is
        // when unpacked again, not a third time.
        let after = one.iter().skip_while(|p| !matches!(p, Packing::Hex | Packing::Base85));
        if after.filter(|p| matches!(p, Packing::Flate | Packing::Lzw(_))).count() > 2 {
            return Err(Refused);
        }
        if lzw || arranged {
            plain(DP)?;
            plain(DECODE_PARMS)?;
            let given = params(dict);
            let says = |key: &[u8]| given.iter().any(|p| p.contains_key(key));
            let by_ref = |key: &[u8]| given.iter().any(|p| p.get_ref(key).is_some());
            if (arranged && says(PREDICTOR)) || (lzw && by_ref(EARLY_CHANGE)) {
                return Err(Refused);
            }
            if lzw && says(EARLY_CHANGE) {
                let late = one.iter().map(|p| if matches!(p, Packing::Lzw(_)) { Packing::Lzw(false) } else { *p }).collect();
                return Ok(Packed { ways: vec![one, late], picture });
            }
        }
        Ok(Packed { ways: vec![one], picture })
    }
}

/// A dictionary's packings, as hayro has them for a stream with it.
pub(super) fn filters(dict: &Dict<'_>) -> Vec<Filter> {
    // (A picture's in a page's content has no brackets of its own.)
    let mut text = dict.data().to_vec();
    if !text.starts_with(b"<<") {
        text = [b"<<", text.strip_suffix(b"ID").unwrap_or(&text), b">>"].concat();
    }
    text.extend(b" stream\n\nendstream");
    let stream = Reader::new(&text).read_indirect::<Stream<'_>>(&ReaderContext::dummy());
    stream.map(|s| s.filters().to_vec()).unwrap_or_default()
}

/// The dictionaries that say how a stream's packings are set.
pub(super) fn params<'a>(dict: &Dict<'a>) -> Vec<Dict<'a>> {
    let mut out = Vec::new();
    for key in [DP, DECODE_PARMS] {
        out.extend(dict.get::<Dict<'_>>(key));
        out.extend(dict.get::<Array<'_>>(key).into_iter().flat_map(|a| a.filter_iter::<Dict<'_>>().collect::<Vec<_>>()));
    }
    out
}

/// The whole numbers objects are, the biggest each: what a length by reference may be.
pub(super) type Lengths = HashMap<u32, usize>;

/// How long a stream that isn't packed is; `near`: up to the first end after it.
fn plain_length(data: &[u8], dict: &Dict<'_>, near: usize, lengths: &mut Option<Lengths>) -> Result<usize, Refused> {
    let said = match dict.get_ref(LENGTH) {
        None => dict.get::<u32>(LENGTH).and_then(|n| usize::try_from(n).ok()),
        Some(r) => lengths.get_or_insert_with(|| numbers(data)).get(&r.obj_number).copied(),
    };
    Ok(said.unwrap_or(0).max(near))
}

pub(super) fn numbers(data: &[u8]) -> Lengths {
    let mut out = HashMap::new();
    for at in memchr::memmem::find_iter(data, b"obj") {
        let mut r = Reader::new_with(data, at + 3);
        r.skip_white_spaces_and_comments();
        let Some(n) = r.read_with_context::<u32>(&ReaderContext::dummy()) else { continue };
        // Its number, before: `12 0 obj`.
        let before = data.get(at.saturating_sub(40)..at).unwrap_or_default();
        let mut words = before.rsplit(|b| !b.is_ascii_digit()).filter(|w| !w.is_empty());
        let id = words.nth(1).and_then(|w| std::str::from_utf8(w).ok()).and_then(|w| w.parse().ok());
        if let (Some(id), Ok(n)) = (id, usize::try_from(n)) {
            let known = out.entry(id).or_insert(0);
            *known = n.max(*known);
        }
    }
    out
}
