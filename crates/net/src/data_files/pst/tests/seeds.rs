// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fuzz targets' seeds for data files (`fuzz/seeds/pst`, `pst_item`, `pst_props`,
//! `pst_recurrence`) read as
//! their targets read them, without cargo-fuzz: none may panic, and what `pst_item` checks of
//! the rebuilt header holds.

use std::borrow::Cow;
use std::path::PathBuf;

use outlook_pst::{UnicodePstFile as Writer, UnicodePstMessage, UnicodePstProperty, UnicodePstPropertyKey, UnicodePstValue};

use super::*;

/// The seeds of one target, by name.
fn seeds(target: &str) -> Vec<(String, Vec<u8>)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/seeds").join(target);
    let mut out: Vec<(String, Vec<u8>)> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(&p).unwrap()))
        .collect();
    out.sort();
    assert!(!out.is_empty(), "no seeds in {}", dir.display());
    out
}

/// `pst`: a whole data file, or five-byte patches (offset, byte) to a good one (here one the
/// writer makes, the target's being an export), imported into an empty cache.
#[test]
fn the_pst_seeds_import_without_a_panic() {
    let dir = std::env::temp_dir().join(format!("quatrelle-pst-seeds-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let good = dir.join("good.pst");
    let message = UnicodePstMessage {
        subject: "Plan — café",
        sender_name: "Riley",
        sender_email: "riley@example.com",
        recipients: &[],
        body: "Hello there.",
        html_body: Some("<p>Hello <b>there</b>.</p>"),
        message_id: "<m1@example.com>",
        delivery_time: 133_485_408_000_000_000,
        message_class: "IPM.Note",
        properties: &[],
    };
    drop(Writer::create(&good, &message).unwrap());
    let good = std::fs::read(&good).unwrap();
    for (name, data) in seeds("pst") {
        let file = if data.starts_with(b"!BDN") {
            data
        } else {
            let mut file = good.clone();
            for &[a, b, c, d, byte] in data.as_chunks::<5>().0 {
                let at = u32::from_le_bytes([a, b, c, d]) as usize % file.len();
                file[at] = byte;
            }
            file
        };
        let path = dir.join(format!("{name}.pst"));
        std::fs::write(&path, &file).unwrap();
        let _ = import(&path, &Store::memory(), "d1", &mut |_| {});
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// CRC-32 as a data file keeps it: the table's polynomial, from 0, nothing XORed after.
fn pst_crc(data: &[u8]) -> u32 {
    data.iter().fold(0, |crc, b| (0..8).fold(crc ^ u32::from(*b), |c, _| if c & 1 == 1 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 }))
}

/// A data file with two messages in its Inbox, one of which has a multi-valued property whose
/// count says four billion GUIDs in a value of 32 bytes: its count patched to `FF FF FF FF` and
/// its type to `PtypMultipleGuid`, the blocks' CRCs made again.
fn a_count_past_its_value() -> Vec<u8> {
    const MARK: &[u8] = b"multi-value-count";
    let path = std::env::temp_dir().join(format!("quatrelle-pst-count-{}.pst", std::process::id()));
    let message = |subject, properties| UnicodePstMessage {
        subject,
        sender_name: "Riley",
        sender_email: "riley@example.com",
        recipients: &[],
        body: "Hello there.",
        html_body: None,
        message_id: "<count@example.com>",
        delivery_time: 133_485_408_000_000_000,
        message_class: "IPM.Note",
        properties,
    };
    let counted = [UnicodePstProperty { key: UnicodePstPropertyKey::Tag(0x6F01), value: UnicodePstValue::MultipleBinary(&[MARK]) }];
    drop(Writer::create(&path, &message("Kept", &[])).unwrap());
    drop(Writer::append_many(&path, &[message("Counted", &counted)]).unwrap());
    let mut f = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    // The data blocks, each found from the trailer that ends it on a 64-byte boundary.
    let mut blocks = Vec::new();
    for end in (64..=f.len()).step_by(64) {
        let size = usize::from(u16::from_le_bytes([f[end - 16], f[end - 15]]));
        let Some(start) = end.checked_sub((size + 16).div_ceil(64) * 64) else { continue };
        if size > 0 && size <= 8176 && pst_crc(&f[start..start + size]).to_le_bytes() == f[end - 12..end - 8] {
            blocks.push((start, size, end));
        }
    }
    let find = |f: &[u8], what: &[u8]| {
        let at: Vec<usize> = f.windows(what.len()).enumerate().filter(|(_, w)| *w == what).map(|(at, _)| at).collect();
        assert_eq!(at.len(), 1, "{what:?}");
        at[0]
    };
    let value = find(&f, MARK) - 8;
    assert_eq!(f[value..value + 8], [1, 0, 0, 0, 8, 0, 0, 0], "one value, after its offset");
    f[value..value + 4].copy_from_slice(&[0xFF; 4]);
    let record = find(&f, &[0x01, 0x6F, 0x02, 0x11]);
    f[record + 2..record + 4].copy_from_slice(&0x1048_u16.to_le_bytes());
    for (start, size, end) in blocks {
        if [value, record].iter().any(|at| (start..start + size).contains(at)) {
            let crc = pst_crc(&f[start..start + size]);
            f[end - 12..end - 8].copy_from_slice(&crc.to_le_bytes());
        }
    }
    f
}

/// Write `pst`'s seeds the writer makes: `multi-value-count` ([`a_count_past_its_value`]).
#[test]
#[ignore = "writes the fuzz target's seeds into the checkout"]
fn make_the_pst_seeds() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/seeds/pst");
    std::fs::write(dir.join("multi-value-count"), a_count_past_its_value()).unwrap();
}

/// `pst`'s `multi-value-count`: a message whose multi-valued property counts four billion GUIDs
/// in a value of 32 bytes. The reader made room for all of them before reading one, more memory
/// than the machine has, and the import aborted, which no `catch_unwind` stops; now the message
/// is skipped as damaged, and the other comes in.
#[test]
fn a_count_past_its_value_costs_its_message_only() {
    let (_, file) = seeds("pst").into_iter().find(|(name, _)| name == "multi-value-count").unwrap();
    let path = std::env::temp_dir().join(format!("quatrelle-pst-count-seed-{}.pst", std::process::id()));
    std::fs::write(&path, file).unwrap();
    let done = import(&path, &Store::memory(), "d1", &mut |_| {});
    let _ = std::fs::remove_file(&path);
    let done = done.unwrap();
    assert_eq!((done.messages, done.skipped), (1, 1), "{done:?}");
}

/// `pst_item`'s input: properties, each an id, a kind, a length and the value (5 starts the next
/// recipient's), as the target reads them.
fn props(mut data: &[u8]) -> (Vec<(u16, Val<'_>)>, Vec<Vec<(u16, Val<'_>)>>) {
    let mut item = Vec::new();
    let mut recipients: Vec<Vec<(u16, Val<'_>)>> = Vec::new();
    while let [a, b, kind, l1, l2, rest @ ..] = data {
        let len = usize::from(u16::from_le_bytes([*l1, *l2])).min(rest.len());
        let (value, after) = rest.split_at(len);
        data = after;
        let id = u16::from_le_bytes([*a, *b]);
        let number = |n: usize| value.iter().take(n).rev().fold(0i64, |acc, b| (acc << 8) | i64::from(*b));
        let v = match kind {
            0 => Val::Text(String::from_utf8_lossy(value)),
            1 => Val::Bin(value),
            2 => Val::Int(i64::from(number(4) as i32)),
            3 => Val::Bool(value.first().is_some_and(|b| *b != 0)),
            4 => Val::Time(number(8)),
            5 => {
                recipients.push(Vec::new());
                continue;
            }
            6 => {
                Val::Text(Cow::Owned(String::from_utf16_lossy(&value.as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c)).collect::<Vec<_>>())))
            }
            7 => Val::Texts(value.split(|b| *b == 0).map(|t| String::from_utf8_lossy(t).into_owned()).collect()),
            _ => Val::Other,
        };
        match recipients.last_mut() {
            Some(r) => r.push((id, v)),
            None => item.push((id, v)),
        }
    }
    (item, recipients)
}

/// `pst_item`: each seed rebuilds, its added header lines clean, ASCII and short.
#[test]
fn the_pst_item_seeds_rebuild_with_clean_lines() {
    for (name, data) in seeds("pst_item") {
        let (item, recipients) = props(&data);
        let (raw, summary) = rebuilt(&item, &recipients).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!((-1..=1).contains(&summary.importance), "{name}");
        assert!(summary.flags.keywords.len() <= 65 && summary.flags.keywords.iter().all(|k| quatrelle_model::is_keyword(k)), "{name}");
        let end = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(raw.len());
        for line in String::from_utf8_lossy(&raw[..end]).split("\r\n") {
            assert!(line.len() <= 998 && line.chars().all(|c| c == '\t' || !c.is_control()), "{name}: {line:?}");
        }
        let _ = mime::parse(&raw);
    }
}

/// `pst_props`: a little-endian code page, a byte saying HTML, then the bytes.
#[test]
fn the_pst_props_seeds_read_in_every_page() {
    for (_, data) in seeds("pst_props") {
        let [a, b, c, d, html, bytes @ ..] = data.as_slice() else { continue };
        let cp = u32::from_le_bytes([*a, *b, *c, *d]);
        let _ = text_from_bytes(bytes, cp, html & 1 == 1);
        for page in [0, 932, 936, 949, 1200, 1201, 1251, 1252, 20127, 50220, 50225, 51932, 54936, 65000, 65001, 10007, 28606, 99_999] {
            let _ = text_from_bytes(bytes, page, html & 1 == 1);
        }
    }
}

/// `pst_recurrence`: the first occurrence's start (eight bytes), then an appointment's pattern;
/// the series and its changed occurrences, each replacing one occurrence, written and read again.
#[test]
fn the_pst_recurrence_seeds_read_without_a_panic() {
    for (name, data) in seeds("pst_recurrence") {
        let Some((start, pattern)) = data.split_first_chunk::<8>() else { continue };
        let events = super::super::repeating(pattern, i64::from_le_bytes(*start));
        let (series, changed) = events.split_first().unwrap();
        assert!(series.recurrence_id.is_none() && !changed.is_empty(), "{name}");
        for e in changed {
            assert!(e.recurrence_id.is_some() && e.rrule.is_none() && e.exdates.is_empty() && e.end >= e.start, "{name}");
            assert_eq!(e.uid, series.uid);
        }
        let _ = quatrelle_model::ical::parse(&quatrelle_model::ical::write(&events, None, 0), 0);
    }
}
