// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake EWS server's address book over MAPI ([MS-OXCMAPIHTTP] 2.2.5): `POST /mapi/nspi/`,
//! its session (`Bind`, `QueryRows`, `SeekEntries`, `Unbind`), its rows, and what a test scripts
//! on it. The requests are read and the answers written from the specifications a second time,
//! so a mistake in the client's shows.

use quatrelle_model::AddresseeKind;
use quatrelle_model::addr::directory::Colleague;

use super::*;

#[derive(Default)]
pub struct Table {
    /// Autodiscover names it, and it answers.
    pub offered: bool,
    /// Sorted by name.
    pub people: Vec<Colleague>,
    /// How many people it says there are, whatever there is.
    pub said_total: Option<u32>,
    /// The first page, whatever's asked.
    pub repeats: bool,
    /// The `ErrorCode` a request type is answered with.
    pub refused: Option<(&'static str, u32)>,
    /// The session is forgotten after this many requests.
    pub forgets_after: Option<usize>,
    /// Bytes put after each answer's rows, or an answer cut at that length.
    pub cut_at: Option<usize>,
    /// The requests answered, by type, a page's with its place.
    pub asked: Vec<String>,
    session: Option<(String, usize)>,
    count: u32,
}

/// The columns the client asks for, as the fake reads them.
fn cell(c: &Colleague, id: u32) -> Option<String> {
    let text = match id {
        0x3001 => &c.name,
        0x39FE => &c.address,
        0x3A17 => &c.title,
        0x3A18 => &c.department,
        0x3A19 => &c.office,
        0x3A08 => &c.phone,
        0x3A1C => &c.mobile,
        0x3A16 => &c.company,
        _ => return None,
    };
    (!text.is_empty()).then(|| text.clone())
}

/// A row: plain when it has every column, else each value flagged.
pub(crate) fn row(c: Option<&Colleague>, tags: &[u32]) -> Vec<u8> {
    let number = |id: u32| {
        let c = c?;
        match id {
            0x3900 => Some(u32::from(c.kind == AddresseeKind::DistributionList)),
            0x3905 if c.kind == AddresseeKind::Room => Some(0x4000_0007),
            0x0FFE => Some(if c.kind == AddresseeKind::DistributionList { 8 } else { 6 }),
            _ => None,
        }
    };
    let values: Vec<Option<Vec<u8>>> = tags
        .iter()
        .map(|t| {
            if t & 0xFFFF == 3 {
                number(t >> 16).map(|n| n.to_le_bytes().to_vec())
            } else {
                cell(c?, t >> 16).map(|s| [0xFF].into_iter().chain(s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes)).collect())
            }
        })
        .collect();
    if values.iter().all(Option::is_some) {
        return [0].into_iter().chain(values.into_iter().flatten().flatten()).collect();
    }
    let mut b = vec![1];
    for v in values {
        match v {
            Some(v) => {
                b.push(0);
                b.extend(v);
            }
            None => {
                b.push(0x0A);
                b.extend(0x8004_010Fu32.to_le_bytes());
            }
        }
    }
    b
}

/// A place in the table as an answer has it.
fn stat(current: u32, at: u32, total: u32) -> Vec<u8> {
    let mut b = vec![0xFF];
    for n in [0, 0, current, 0, at, total, 1252, 0x409, 0x409] {
        b.extend(u32::to_le_bytes(n));
    }
    b
}

/// Rows in an answer to `QueryRows`.
pub(crate) fn rows(at: u32, total: u32, tags: &[u32], people: &[Option<&Colleague>]) -> Vec<u8> {
    let mut b = vec![0; 8];
    b.extend(stat(at + 0x10, at, total));
    b.push(0xFF);
    b.extend((tags.len() as u32).to_le_bytes());
    tags.iter().for_each(|t| b.extend(t.to_le_bytes()));
    b.extend((people.len() as u32).to_le_bytes());
    people.iter().for_each(|p| b.extend(row(*p, tags)));
    b.extend([0; 4]);
    b
}

fn long(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// The place a request carries, after its first four bytes: where it is and how far to go.
fn place(b: &[u8]) -> Option<(u32, i32)> {
    let n: Vec<u32> = (0..9).map(|i| long(b, 5 + i * 4)).collect::<Option<_>>()?;
    let whole = b[..4] == [0; 4] && b[4] != 0 && n[0] == 0 && n[1] == 0 && n[6] != 1200;
    whole.then(|| (n[2], n[3] as i32))
}

impl Data {
    /// The `AddressBook` element of Autodiscover's `mapiHttp` protocol.
    pub(crate) fn nspi_protocol(&self, base: &str, id: &str) -> String {
        if !self.mapi.book.offered {
            return String::new();
        }
        format!(
            "<AddressBook><InternalUrl>{base}/mapi/nspi/?MailboxId={id}</InternalUrl><ExternalUrl>{base}/mapi/nspi/?MailboxId={id}</ExternalUrl></AddressBook>"
        )
    }

    /// One request to `/mapi/nspi/`, signed in already.
    pub(crate) fn nspi_answer(&mut self, headers: &[(String, String)], body: &[u8]) -> Answer {
        let header = |name: &str| headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone()).unwrap_or_default();
        let kind = header("X-RequestType");
        let t = &mut self.mapi.book;
        let sent = |b: Vec<u8>, set: Vec<(String, String)>| Answer::Sent {
            status: 200,
            headers: [("X-ResponseCode".to_string(), "0".to_string())].into_iter().chain(set).collect(),
            body: framed(0, 0, &b),
        };
        if let Some((k, code)) = t.refused
            && k == kind
        {
            return sent([[0; 4], code.to_le_bytes(), [0; 4]].concat(), Vec::new());
        }
        if kind == "Bind" {
            if body.len() != 45 || place(body).is_none() {
                return self.wrong("Bind's body", 12);
            }
            t.count += 1;
            t.asked.push(kind);
            let id = format!("book-{}", t.count);
            t.session = Some((id.clone(), 0));
            let b = [vec![0; 8], vec![7; 16], vec![0; 4]].concat();
            return sent(b, vec![("Set-Cookie".into(), format!("sid={id}; path=/mapi/nspi"))]);
        }
        let known = t.session.as_mut().filter(|(id, _)| header("Cookie") == format!("sid={id}"));
        let Some((_, n)) = known else { return self.wrong("no session", 10) };
        *n += 1;
        if t.forgets_after.is_some_and(|max| *n > max) {
            t.session = None;
            return self.wrong("no session", 10);
        }
        let total = t.said_total.unwrap_or(t.people.len() as u32);
        match kind.as_str() {
            "Unbind" => {
                t.asked.push(kind);
                t.session = None;
                // `UnbindSuccess` is 1.
                sent([[0; 4], [1, 0, 0, 0], [0; 4]].concat(), Vec::new())
            }
            "QueryRows" => {
                let read = (|| {
                    let (current, delta) = place(body)?;
                    let own = long(body, 41)?;
                    let count = long(body, 45)?;
                    let n = long(body, 50)? as usize;
                    let tags: Vec<u32> = (0..n).map(|i| long(body, 54 + i * 4)).collect::<Option<_>>()?;
                    let whole = own == 0 && body[49] != 0 && body.len() == 58 + n * 4;
                    whole.then_some((current, delta, count, tags))
                })();
                let Some((current, delta, count, tags)) = read else { return self.wrong("QueryRows' body", 12) };
                // A row is named by its place and 0x10.
                let from = current.saturating_sub(0x10).saturating_add_signed(delta).min(t.people.len() as u32);
                t.asked.push(format!("QueryRows {from}"));
                let from = if t.repeats { 0 } else { from };
                let page: Vec<Option<&Colleague>> = t.people.iter().skip(from as usize).take(count as usize).map(Some).collect();
                // No row there: as many empty ones as asked for.
                let page = if page.is_empty() { vec![None; count as usize] } else { page };
                let mut b = rows(from + page.len() as u32, total, &tags, &page);
                if let Some(at) = t.cut_at {
                    b.truncate(at);
                }
                sent(b, Vec::new())
            }
            "SeekEntries" => {
                let read = (|| {
                    place(body)?;
                    (body[41] != 0 && long(body, 42)? == 0x3001_001F && body[46] != 0).then_some(())?;
                    let text: Vec<u16> = body.get(47..body.len().checked_sub(6)?)?.chunks(2).map(|u| u16::from_le_bytes([u[0], u[1]])).collect();
                    let (end, text) = text.split_last()?;
                    (*end == 0).then(|| String::from_utf16_lossy(text))
                })();
                let Some(name) = read else { return self.wrong("SeekEntries' body", 12) };
                t.asked.push(format!("SeekEntries {name}"));
                match t.people.iter().position(|p| p.name.to_lowercase() >= name.to_lowercase()) {
                    Some(at) => sent([vec![0; 8], stat(at as u32 + 0x10, at as u32, total), vec![0; 5]].concat(), Vec::new()),
                    None => sent([[0; 4], 0x8004_010Fu32.to_le_bytes(), [0; 4]].concat(), Vec::new()),
                }
            }
            _ => self.wrong("a request type", 5),
        }
    }
}
