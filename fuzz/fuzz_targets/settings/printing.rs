// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Printing: what CUPS' programs say of the printers (a printer on the network names itself), the
//! pages typed, and a document of hostile text and pictures laid out on any page setup. No name an
//! option, a path or a command could be made of; pages within the document; a PDF within its
//! bounds. The first bytes choose the setup, the rest is the text.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_print::{Block, Cell, Columns, Doc, Image, Mark, Paper, Picked, Run, Setup, Table, cups, page_ranges, pdf_of};

fuzz_target!(|data: &[u8]| {
    let (head, rest) = data.split_at(data.len().min(12));
    let said = String::from_utf8_lossy(rest);
    // The printers and what one can do.
    let names = cups::printers(&said);
    assert!(names.len() <= 200);
    for n in names.iter().chain(&cups::default_printer(&said)) {
        assert!(cups::is_printer(n) && !n.starts_with('-') && !n.chars().any(|c| c.is_whitespace() || c.is_control()), "{n:?}");
        let args = cups::lp_arguments(&said, Some(n), u16::MAX, Some(Paper::A4), None);
        assert_eq!(args.get(3), Some(n), "the printer is one argument, after -d");
    }
    assert!(cups::abilities(&said).papers.iter().all(|p| Paper::named(p).is_some()));
    // The pages typed.
    let ranges = page_ranges(&said);
    if let Some(r) = &ranges {
        assert!(r.len() <= 200 && r.iter().all(|(a, b)| *a >= 1 && a <= b));
    }
    // A document of it.
    let byte = |i: usize| head.get(i).copied().unwrap_or(0);
    let float = |i: usize| match byte(i) {
        255 => f32::NAN,
        254 => f32::INFINITY,
        253 => -40.0,
        b => f32::from(b) * 1.5,
    };
    let (code, paper, _) = Paper::SIZES[usize::from(byte(0)) % Paper::SIZES.len()];
    assert_eq!(paper.code(), Some(code));
    let mark = |i: usize| match byte(i) % 4 {
        0 => Mark::None,
        1 => Mark::PageOf,
        2 => Mark::Page,
        _ => Mark::Text(said.chars().take(300).collect()),
    };
    let setup = Setup {
        paper: if byte(1) == 255 { Paper { width: float(2), height: float(3) } } else { paper },
        landscape: byte(1) % 2 == 1,
        margins: [float(2), float(3), float(4), float(5)],
        header: [mark(6), mark(7), Mark::None],
        footer: [Mark::None, mark(8), mark(6)],
    };
    let text: String = said.chars().take(20_000).collect();
    let line = |t: &str| vec![Run { text: t.to_string(), size: Some(float(9)), bold: byte(9) % 2 == 1, ..Default::default() }];
    let row = |t: &str| t.split('\t').take(8).map(|c| Cell { blocks: vec![Block::Text(vec![line(c)])], ..Default::default() }).collect::<Vec<_>>();
    let table = || Block::Table(Table { rows: text.lines().take(50).map(row).collect(), repeat_heading: true, width: None });
    let mut blocks = vec![table()];
    let (w, h) = (u32::from(byte(10) % 16) + 1, u32::from(byte(11) % 16) + 1);
    let dots: Vec<u8> = rest.iter().copied().chain(std::iter::repeat(7)).take((w * h * 4) as usize).collect();
    let image = Image::over_white(w, h, &dots).expect("as many dots as it says");
    blocks.push(Block::Picture { image: image.clone(), points: Some((float(4), float(5))) });
    blocks.push(Block::Sheet { image, points: Some((float(2), float(3))) });
    blocks.push(Block::Columns(Columns { columns: vec![(float(4), vec![table()]), (1.0, vec![Block::Text(vec![line(&text)])])], gap: float(5) }));
    let doc = Doc { title: text.chars().take(200).collect(), body: text, blocks, setup, rtl: byte(8) % 2 == 1, ..Default::default() };
    let whole = pdf_of(&doc, None, &Picked::default()).expect("a PDF");
    assert!(whole.pages <= 500 && whole.pdf.starts_with(b"%PDF-") && whole.pdf.ends_with(b"%%EOF\n"));
    let picked = Picked { ranges: ranges.unwrap_or_default(), copies: u16::from(byte(7)), two_sided: byte(6) % 2 == 0 };
    if let Ok(some) = pdf_of(&doc, None, &picked) {
        assert_eq!(some.pages, whole.pages);
    }
});
