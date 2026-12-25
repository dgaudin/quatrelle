// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The offline address book's people ([MS-OXOAB] 2.9, the full details file, version 4): which
//! columns the records have, then a record each: its length, a bit a column saying whether it's
//! there, and the values. Each record is read within its own length, a column nobody asked for
//! passed over by its type.

use quatrelle_model::addr::directory::book::BookFile;
use quatrelle_model::addr::directory::{Colleague, MAX_PEOPLE};

use super::blocks::Blocks;
use crate::exchange::mapi::Cut;
use crate::exchange::mapi::nspi::table::kind_of;

/// The largest record, and table of columns, read.
const MAX_RECORD: usize = 4 << 20;
const MAX_META: usize = 64 << 10;
/// The most columns taken.
const MAX_COLUMNS: u32 = 2_000;

type Read<T> = std::result::Result<T, &'static str>;

/// Everyone in the file with an address to write to, in a copy numbered `seq`, taken at `now`.
pub fn people(mut file: Blocks<'_>, seq: u32, now: i64) -> Read<BookFile> {
    if file.u32()? != 0x20 {
        return Err("another version of the address book");
    }
    // `ulSerial`, a checksum of the rest: each block has its own.
    file.u32()?;
    let count = file.u32()?;
    if count > MAX_PEOPLE {
        return Err("more people than Quatrelle keeps");
    }
    let meta = sized(&mut file, MAX_META)?;
    let mut c = Cut::new(meta);
    // The address book's own columns, then the people's.
    columns(&mut c).ok_or("its columns")?;
    let columns = columns(&mut c).ok_or("its columns")?;
    // The address book's own record: its name and number.
    sized(&mut file, MAX_RECORD)?;
    let mut book = BookFile::new(seq, now);
    for _ in 0..count {
        let who = person(sized(&mut file, MAX_RECORD)?, &columns).ok_or("a record that isn't one")?;
        if !who.address.is_empty() && !book.push(&who) {
            return Err("more text than Quatrelle keeps");
        }
    }
    if !file.is_over() {
        return Err("more than it says");
    }
    Ok(book)
}

/// A structure that says its length first, itself included: what follows it.
fn sized<'f>(file: &'f mut Blocks<'_>, max: usize) -> Read<&'f [u8]> {
    let size = usize::try_from(file.u32()?).ok().and_then(|n| n.checked_sub(4)).filter(|n| *n <= max).ok_or("a length out of bounds")?;
    file.bytes(size)
}

/// A table of columns (`OAB_PROP_TABLE`): the property of each.
fn columns(c: &mut Cut<'_>) -> Option<Vec<u32>> {
    let count = c.u32().filter(|n| *n <= MAX_COLUMNS)?;
    let mut out = Vec::new();
    for _ in 0..count {
        out.push(c.u32()?);
        c.u32()?;
    }
    Some(out)
}

/// A record (`OAB_V4_REC`), read whole.
fn person(record: &[u8], columns: &[u32]) -> Option<Colleague> {
    let mut c = Cut::new(record);
    let present = c.bytes(columns.len().div_ceil(8))?;
    let mut who = Colleague::default();
    let (mut shown, mut shown_ex, mut object) = (None, None, None);
    for (i, tag) in columns.iter().enumerate() {
        // The first column is the highest bit.
        let byte = present.get(i / 8)?;
        if byte & (0x80u8 >> (i % 8)) == 0 {
            continue;
        }
        let field = match tag >> 16 {
            0x3001 => &mut who.name,
            0x39FE => &mut who.address,
            0x3A17 => &mut who.title,
            0x3A18 => &mut who.department,
            0x3A19 => &mut who.office,
            0x3A08 => &mut who.phone,
            0x3A1C => &mut who.mobile,
            0x3A16 => &mut who.company,
            id => {
                let number = value(&mut c, tag & 0xFFFF)?.number();
                match id {
                    0x3900 => shown = number,
                    0x3905 => shown_ex = number,
                    0x0FFE => object = number,
                    _ => {}
                }
                continue;
            }
        };
        if let Value::Text(t) = value(&mut c, tag & 0xFFFF)? {
            *field = String::from_utf8_lossy(t).into_owned();
        }
    }
    if !c.rest().is_empty() {
        return None;
    }
    who.kind = kind_of(shown, shown_ex, object);
    Some(who.cleaned())
}

enum Value<'a> {
    Text(&'a [u8]),
    Number(u32),
    Other,
}

impl Value<'_> {
    fn number(&self) -> Option<u32> {
        if let Value::Number(n) = self { Some(*n) } else { None }
    }
}

/// A value of the type `kind` ([MS-OXOAB] 2.9.6): numbers as short as they can be, texts ended by
/// a NUL, bytes after their length, several values after how many.
fn value<'a>(c: &mut Cut<'a>, kind: u32) -> Option<Value<'a>> {
    match kind {
        0x0003 => number(c).map(Value::Number),
        0x000B => c.bytes(1).map(|_| Value::Other),
        0x001E | 0x001F => {
            let end = c.rest().iter().position(|b| *b == 0)?;
            let text = c.bytes(end)?;
            c.u8()?;
            Some(Value::Text(text))
        }
        0x0102 => {
            let size = usize::try_from(number(c)?).ok()?;
            c.bytes(size).map(|_| Value::Other)
        }
        // Each value takes a byte at least: a false count ends with the record.
        0x1003 | 0x101E | 0x101F | 0x1102 => {
            for _ in 0..number(c)? {
                value(c, kind & 0x0FFF)?;
            }
            Some(Value::Other)
        }
        _ => None,
    }
}

/// A number: itself up to 0x7F, else 0x80 and how many bytes follow, the lowest first.
fn number(c: &mut Cut<'_>) -> Option<u32> {
    let first = c.u8()?;
    match first {
        0..=0x7F => Some(u32::from(first)),
        0x81..=0x84 => {
            let bytes = c.bytes(usize::from(first & 0x0F))?;
            Some(bytes.iter().rev().fold(0u32, |n, b| (n << 8) | u32::from(*b)))
        }
        _ => None,
    }
}
