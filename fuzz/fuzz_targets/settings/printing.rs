// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Printing: what CUPS' programs say of the printers (a printer on the network names itself), the
//! pages typed, and a document of hostile text and pictures laid out on any page setup, a message's
//! body among it (tables in tables, any width, any length, any colour). No name an
//! option, a path or a command could be made of; pages within the document; a PDF within its
//! bounds. The first bytes choose the setup, the rest is the text.
#![no_main]

use std::sync::Arc;

use libfuzzer_sys::fuzz_target;
use quatrelle_print::{
    Block, Cell, Columns, Doc, Drawing, Grid, GridCell, Image, Line, Mark, Over, Paper, Para, Part, Picked, Place, Run, Setup, Side, Table, Width,
    cups, page_ranges, pdf_of,
};

/// A message's body built from the bytes, each choosing what comes next; so many parts at most.
struct Body<'a> {
    bytes: std::slice::Iter<'a, u8>,
    words: std::str::SplitWhitespace<'a>,
    image: Image,
    left: usize,
}

impl Body<'_> {
    fn byte(&mut self) -> u8 {
        self.bytes.next().copied().unwrap_or(0)
    }

    fn length(&mut self) -> f32 {
        match self.byte() {
            255 => f32::NAN,
            254 => f32::INFINITY,
            253 => -70.0,
            252 => 1e30,
            b => f32::from(b) * 3.0,
        }
    }

    fn width(&mut self) -> Option<Width> {
        match self.byte() % 4 {
            0 => Some(Width::Pt(self.length())),
            1 => Some(Width::Percent(self.length())),
            _ => None,
        }
    }

    fn line(&mut self) -> Option<Line> {
        (self.byte() % 3 == 0).then(|| Line { width: self.length() / 100.0, color: [self.byte(), 0, 0] })
    }

    fn side(&mut self) -> Side {
        [Side::Start, Side::Center, Side::Right][usize::from(self.byte() % 3)]
    }

    fn para(&mut self) -> Para {
        let kind = self.byte();
        let mut runs = Vec::new();
        for _ in 0..kind % 5 {
            let look = self.byte();
            let picture = (look % 16 == 15).then(|| {
                Arc::new(Drawing {
                    image: self.image.clone(),
                    own: (self.length(), self.length()),
                    width: self.width(),
                    height: (look > 128).then(|| self.length()),
                    most: (look > 200).then(|| self.length()),
                    room: [self.length(); 4],
                    place: Place::Middle,
                })
            });
            runs.push(Run {
                text: self.words.next().unwrap_or("x y").to_string() + if look % 2 == 0 { " " } else { "" },
                size: (look % 3 == 0).then(|| self.length()),
                bold: look & 1 != 0,
                italic: look & 2 != 0,
                underline: look & 4 != 0,
                strike: look & 8 != 0,
                background: (look % 5 == 0).then_some([look; 3]),
                family: (look % 7 == 0).then(|| quatrelle_print::MONOSPACE.into()),
                picture,
                ..Default::default()
            });
        }
        Para { runs, quotes: kind / 16, mark: usize::from(kind % 40), title: kind % 11 == 0, rule: kind == 77 }
    }

    fn cell(&mut self, depth: usize) -> GridCell {
        let look = self.byte();
        let over = if look % 32 == 31 && depth < 60 {
            vec![Over {
                x: self.length(),
                y: self.length(),
                from_right: look > 99,
                from_bottom: look > 150,
                width: self.width(),
                background: Some([9; 3]),
                parts: self.parts(depth + 1),
            }]
        } else {
            Vec::new()
        };
        GridCell {
            width: self.width(),
            background: (look % 3 == 0).then_some([look; 3]),
            behind: (look == 200).then(|| self.image.clone()),
            side: Some(self.side()),
            place: [Place::Top, Place::Middle, Place::Bottom][usize::from(look % 3)],
            span: if look == 250 { usize::MAX } else { usize::from(look % 6) },
            borders: [self.line(), self.line(), self.line(), self.line()],
            radius: self.length(),
            padding: [self.length() / 20.0; 4],
            beside: [self.length() / 10.0; 2],
            nowrap: look % 9 == 0,
            heading: look % 4 == 0,
            over,
            parts: self.parts(depth + 1),
        }
    }

    fn parts(&mut self, depth: usize) -> Vec<Part> {
        let mut out = Vec::new();
        for _ in 0..self.byte() % 4 {
            if self.left == 0 {
                break;
            }
            self.left -= 1;
            if self.byte() % 3 == 0 || depth >= 60 {
                out.push(Part::Lines((0..self.byte() % 4).map(|_| self.para()).collect()));
                continue;
            }
            let (rows, columns, look) = (self.byte() % 6, self.byte() % 5, self.byte());
            out.push(Part::Table(Grid {
                rows: (0..rows).map(|_| (0..columns).map(|_| self.cell(depth)).collect()).collect(),
                width: self.width(),
                side: Some(self.side()),
                background: (look % 5 == 0).then_some([look; 3]),
                behind: (look == 99).then(|| self.image.clone()),
                borders: [self.line(); 4],
                radius: self.length(),
                spacing: (look % 2 == 0).then(|| self.length() / 20.0),
                wrap: look % 7 == 0,
                beside: [self.length(); 2],
                fit: look % 3 == 0,
                joined: look % 4 == 0,
            }));
        }
        out
    }
}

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
    let mut body = Body { bytes: rest.iter(), words: text.split_whitespace(), image: image.clone(), left: 300 };
    let parts = body.parts(0);
    blocks.push(Block::Message(parts));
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
