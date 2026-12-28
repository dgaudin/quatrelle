// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What searching inside attachments costs: 10,000 made-up files (half of them PDFs of three
//! pages, a quarter Word documents, the others workbooks and texts), one a message in ten folders,
//! in a data file as the app keeps it. The words are drawn from 30,000, a few of them often as in
//! any language, with numbers of their own in each. `MC_FILES` for another count, `MC_FOLDERS` for
//! fewer folders (one: a big Inbox).
//!
//! Printed: the time the files' text takes alone, the whole reading with its rests, what it keeps
//! on the disk, what a search holds in memory, and its calls as the window makes them. Run it in a
//! release build:
//!
//! ```text
//! cargo test -p quatrelle-engine --release --lib bench::inside -- --ignored --nocapture
//! ```

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use crate::model::{Folder, FolderRole, MessageKey, Summary};
use crate::{FILES_AFTER_IDLE, SearchClock, SearchScope, Session};

use super::*;

const NOW: i64 = 1_800_000_000;

/// Numbers with no pattern, the same at each run (xorshift).
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// A word: the first of the vocabulary far more often than the last.
    fn word(&mut self) -> String {
        const SOUNDS: [&str; 16] = ["ba", "co", "di", "fu", "ga", "le", "mi", "no", "pa", "re", "si", "to", "va", "lu", "che", "tra"];
        let r = (self.roll() % 1_000_000) as f64 / 1_000_000.0;
        let mut n = (30_000f64.powf(r)) as u64 + 20;
        let mut w = String::new();
        while n > 0 {
            w.push_str(SOUNDS[(n % 16) as usize]);
            n /= 16;
        }
        w
    }

    fn line(&mut self, words: usize) -> String {
        let mut l = String::new();
        for i in 0..words {
            if i > 0 {
                l.push(' ');
            }
            if self.roll().is_multiple_of(25) {
                let _ = write!(l, "{}", self.roll() % 100_000);
            } else {
                l.push_str(&self.word());
            }
        }
        l
    }
}

fn pdf(d: &mut Dice) -> Vec<u8> {
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [4 0 R 6 0 R 8 0 R] /Count 3 >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec(),
    ];
    for page in 0..3 {
        let mut text = String::from("BT /F1 11 Tf 60 780 Td 14 TL ");
        for _ in 0..40 {
            let _ = write!(text, "({}) Tj T* ", d.line(10));
        }
        text.push_str("ET");
        let packed = miniz_oxide::deflate::compress_to_vec_zlib(text.as_bytes(), 6);
        objects.push(
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>", 5 + page * 2)
                .into_bytes(),
        );
        let mut stream = format!("<< /Filter /FlateDecode /Length {} >>\nstream\n", packed.len()).into_bytes();
        stream.extend(packed);
        stream.extend(b"\nendstream");
        objects.push(stream);
    }
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut at = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        at.push(out.len());
        out.extend(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend(o);
        out.extend(b"\nendobj\n");
    }
    let xref = out.len();
    let mut tail = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    at.iter().for_each(|a| {
        let _ = writeln!(tail, "{a:010} 00000 n ");
    });
    let _ = write!(tail, "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1);
    out.extend(tail.as_bytes());
    out
}

fn zip(parts: &[(&str, String)]) -> Vec<u8> {
    let (mut out, mut directory) = (Vec::new(), Vec::new());
    for (name, text) in parts {
        let packed = miniz_oxide::deflate::compress_to_vec(text.as_bytes(), 6);
        let at = u32::try_from(out.len()).unwrap();
        let mut head = vec![20, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        head.extend(u32::try_from(packed.len()).unwrap().to_le_bytes());
        head.extend(u32::try_from(text.len()).unwrap().to_le_bytes());
        head.extend(u16::try_from(name.len()).unwrap().to_le_bytes());
        head.extend([0, 0]);
        out.extend(b"PK\x03\x04");
        out.extend(&head);
        out.extend(name.as_bytes());
        out.extend(&packed);
        directory.extend(b"PK\x01\x02\x14\x00");
        directory.extend(&head);
        directory.extend([0; 10]);
        directory.extend(at.to_le_bytes());
        directory.extend(name.as_bytes());
    }
    let (at, size) = (u32::try_from(out.len()).unwrap(), u32::try_from(directory.len()).unwrap());
    let n = u16::try_from(parts.len()).unwrap().to_le_bytes();
    out.extend(directory);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(n);
    out.extend(n);
    out.extend(size.to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    out
}

fn word(d: &mut Dice) -> Vec<u8> {
    let mut x = String::from("<?xml version=\"1.0\"?><w:document><w:body>");
    for _ in 0..60 {
        let _ = write!(
            x,
            "<w:p><w:pPr><w:spacing w:after=\"120\"/></w:pPr><w:r><w:rPr><w:sz w:val=\"22\"/></w:rPr><w:t>{}</w:t></w:r></w:p>",
            d.line(15)
        );
    }
    x.push_str("</w:body></w:document>");
    zip(&[("word/document.xml", x)])
}

fn workbook(d: &mut Dice) -> Vec<u8> {
    let (mut words, mut cells) = (String::from("<sst>"), String::from("<worksheet><sheetData>"));
    for row in 0..200 {
        let _ = write!(words, "<si><t>{}</t></si>", d.line(2));
        let _ = write!(cells, "<row r=\"{row}\"><c t=\"s\"><v>{row}</v></c>");
        for _ in 0..4 {
            let _ = write!(cells, "<c><v>{}.{:02}</v></c>", d.roll() % 10_000, d.roll() % 100);
        }
        cells.push_str("</row>");
    }
    words.push_str("</sst>");
    cells.push_str("</sheetData></worksheet>");
    zip(&[
        ("xl/workbook.xml", "<sheets><sheet name=\"Costs\"/></sheets>".into()),
        ("xl/sharedStrings.xml", words),
        ("xl/worksheets/sheet1.xml", cells),
    ])
}

fn message(n: usize, d: &mut Dice) -> Vec<u8> {
    let (name, kind, mut data) = match n % 8 {
        0..=3 => ("report.pdf", "application/pdf", pdf(d)),
        4 | 5 => ("letter.docx", "application/octet-stream", word(d)),
        6 => ("costs.xlsx", "application/octet-stream", workbook(d)),
        _ => ("notes.txt", "text/plain", (0..60).map(|_| d.line(12) + "\n").collect::<String>().into_bytes()),
    };
    let mut raw = format!(
        "From: ana@studio.example\r\nSubject: Files {n}\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"zq8f\"\r\n\r\n--zq8f\r\nContent-Type: text/plain\r\n\r\nSee attached.\r\n\
         --zq8f\r\nContent-Type: {kind}\r\nContent-Disposition: attachment; filename=\"{name}\"\r\nContent-Transfer-Encoding: binary\r\n\r\n"
    )
    .into_bytes();
    raw.append(&mut data);
    raw.extend(b"\r\n--zq8f--\r\n");
    raw
}

#[test]
#[ignore]
fn ten_thousand_files() {
    let count: usize = std::env::var("MC_FILES").ok().and_then(|v| v.parse().ok()).unwrap_or(10_000);
    let in_folders: usize = std::env::var("MC_FOLDERS").ok().and_then(|v| v.parse().ok()).unwrap_or(10).max(1);
    let dir = std::env::temp_dir().join(format!("mc-inside-{}", std::process::id()));
    let store = Store::open_packed(dir.join("root"), dir.join("files")).unwrap();
    let account = crate::model::AccountConfig { id: "a1".into(), email: "me@studio.example".into(), ..Default::default() };
    store.save_accounts(&[account]).unwrap();
    let path = |f: usize| if f == 0 { "INBOX".to_string() } else { format!("Folder{f}") };
    let folders: Vec<Folder> = (0..in_folders)
        .map(|f| Folder {
            account: "a1".into(),
            path: path(f),
            role: if f == 0 { FolderRole::Inbox } else { FolderRole::Other },
            selectable: true,
            ..Default::default()
        })
        .collect();
    store.save_folders("a1", &folders).unwrap();
    let (mut d, mut sources, mut alone) = (Dice(0x9E37_79B9_7F4A_7C15), 0usize, [Duration::ZERO; 4]);
    let mut text = 0usize;
    for f in 0..in_folders {
        let (mut messages, mut bodies) = (Vec::new(), Vec::new());
        for n in (f..count).step_by(in_folders) {
            let raw = message(n / in_folders + f, &mut d);
            sources += raw.len();
            let t = Instant::now();
            let got = quatrelle_mime::files_text(&raw, &mut || true);
            alone[[0, 0, 0, 0, 1, 1, 2, 3][(n / in_folders + f) % 8]] += t.elapsed();
            assert_eq!(got.files.len(), 1, "{n}");
            text += got.files[0].text.len();
            let key = MessageKey { account: "a1".into(), folder: path(f), validity: 1, uid: u32::try_from(n).unwrap() + 1 };
            let size = u32::try_from(raw.len()).unwrap();
            messages.push(Summary {
                key: key.clone(),
                subject: format!("Files {n}"),
                date: NOW - n as i64,
                size,
                has_attachments: true,
                ..Default::default()
            });
            bodies.push((key, raw));
        }
        store.write_bodies(&bodies).unwrap();
        store.save_folder("a1", &path(f), &crate::store::FolderState { validity: 1, messages, ..Default::default() }).unwrap();
    }
    let mb = |b: u64| b as f64 / 1_048_576.0;
    println!("{count} files, {:.0} MB of messages, {:.1} MB of text in them", mb(sources as u64), mb(text as u64));
    println!(
        "their text alone: {:.1} s (PDF {:.1}, Word {:.1}, Excel {:.1}, text {:.1})",
        alone.iter().sum::<Duration>().as_secs_f64(),
        alone[0].as_secs_f64(),
        alone[1].as_secs_f64(),
        alone[2].as_secs_f64(),
        alone[3].as_secs_f64()
    );
    let before = store.account_size("a1");
    let window = || {
        let mut s = Session::open(Some(store.clone()), Clock::new(NOW, 0));
        s.defer_index_reading(true);
        s.prefs.search_in_files = true;
        let started = Instant::now();
        s.set_search_clock(Some(SearchClock { budget: Duration::from_millis(6), now: Box::new(move || started.elapsed()) }));
        s
    };
    let mut s = window();
    let t = Instant::now();
    s.take_files_work(FILES_AFTER_IDLE).unwrap().run();
    s.take_files_work(0);
    println!("read with its rests: {:.0} s; kept: {:.1} MB; {}", t.elapsed().as_secs_f64(), mb(s.files_kept_size().unwrap()), rss());
    println!("the data file: {:.0} MB, {:.0} MB before", mb(store.account_size("a1")), mb(before));
    let t = Instant::now();
    s.clock.now += 1_000;
    let again = s.take_files_work(FILES_AFTER_IDLE).is_some();
    println!("nothing new to read: asked again {again}, {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
    // The same, from a start: a pass over what's read already.
    let mut s = window();
    let t = Instant::now();
    s.take_files_work(FILES_AFTER_IDLE).unwrap().run();
    println!("a start's pass, all read: {:.2} s", t.elapsed().as_secs_f64());
    for on in [false, true] {
        let mut s = window();
        s.prefs.search_in_files = on;
        println!("inside the files: {on}; before a search: {}", rss());
        for q in ["bacodi", "infile:bacodi", "\"bacodi lemi\"", "4815"] {
            let (mut worst, mut all, mut calls, began) = (Duration::ZERO, Duration::ZERO, 0, Instant::now());
            let mut call = |s: &mut Session, f: &mut dyn FnMut(&mut Session)| {
                let t = Instant::now();
                f(s);
                worst = worst.max(t.elapsed());
                all += t.elapsed();
                calls += 1;
            };
            call(&mut s, &mut |s| _ = s.run_search_budgeted(q, SearchScope::All, 4096));
            while s.search_pending {
                if let Some(w) = s.take_index_work() {
                    w.run();
                }
                call(&mut s, &mut |s| _ = s.search_more(4096));
            }
            println!(
                "  {q}: {} found, {calls} calls of {:.0} ms in all, the worst {:.1} ms, {:.0} ms with the lane; {}",
                s.list.len(),
                all.as_secs_f64() * 1000.0,
                worst.as_secs_f64() * 1000.0,
                began.elapsed().as_secs_f64() * 1000.0,
                rss()
            );
        }
        if on {
            let shown: Vec<_> = s.list.iter().take(20).cloned().collect();
            let t = Instant::now();
            s.find_excerpts(&shown);
            println!("  three rows' excerpts: {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
