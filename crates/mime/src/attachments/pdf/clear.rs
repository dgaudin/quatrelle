// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A PDF protected against copying or printing that asks for no password (a bank's statement, a
//! pay slip), written again in clear, for its streams to be counted.
//!
//! hayro would open it as it is, but what it reads then can't be counted beforehand: the key of a
//! stream goes with the number its object has, and a file made for it has hayro read another number
//! there than the one it shows. So hayro never has the enciphered file: what is counted is the copy
//! in clear, and that copy is what hayro opens.
//!
//! The ciphers are hayro's own: every stream and string is handed to it in a file of ours, with the
//! protection's own dictionary and no packing, so that nothing is unpacked there. The copy keeps
//! every object where it was, for the table that says where they are to stay right: what is in clear
//! is never longer, but for a string's escapes; one that has no room goes at the end.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::ops::Range;
use std::sync::Arc;

use hayro_syntax::object::dict::keys::{ENCRYPT, FILTER, ID, LENGTH, NAME, ROOT, TYPE};
use hayro_syntax::object::{Array, Dict, Name, ObjRef, Object, ObjectIdentifier, Stream, String as Words};
use hayro_syntax::reader::{Reader, ReaderContext, ReaderExt};
use hayro_syntax::{Filter, Pdf};

use super::chain::Refused;
use super::streams::{LOOKS, Lengths, begins, filters, numbers, params};

/// How often an object may be there again, each time in place of the one before: a file signed or
/// filled in has it a few times.
const MAX_AGAIN: usize = 32;
const MAX_TRAILERS: usize = 64;
/// The strings of its objects, and where their lengths are said: a file may be nothing else.
const MAX_PARTS: usize = 2_000_000;

/// The file in clear; `None` when it isn't enciphered. Refused: a password is asked for, or its
/// protection isn't one hayro knows.
pub(super) fn clear(data: &[u8], on: &mut dyn FnMut() -> bool) -> Result<Option<Vec<u8>>, Refused> {
    if memchr::memmem::find(data, b"/Encrypt").is_none() {
        return Ok(None);
    }
    let mut read = Read { data, looks: data.len().saturating_mul(LOOKS).saturating_add(4 << 20), lengths: None, parts: MAX_PARTS };
    let (objects, mut trailers) = read.objects(on)?;
    trailers.extend(read.trailers()?);
    let Some(lock) = trailers.iter().rev().find_map(|t| Lock::of(data, t, &objects)) else { return Ok(None) };

    // The objects by number, the same one again in another file of ours.
    let mut rounds: Vec<Vec<&Found>> = Vec::new();
    let mut times: HashMap<ObjectIdentifier, usize> = HashMap::new();
    for o in &objects {
        let n = times.entry(o.id).or_insert(0);
        if *n >= MAX_AGAIN {
            return Err(Refused);
        }
        if *n == rounds.len() {
            rounds.push(Vec::new());
        }
        rounds.get_mut(*n).ok_or(Refused)?.push(o);
        *n += 1;
    }
    let mut copy = Copy { bytes: data.to_vec(), free: Free::of(&objects), moved: Vec::new() };
    for round in &rounds {
        copy.write(round, &lock, on)?;
    }
    for t in &trailers {
        copy.unlock(t);
    }
    copy.end(&lock.root);
    Ok(Some(copy.bytes))
}

/// An object of the file.
struct Found {
    id: ObjectIdentifier,
    /// Where it is, a stream's own bytes aside.
    at: Range<usize>,
    strings: Vec<Range<usize>>,
    stream: Option<Enciphered>,
}

struct Enciphered {
    at: Range<usize>,
    /// The cipher it names, when it isn't the file's.
    cipher: Option<Vec<u8>>,
    /// Where its length is said.
    length: Option<Range<usize>>,
}

/// Goes through the file.
struct Read<'a> {
    data: &'a [u8],
    /// Bytes it may still look at, some of them again.
    looks: usize,
    lengths: Option<Lengths>,
    /// How many [`Part`]s it may still have.
    parts: usize,
}

impl<'a> Read<'a> {
    fn look(&mut self, bytes: usize) -> Result<(), Refused> {
        self.looks = self.looks.checked_sub(bytes.max(16)).ok_or(Refused)?;
        Ok(())
    }

    /// The objects that have something enciphered, one after the other, and the dictionaries among
    /// them that end the file (a table that is a stream).
    fn objects(&mut self, on: &mut dyn FnMut() -> bool) -> Result<(Vec<Found>, Vec<Range<usize>>), Refused> {
        let (mut objects, mut trailers) = (Vec::new(), Vec::new());
        let mut next = 0;
        for at in memchr::memmem::find_iter(self.data, b"obj") {
            if at < next {
                continue;
            }
            if !on() {
                return Err(Refused);
            }
            let Some(id) = number_before(self.data, at) else { continue };
            let mut r = Reader::new_with(self.data, at + 3);
            r.skip_white_spaces_and_comments();
            let from = r.offset();
            let Some(text) = r.skip::<Object<'_>>(false) else {
                self.look(self.data.len().saturating_sub(from))?;
                continue;
            };
            self.look(r.offset().saturating_sub(at))?;
            next = r.offset();
            let mut found = Found { id, at: from..next, strings: Vec::new(), stream: None };
            let mut length = None;
            if text.starts_with(b"<<") {
                let Some(dict) = Reader::new(text).read_with_context::<Dict<'_>>(&ReaderContext::dummy()) else { continue };
                if let Some(start) = begins(&mut r) {
                    let kind = dict.get::<Name<'_>>(TYPE);
                    if dict.contains_key(ENCRYPT) {
                        trailers.push(found.at.clone());
                    }
                    let end = self.end(start, &dict)?;
                    next = end;
                    // The table is never enciphered. (What is said of the file isn't drawn.)
                    if kind.as_deref().is_some_and(|k| k == b"XRef" || k == b"Metadata") {
                        continue;
                    }
                    found.stream = Some(Enciphered { at: start..end, cipher: cipher(&dict), length: None });
                }
            }
            let parts = parts(text, self.parts)?;
            self.parts -= parts.len();
            for part in parts {
                match part {
                    Part::String(s) => found.strings.push(from + s.start..from + s.end),
                    Part::Length(s) => length = length.or(Some(from + s.start..from + s.end)),
                }
            }
            if let Some(s) = &mut found.stream {
                s.length = length;
            }
            if found.stream.is_some() || !found.strings.is_empty() || text.starts_with(b"<<") {
                objects.push(found);
            }
        }
        Ok((objects, trailers))
    }

    /// Where a stream ends, as hayro has it: where its length says, or at the first end there is.
    fn end(&mut self, start: usize, dict: &Dict<'_>) -> Result<usize, Refused> {
        let said = match dict.get_ref(LENGTH) {
            None => dict.get::<u32>(LENGTH).and_then(|n| usize::try_from(n).ok()),
            Some(r) => self.lengths.get_or_insert_with(|| numbers(self.data)).get(&r.obj_number).copied(),
        };
        if let Some(end) = said.and_then(|n| start.checked_add(n)).filter(|end| *end <= self.data.len()) {
            let mut r = Reader::new_with(self.data, end);
            r.skip_white_spaces();
            if r.forward_tag(b"endstream").is_some() {
                return Ok(end);
            }
        }
        let body = self.data.get(start..).unwrap_or_default();
        let near = memchr::memmem::find(body, b"endstream").unwrap_or(body.len());
        self.look(near)?;
        let body = body.get(..near).unwrap_or_default();
        Ok(start + body.iter().rposition(|b| !matches!(b, 0 | 9 | 10 | 12 | 13 | 32)).map_or(0, |last| last + 1))
    }

    /// The dictionaries that say how the file ends.
    fn trailers(&mut self) -> Result<Vec<Range<usize>>, Refused> {
        let mut out = Vec::new();
        for at in memchr::memmem::find_iter(self.data, b"trailer").take(MAX_TRAILERS) {
            let mut r = Reader::new_with(self.data, at + 7);
            r.skip_white_spaces_and_comments();
            let from = r.offset();
            if r.read_with_context::<Dict<'_>>(&ReaderContext::dummy()).is_some() {
                self.look(r.offset() - from)?;
                out.push(from..r.offset());
            } else {
                self.look(self.data.len().saturating_sub(from))?;
            }
        }
        Ok(out)
    }
}

/// The number of the object that begins with the `obj` at `at`.
fn number_before(data: &[u8], at: usize) -> Option<ObjectIdentifier> {
    let before = data.get(at.saturating_sub(40)..at)?;
    let digits = |b: &[u8]| b.iter().rev().take_while(|b| b.is_ascii_digit()).count();
    let mut text = before;
    let mut number = || {
        text = text.trim_ascii_end();
        let (rest, n) = text.split_at(text.len() - digits(text));
        text = rest;
        std::str::from_utf8(n).ok().filter(|n| !n.is_empty())
    };
    let generation = number()?.parse().ok()?;
    let id = number()?.parse().ok()?;
    Some(ObjectIdentifier::new(id, generation))
}

/// The cipher a stream names itself.
fn cipher(dict: &Dict<'_>) -> Option<Vec<u8>> {
    (filters(dict).first() == Some(&Filter::Crypt))
        .then(|| params(dict).first().and_then(|p| p.get::<Name<'_>>(NAME)).map_or_else(|| b"Identity".to_vec(), |n| n.to_vec()))
}

enum Part {
    String(Range<usize>),
    /// What the object's own dictionary has as its length.
    Length(Range<usize>),
}

/// The strings of an object, wherever they are in it, and its length: `most` of them.
fn parts(text: &[u8], most: usize) -> Result<Vec<Part>, Refused> {
    let mut out = Vec::new();
    let (mut at, mut depth) = (0usize, 0usize);
    let string = |at: usize| {
        let mut r = Reader::new_with(text, at);
        r.skip::<Words<'_>>(false).map(|_| r.offset())
    };
    while let Some(b) = text.get(at) {
        if out.len() >= most {
            return Err(Refused);
        }
        let two = text.get(at..at + 2);
        at += match b {
            b'<' if two == Some(b"<<") => {
                depth += 1;
                2
            }
            b'>' if two == Some(b">>") => {
                depth = depth.saturating_sub(1);
                2
            }
            b'<' | b'(' => match string(at) {
                Some(end) => {
                    out.push(Part::String(at..end));
                    end - at
                }
                None => 1,
            },
            b'%' => text.get(at..).and_then(|t| memchr::memchr2(b'\n', b'\r', t)).unwrap_or(text.len()),
            b'/' if depth == 1 && text.get(at..at + 7) == Some(b"/Length") => {
                let mut r = Reader::new_with(text, at + 7);
                r.skip_white_spaces();
                let from = r.offset();
                let ctx = ReaderContext::dummy();
                if from > at + 7 && (r.read_with_context::<ObjRef>(&ctx).is_some() || r.read_with_context::<u32>(&ctx).is_some()) {
                    out.push(Part::Length(from..r.offset()));
                }
                7
            }
            _ => 1,
        };
    }
    Ok(out)
}

/// What a file is protected with.
struct Lock {
    /// The protection's dictionary, as it's written.
    how: Vec<u8>,
    id: Vec<u8>,
    /// The file's root, by its number.
    root: String,
}

impl Lock {
    fn of(data: &[u8], trailer: &Range<usize>, objects: &[Found]) -> Option<Lock> {
        let ctx = ReaderContext::dummy();
        let dict = Reader::new(data.get(trailer.clone())?).read_with_context::<Dict<'_>>(&ctx)?;
        let how = match dict.get_ref(ENCRYPT) {
            Some(r) => {
                let is_it = |o: &&Found| o.id == r.into() && o.stream.is_none();
                data.get(objects.iter().rev().find(is_it)?.at.clone())?.to_vec()
            }
            None => dict.get::<Dict<'_>>(ENCRYPT)?.data().to_vec(),
        };
        Reader::new(&how).read_with_context::<Dict<'_>>(&ctx).filter(|d| d.contains_key(FILTER))?;
        let id = dict.get::<Array<'_>>(ID).and_then(|a| a.flex_iter().next::<Words<'_>>()).map(|s| s.to_vec()).unwrap_or_default();
        let root = dict.get_ref(ROOT)?;
        Some(Lock { how, id, root: format!("{} {} R", root.obj_number, root.gen_number) })
    }
}

/// Numbers no object of the file has.
struct Free {
    taken: BTreeSet<u32>,
    next: u32,
}

impl Free {
    fn of(objects: &[Found]) -> Free {
        Free { taken: objects.iter().map(|o| o.id.obj_number).collect(), next: 0 }
    }

    fn one(&mut self) -> u32 {
        self.next = self.next.saturating_add(1);
        while self.taken.contains(&self.next) {
            self.next = self.next.saturating_add(1);
        }
        self.next
    }
}

struct Copy {
    bytes: Vec<u8>,
    free: Free,
    /// The strings that have no room where they were, by the number they're given.
    moved: Vec<(u32, String)>,
}

impl Copy {
    /// Each of these objects in clear, where it is.
    fn write(&mut self, round: &[&Found], lock: &Lock, on: &mut dyn FnMut() -> bool) -> Result<(), Refused> {
        let file = ours(round, &self.bytes, lock);
        let pdf = Pdf::new(Arc::new(file)).map_err(|_| Refused)?;
        for o in round {
            if !on() {
                return Err(Refused);
            }
            let given = pdf.xref().get::<Stream<'_>>(o.id).ok_or(Refused)?;
            if let Some(s) = &o.stream {
                let clear = given.raw_data();
                self.put(s.at.clone(), &clear, b' ');
                // Its new length, for what follows it not to be taken for its own.
                let said = clear.len().min(s.at.len()).to_string();
                if let Some(at) = s.length.clone().filter(|at| said.len() <= at.len()) {
                    self.put(at, said.as_bytes(), b' ');
                }
            }
            let words = given.dict().get::<Array<'_>>(STRINGS);
            let mut words = words.iter().flat_map(|w| w.iter::<Words<'_>>());
            for at in &o.strings {
                let clear = words.next().ok_or(Refused)?;
                self.string(at.clone(), &clear);
            }
        }
        Ok(())
    }

    /// `bytes` in place of what is at `at`, and `fill` after them.
    fn put(&mut self, at: Range<usize>, bytes: &[u8], fill: u8) {
        if let Some(to) = self.bytes.get_mut(at) {
            to.iter_mut().zip(bytes.iter().chain(std::iter::repeat(&fill))).for_each(|(t, b)| *t = *b);
        }
    }

    /// A string in clear, whichever way it has room; or the number of one at the end.
    fn string(&mut self, at: Range<usize>, clear: &[u8]) {
        if clear.len().saturating_mul(2).saturating_add(2) <= at.len() {
            return self.put(at, hex(clear).as_bytes(), b' ');
        }
        let short = literal(clear);
        if short.len() <= at.len() {
            return self.put(at, &short, b' ');
        }
        let number = self.free.one();
        let named = format!(" {number} 0 R");
        if named.len() <= at.len() {
            self.moved.push((number, hex(clear)));
            self.put(at, named.as_bytes(), b' ');
        } else {
            self.put(at, b"()", b' ');
        }
    }

    /// The file no longer says that it's enciphered.
    fn unlock(&mut self, trailer: &Range<usize>) {
        let Some(text) = self.bytes.get_mut(trailer.clone()) else { return };
        let found: Vec<usize> = memchr::memmem::find_iter(text, b"/Encrypt").collect();
        for at in found {
            if text.get(at + 8).is_none_or(|b| !b.is_ascii_alphanumeric())
                && let Some(name) = text.get_mut(at..at + 8)
            {
                name.copy_from_slice(b"/Decoded");
            }
        }
    }

    /// The strings that had no room, after everything, and where they are: a table of their own,
    /// that sends back to the file's.
    fn end(&mut self, root: &str) {
        if self.moved.is_empty() {
            return;
        }
        let last = memchr::memmem::rfind(&self.bytes, b"startxref").and_then(|at| {
            let mut r = Reader::new_with(&self.bytes, at + 9);
            r.skip_white_spaces_and_comments();
            r.read_with_context::<u32>(&ReaderContext::dummy())
        });
        let mut table = String::from("xref\n");
        self.bytes.push(b'\n');
        for (number, words) in std::mem::take(&mut self.moved) {
            let _ = writeln!(table, "{number} 1\n{:010} 00000 n ", self.bytes.len());
            self.bytes.extend(format!("{number} 0 obj\n{words}\nendobj\n").as_bytes());
        }
        let before = last.map(|n| format!(" /Prev {n}")).unwrap_or_default();
        let _ = write!(table, "trailer\n<< /Root {root}{before} >>\nstartxref\n{}\n%%EOF\n", self.bytes.len());
        self.bytes.extend(table.as_bytes());
    }
}

/// The key our files have an object's strings under.
const STRINGS: &[u8] = b"Strings";

/// A file with these objects' streams and strings, each under its own number, none packed.
fn ours(round: &[&Found], data: &[u8], lock: &Lock) -> Vec<u8> {
    let mut free = Free { taken: round.iter().map(|o| o.id.obj_number).collect(), next: 0 };
    let (root, pages, page) = (free.one(), free.one(), free.one());
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut table = String::from("xref\n");
    let place = |out: &mut Vec<u8>, table: &mut String, number: u32, generation: i32| {
        let _ = writeln!(table, "{number} 1\n{:010} {generation:05} n ", out.len());
        out.extend(format!("{number} {generation} obj\n").as_bytes());
    };
    for (number, what) in [
        (root, format!("<< /Type /Catalog /Pages {pages} 0 R >>")),
        (pages, format!("<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>")),
        (page, format!("<< /Type /Page /Parent {pages} 0 R /MediaBox [0 0 9 9] >>")),
    ] {
        place(&mut out, &mut table, number, 0);
        out.extend(what.as_bytes());
        out.extend(b"\nendobj\n");
    }
    for o in round {
        place(&mut out, &mut table, o.id.obj_number, o.id.gen_number);
        let bytes = o.stream.as_ref().and_then(|s| data.get(s.at.clone())).unwrap_or_default();
        out.extend(format!("<< /Length {} ", bytes.len()).as_bytes());
        if let Some(name) = o.stream.as_ref().and_then(|s| s.cipher.as_ref()) {
            let name: String = name.iter().map(|b| format!("#{b:02x}")).collect();
            out.extend(format!("/Filter /Crypt /DecodeParms << /Name /{name} >> ").as_bytes());
        }
        out.extend(b"/Strings [");
        for at in &o.strings {
            let ctx = ReaderContext::dummy();
            let words = data.get(at.clone()).and_then(|w| Reader::new(w).read_with_context::<Words<'_>>(&ctx).map(|w| hex(&w)));
            out.extend(words.unwrap_or_else(|| "<>".into()).as_bytes());
        }
        out.extend(b"] >>\nstream\n");
        out.extend(bytes);
        out.extend(b"\nendstream\nendobj\n");
    }
    let at = out.len();
    out.extend(table.as_bytes());
    out.extend(format!("trailer\n<< /Root {root} 0 R /ID [{}] /Encrypt ", hex(&lock.id)).as_bytes());
    out.extend(&lock.how);
    out.extend(format!(" >>\nstartxref\n{at}\n%%EOF\n").as_bytes());
    out
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2 + 2);
    out.push('<');
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out.push('>');
    out
}

fn literal(bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![b'('];
    for b in bytes {
        match b {
            b'\r' => out.extend(b"\\r"),
            b'(' | b')' | b'\\' => out.extend([b'\\', *b]),
            _ => out.push(*b),
        }
    }
    out.push(b')');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A string goes back where it was, as it has room there; or at the end, by a number.
    #[test]
    fn a_string_goes_where_it_has_room() {
        let put = |room: usize, clear: &[u8]| {
            let mut c = Copy { bytes: vec![b'x'; room], free: Free { taken: BTreeSet::from([1, 2]), next: 0 }, moved: Vec::new() };
            c.string(0..room, clear);
            c.end("1 0 R");
            String::from_utf8(c.bytes).unwrap()
        };
        assert_eq!(put(9, b"abc"), "<616263> ");
        assert_eq!(put(6, b"a)b"), "(a\\)b)");
        let moved = put(8, b"((()))\\");
        assert!(moved.starts_with(" 3 0 R  \n3 0 obj\n<2828282929295c>\nendobj\n") && moved.contains("<< /Root 1 0 R >>"), "{moved}");
        assert_eq!(put(5, b"(((((("), "()   ");
    }

    /// As big as they come, and made to be gone through again and again.
    #[test]
    fn it_takes_its_time_and_no_more() {
        let locked = std::fs::read("../../fuzz/seeds/files_text/locked_aes256.pdf").unwrap();
        let many = |what: &[u8]| [&locked, &what.repeat(((8 << 20) / what.len()).max(1))[..]].concat();
        let big = [b"40 0 obj\n<< /Length 8388608 >>\nstream\n", &vec![7u8; 8 << 20][..], b"\nendstream\nendobj\n"].concat();
        for data in [many(b"trailer << "), many(b"40 0 obj << "), many(b"40 0 obj << >> stream\n"), many(b"40 0 obj (a) "), many(b"(<<%"), many(&big)]
        {
            let began = std::time::Instant::now();
            let _ = clear(&data, &mut || true);
            eprintln!("{:?} {:?}", String::from_utf8_lossy(&data[locked.len()..].iter().take(24).copied().collect::<Vec<_>>()), began.elapsed());
            assert!(began.elapsed().as_secs() < 60);
        }
    }
}
