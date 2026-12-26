// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The bodies of the address book's requests and answers ([MS-OXCMAPIHTTP] 2.2.5.1 `Bind`,
//! 2.2.5.12 `QueryRows`, 2.2.5.15 `SeekEntries`), the place in the table they carry
//! ([MS-OXNSPI] 2.2.8 `STAT`) and its rows (`AddressBookPropertyRow`, 2.2.1.7).

use quatrelle_model::AddresseeKind;
use quatrelle_model::addr::directory::Colleague;

use super::super::bodies::auxiliary;
use super::{Cut, Fail, Read};

/// `ErrorsReturned` ([MS-OXNSPI] 2.2.1.2): some values are missing, the rows are there.
const ERRORS_RETURNED: u32 = 0x0004_0380;
/// `NotFound`: nothing at or after the name sought.
const NOT_FOUND: u32 = 0x8004_010F;
/// Property types ([MS-OXCDATA] 2.11.1).
const UNSPECIFIED: u16 = 0x0000;
const ERROR: u16 = 0x000A;
/// The most rows an answer is read for (a page's).
const MAX_ROWS: u32 = quatrelle_model::addr::directory::PAGE;
/// The longest text read, in UTF-16 units or bytes (the server cuts at 255).
const MAX_TEXT: usize = 8 << 10;

/// The columns asked for, in this order: a person's line.
const COLUMNS: [u32; 11] = [
    0x3001_001F, // PidTagDisplayName
    0x39FE_001F, // PidTagPrimarySmtpAddress
    0x3A17_001F, // PidTagTitle
    0x3A18_001F, // PidTagDepartmentName
    0x3A19_001F, // PidTagOfficeLocation
    0x3A08_001F, // PidTagBusinessTelephoneNumber
    0x3A1C_001F, // PidTagMobileTelephoneNumber
    0x3A16_001F, // PidTagCompanyName
    0x3900_0003, // PidTagDisplayType
    0x3905_0003, // PidTagDisplayTypeEx
    0x0FFE_0003, // PidTagObjectType
];

/// A place in the table: the whole address book, sorted by name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stat {
    pub sort: u32,
    pub container: u32,
    pub current: u32,
    pub delta: i32,
    pub at: u32,
    pub total: u32,
}

impl Stat {
    fn write(&self, b: &mut Vec<u8>) {
        for n in [self.sort, self.container, self.current] {
            b.extend_from_slice(&n.to_le_bytes());
        }
        b.extend_from_slice(&self.delta.to_le_bytes());
        // The code page (1252: 1200 isn't one a server takes), then the template's and the
        // sort's languages: US English.
        for n in [self.at, self.total, 1252, 0x0409, 0x0409] {
            b.extend_from_slice(&n.to_le_bytes());
        }
    }

    fn read(c: &mut Cut<'_>) -> Option<Stat> {
        let mut n = [0u32; 9];
        for x in &mut n {
            *x = c.u32()?;
        }
        let [sort, container, current, delta, at, total, ..] = n;
        Some(Stat { sort, container, current, delta: delta.cast_signed(), at, total })
    }
}

/// `Bind`'s request: the whole address book.
pub fn bind() -> Vec<u8> {
    let mut b = vec![0; 4];
    b.push(0xFF);
    Stat::default().write(&mut b);
    b.extend_from_slice(&[0; 4]);
    b
}

/// `Bind`'s answer: the session is open.
pub fn bound(body: &[u8]) -> Read<()> {
    let mut c = Cut::new(body);
    code(&mut c, &[])?;
    c.bytes(16).ok_or(Fail::Unreadable("Bind's answer"))?;
    auxiliary(&mut c)
}

fn columns(b: &mut Vec<u8>) {
    b.push(0xFF);
    b.extend_from_slice(&u32::try_from(COLUMNS.len()).unwrap_or(0).to_le_bytes());
    COLUMNS.iter().for_each(|t| b.extend_from_slice(&t.to_le_bytes()));
}

/// `QueryRows`' request: `count` rows from `at`.
pub fn query_rows(at: &Stat, count: u32) -> Vec<u8> {
    let mut b = vec![0; 4];
    b.push(0xFF);
    at.write(&mut b);
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&count.to_le_bytes());
    columns(&mut b);
    b.extend_from_slice(&[0; 4]);
    b
}

/// `SeekEntries`' request: the first name at or after `name`.
pub fn seek_entries(name: &str) -> Vec<u8> {
    let mut b = vec![0; 4];
    b.push(0xFF);
    Stat::default().write(&mut b);
    b.push(0xFF);
    b.extend_from_slice(&0x3001_001Fu32.to_le_bytes());
    b.push(0xFF);
    name.trim().encode_utf16().filter(|u| *u != 0).take(255).chain([0]).for_each(|u| b.extend_from_slice(&u.to_le_bytes()));
    // No table of one's own, no columns, no auxiliary buffer.
    b.extend_from_slice(&[0; 6]);
    b
}

/// `SeekEntries`' answer: where the name is, `None` when there's nothing from there on.
pub fn sought(body: &[u8]) -> Read<Option<Stat>> {
    let mut c = Cut::new(body);
    if code(&mut c, &[ERRORS_RETURNED, NOT_FOUND])? == NOT_FOUND {
        return Ok(None);
    }
    stat(&mut c).map(|s| Some(Stat { delta: 0, ..s }))
}

/// `QueryRows`' answer: the place after the rows, and the people in them. A row that names no one
/// (past the end, or hidden) is an empty one: it keeps the others at their place.
pub fn rows(body: &[u8]) -> Read<(Stat, Vec<Colleague>)> {
    const BAD: Fail = Fail::Unreadable("the address book's rows");
    let mut c = Cut::new(body);
    code(&mut c, &[ERRORS_RETURNED])?;
    let at = stat(&mut c)?;
    if c.u8().ok_or(BAD)? == 0 {
        auxiliary(&mut c)?;
        return Ok((at, Vec::new()));
    }
    let count = c.u32().and_then(|n| usize::try_from(n).ok()).filter(|n| *n <= COLUMNS.len()).ok_or(BAD)?;
    let mut tags = Vec::with_capacity(count);
    for _ in 0..count {
        let tag = c.u32().ok_or(BAD)?;
        let [kind_low, kind_high, ..] = tag.to_le_bytes();
        tags.push((tag >> 16, u16::from_le_bytes([kind_low, kind_high])));
    }
    let count = c.u32().filter(|n| *n <= MAX_ROWS).ok_or(BAD)?;
    let mut people = Vec::new();
    for _ in 0..count {
        people.push(row(&mut c, &tags).ok_or(BAD)?);
    }
    auxiliary(&mut c)?;
    Ok((at, people))
}

fn stat(c: &mut Cut<'_>) -> Read<Stat> {
    const BAD: Fail = Fail::Unreadable("the place in the address book");
    if c.u8().ok_or(BAD)? == 0 { Err(BAD) } else { Stat::read(c).ok_or(BAD) }
}

/// The two codes an answer begins with: the second 0, or one of those `taken`.
fn code(c: &mut Cut<'_>, taken: &[u32]) -> Read<u32> {
    let bad = || Fail::Unreadable("its codes");
    match c.u32().ok_or_else(bad)? {
        0 => {}
        n => return Err(Fail::Status(n)),
    }
    match c.u32().ok_or_else(bad)? {
        n if n == 0 || taken.contains(&n) => Ok(n),
        n => Err(Fail::Error(n)),
    }
}

/// A value of a row: a text, a number, or something else passed over.
enum Value {
    Text(String),
    Number(u32),
    Other,
}

/// A row of the columns `tags` (each its id and its type).
fn row(c: &mut Cut<'_>, tags: &[(u32, u16)]) -> Option<Colleague> {
    let flagged = match c.u8()? {
        0 => false,
        1 => true,
        _ => return None,
    };
    let mut who = Colleague::default();
    let (mut shown, mut shown_ex, mut object) = (None, None, None);
    for (id, kind) in tags {
        let kind = if *kind == UNSPECIFIED { c.u16()? } else { *kind };
        let kind = match flagged.then(|| c.u8()) {
            None => kind,
            Some(Some(0)) => kind,
            Some(Some(1)) => continue,
            Some(Some(0x0A)) => ERROR,
            Some(_) => return None,
        };
        let value = value(c, kind)?;
        let field = match id {
            0x3001 => &mut who.name,
            0x39FE => &mut who.address,
            0x3A17 => &mut who.title,
            0x3A18 => &mut who.department,
            0x3A19 => &mut who.office,
            0x3A08 => &mut who.phone,
            0x3A1C => &mut who.mobile,
            0x3A16 => &mut who.company,
            _ => {
                if let Value::Number(n) = value {
                    match id {
                        0x3900 => shown = Some(n),
                        0x3905 => shown_ex = Some(n),
                        0x0FFE => object = Some(n),
                        _ => {}
                    }
                }
                continue;
            }
        };
        if let Value::Text(t) = value {
            *field = t;
        }
    }
    who.kind = kind_of(shown, shown_ex, object);
    Some(who.cleaned())
}

/// What an entry is, from its display types ([MS-OXOABK] 2.2.3.11, 2.2.3.12) and its object type
/// (2.2.3.10): of another organisation joined to this one, the type is in the second byte.
pub(crate) fn kind_of(shown: Option<u32>, shown_ex: Option<u32>, object: Option<u32>) -> AddresseeKind {
    if let Some(n) = shown_ex {
        let n = if n & 0x8000_0000 == 0 { n & 0xFF } else { (n >> 8) & 0xFF };
        match n {
            0x07 => return AddresseeKind::Room,
            0x08 => return AddresseeKind::Equipment,
            _ => {}
        }
    }
    match (shown, object) {
        (Some(1), _) | (_, Some(8)) => AddresseeKind::DistributionList,
        (Some(2), _) => AddresseeKind::PublicFolder,
        (Some(0 | 6), _) | (None, Some(6)) => AddresseeKind::Person,
        _ => AddresseeKind::Unknown,
    }
}

/// A value of the type `kind` ([MS-OXCMAPIHTTP] 2.2.1.1 `AddressBookPropertyValue`): texts and
/// bytes come after a byte saying whether there are any. A type no column was asked in isn't read:
/// its length isn't known, so neither is what follows.
fn value(c: &mut Cut<'_>, kind: u16) -> Option<Value> {
    match kind {
        0x0002 | 0x000B => c.bytes(if kind == 0x0002 { 2 } else { 1 }).map(|_| Value::Other),
        0x0003 => c.u32().map(Value::Number),
        ERROR => c.u32().map(|_| Value::Other),
        0x001E | 0x001F | 0x0102 => {
            if c.u8()? == 0 {
                return Some(Value::Other);
            }
            match kind {
                0x0102 => {
                    let n = usize::try_from(c.u32()?).ok()?;
                    c.bytes(n).map(|_| Value::Other)
                }
                0x001E => {
                    let end = c.rest().iter().take(MAX_TEXT).position(|b| *b == 0)?;
                    let text = String::from_utf8_lossy(c.bytes(end)?).into_owned();
                    c.u8()?;
                    Some(Value::Text(text))
                }
                _ => {
                    let end = c.rest().as_chunks::<2>().0.iter().take(MAX_TEXT).position(|u| *u == [0, 0])?;
                    let text = c.bytes(end.checked_mul(2)?)?;
                    c.u16()?;
                    let units: Vec<u16> = text.as_chunks::<2>().0.iter().map(|u| u16::from_le_bytes(*u)).collect();
                    Some(Value::Text(String::from_utf16_lossy(&units)))
                }
            }
        }
        _ => None,
    }
}
