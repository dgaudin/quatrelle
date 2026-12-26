// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The pages as they're set up and picked: their size and margins, what's said over and under
//! them, the ones asked for, their pictures and columns, and languages written from the right.

use super::*;
use crate::layout::Op;

/// Each page laid out: its texts, with where each starts and ends across the page.
fn laid(doc: &Doc) -> Vec<Vec<(String, f32, f32)>> {
    let faces = writer::faces(None, &[]).0;
    layout::lay_out(doc, &faces, Vec::new(), None)
        .0
        .iter()
        .map(|page| {
            page.iter()
                .filter_map(|op| match op {
                    Op::Text { font, size, x, text, .. } => Some((text.clone(), *x, x + faces[*font].text_width(text, *size))),
                    _ => None,
                })
                .collect()
        })
        .collect()
}

fn boxes(pdf: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(pdf).into_owned();
    text.match_indices("/MediaBox [").map(|(i, _)| text[i + 11..].split(']').next().unwrap_or_default().to_string()).collect()
}

/// On its side, the page is as wide as the paper is tall, its text laid across all of it, within
/// the margins asked for.
#[test]
fn a_page_on_its_side_within_its_margins() {
    let setup = Setup { landscape: true, margins: [30.0, 40.0, 50.0, 100.0], ..Setup::on(Paper::A4) };
    let d = Doc { setup, ..doc(&"word ".repeat(2_000)) };
    assert!(boxes(&pdf(&d, None).unwrap()).iter().all(|b| b == "0 0 841.89 595.28"));
    let pages = laid(&d);
    let lines: Vec<&(String, f32, f32)> = pages.iter().flatten().filter(|(t, ..)| t.starts_with("word word")).collect();
    assert!(lines.len() > 20);
    assert!(lines.iter().all(|(_, from, to)| (*from - 100.0).abs() < 0.01 && *to <= 841.89 - 40.0), "between the margins");
    assert!(lines.iter().any(|(_, _, to)| *to > 700.0), "all across the page");
}

/// Over and under each page, at its left, in its middle and at its right: the page, how many there
/// are, a text of one's own; nothing where nothing is asked.
#[test]
fn what_is_said_over_and_under_each_page() {
    let mut setup = Setup::on(Paper::A4);
    setup.header = [Mark::Text("Zoe Park".into()), Mark::None, Mark::Text("2026-12-25".into())];
    setup.footer = [Mark::None, Mark::None, Mark::Page];
    let pages = laid(&Doc { setup, ..doc(&"line\n".repeat(120)) });
    assert_eq!(pages.len(), 3);
    for (i, page) in pages.iter().enumerate() {
        let find = |t: &str| page.iter().find(|(x, ..)| x == t).unwrap_or_else(|| panic!("{t} on page {}: {page:?}", i + 1));
        assert!((find("Zoe Park").1 - MARGIN).abs() < 0.01);
        assert!((find("2026-12-25").2 - (Paper::A4.width - MARGIN)).abs() < 0.01);
        assert!((find(&(i + 1).to_string()).2 - (Paper::A4.width - MARGIN)).abs() < 0.01);
        assert!(!page.iter().any(|(t, ..)| t.contains(" / ")), "how many there are wasn't asked for");
    }
    // As documents have it unless they say otherwise.
    assert!(laid(&doc("x"))[0].iter().any(|(t, ..)| t == "1 / 1"));
}

/// The pages asked for alone are written, each with the number it has in the document; copies in
/// the document each start on a sheet of their own when both sides are printed.
#[test]
fn the_pages_asked_for_are_written() {
    let d = doc(&(0..250).map(|i| format!("Line {i}")).collect::<Vec<_>>().join("\n"));
    let whole = pdf_of(&d, None, &Picked::default()).unwrap();
    assert_eq!((page_count(&whole.pdf), whole.pages), (6, 6));
    let some = pdf_of(&d, None, &Picked { ranges: vec![(2, 2), (6, 9)], ..Default::default() }).unwrap();
    assert_eq!((page_count(&some.pdf), some.pages), (2, 6));
    objects_are_where_the_xref_says(&some.pdf);
    let text = text_of(&some.pdf);
    assert!(text.contains("(2 / 6) Tj") && text.contains("(6 / 6) Tj") && !text.contains("(1 / 6) Tj"));
    assert!(!text.contains("(Line 1) Tj"), "the first page isn't there");
    let copies = pdf_of(&d, None, &Picked { ranges: vec![(1, 1)], copies: 3, two_sided: true }).unwrap();
    assert_eq!(page_count(&copies.pdf), 6, "three times the page and the blank behind it");
    assert_eq!(text_of(&copies.pdf).matches("(1 / 6) Tj").count(), 1, "the page's drawing once");
    objects_are_where_the_xref_says(&copies.pdf);
    assert!(pdf_of(&d, None, &Picked { ranges: vec![(40, 50)], ..Default::default() }).is_err(), "no such page");
}

fn picture(w: u32, h: u32, dot: [u8; 4]) -> Image {
    Image::over_white(w, h, &dot.repeat((w * h) as usize)).unwrap()
}

/// A picture in the text is made to fit the width; one that is a page fills its sheet, turned when
/// it's the other way round, nothing said over or under it.
#[test]
fn pictures_fit_their_page() {
    let (wide, page) = (picture(4000, 100, [200, 0, 0, 255]), picture(842, 595, [90, 90, 90, 255]));
    assert!(!wide.grey && page.grey);
    let d = Doc {
        blocks: vec![
            Block::Picture { image: wide.clone(), points: None },
            Block::Sheet { image: page.clone(), points: Some((841.89, 595.28)) },
            Block::Text(vec![vec![run("after")]]),
        ],
        ..doc("Pictures")
    };
    let pages = layout::lay_out(&d, &writer::faces(None, &[]).0, Vec::new(), None).0;
    assert_eq!(pages.len(), 3);
    let drawn = |n: usize| {
        pages[n].iter().find_map(|op| if let Op::Picture { x, y, w, h, turned, .. } = op { Some((*x, *y, *w, *h, *turned)) } else { None })
    };
    let (x, _, w, h, turned) = drawn(0).unwrap();
    assert!((x - MARGIN).abs() < 0.01 && (w - (Paper::A4.width - 2.0 * MARGIN)).abs() < 0.01 && !turned);
    assert!((w / h - 40.0).abs() < 0.1, "its shape kept");
    let (x, y, w, h, turned) = drawn(1).unwrap();
    assert!(turned && x.abs() < 0.1 && y.abs() < 0.1 && (w - Paper::A4.width).abs() < 0.1 && (h - Paper::A4.height).abs() < 0.1);
    assert_eq!(pages[1].len(), 1, "the sheet alone");
    assert!(laid(&d)[2].iter().any(|(t, ..)| t == "after") && laid(&d)[2].iter().any(|(t, ..)| t == "3 / 3"));
    let bytes = pdf(&d, None).unwrap();
    objects_are_where_the_xref_says(&bytes);
    let raw = String::from_utf8_lossy(&bytes).into_owned();
    assert_eq!((raw.matches("/Subtype /Image").count(), raw.matches("/DeviceGray").count()), (2, 1));
    // On several copies, it's in the document once.
    let copies = pdf_of(&d, None, &Picked { copies: 5, ..Default::default() }).unwrap().pdf;
    assert_eq!(String::from_utf8_lossy(&copies).matches("/Subtype /Image").count(), 2);
}

/// A picture's dots are what it says they are, or it's none; what's see-through is white paper.
#[test]
fn hostile_pictures_are_none() {
    assert!(Image::over_white(0, 5, &[]).is_none());
    assert!(Image::over_white(2, 2, &[0; 15]).is_none());
    assert!(Image::over_white(u32::MAX, u32::MAX, &[0; 16]).is_none());
    assert!(Image::over_white(MAX_SIDE + 1, 1, &vec![0; 4 * (MAX_SIDE as usize + 1)]).is_none());
    let clear = Image::over_white(1, 1, &[10, 20, 30, 0]).unwrap();
    assert_eq!(miniz_oxide::inflate::decompress_to_vec_zlib(&clear.packed).unwrap(), [255]);
    let half = Image::over_white(1, 1, &[0, 0, 255, 128]).unwrap();
    assert_eq!(miniz_oxide::inflate::decompress_to_vec_zlib(&half.packed).unwrap(), [127, 127, 255]);
    for points in [Some((f32::NAN, 1.0)), Some((-3.0, 0.0)), Some((1e30, 1.0)), Some((f32::INFINITY, 5.0))] {
        let blocks = vec![Block::Picture { image: clear.clone(), points }, Block::Sheet { image: clear.clone(), points }];
        let p = pdf(&Doc { blocks, ..Default::default() }, None).unwrap();
        assert!(!text_of(&p).contains("NaN") && !text_of(&p).contains("inf"), "{points:?}");
    }
}

/// Columns stand side by side, each within its share; what one has no room for is left out with
/// "…" at its foot, on one page.
#[test]
fn columns_side_by_side() {
    let lines = |name: &str, n: usize| Block::Text((0..n).map(|i| vec![run(&format!("{name}{i}"))]).collect());
    let columns = Columns { columns: vec![(1.0, vec![lines("a", 5)]), (2.0, vec![lines("b", 900)]), (1.0, vec![lines("c", 3)])], gap: 10.0 };
    let d = Doc { blocks: vec![Block::Columns(columns.clone()), Block::Text(vec![vec![run("after")]])], ..doc("x") };
    let pages = laid(&d);
    assert_eq!(pages.len(), 2, "what follows a full column is on the next page");
    let at = |t: &str| pages[0].iter().find(|(x, ..)| x == t).unwrap().1;
    let whole = Paper::A4.width - 2.0 * MARGIN - 20.0;
    assert!((at("a0") - MARGIN).abs() < 0.01);
    assert!((at("b0") - (MARGIN + whole / 4.0 + 10.0)).abs() < 0.01);
    assert!((at("c0") - (MARGIN + whole * 3.0 / 4.0 + 20.0)).abs() < 0.01);
    assert_eq!(pages[0].iter().filter(|(t, ..)| t == "…").count(), 1, "one column has more");
    // From the right in Hebrew.
    let rtl = laid(&Doc { rtl: true, blocks: vec![Block::Columns(columns)], ..Default::default() });
    let at = |t: &str| rtl[0].iter().find(|(x, ..)| x == t).unwrap().1;
    assert!(at("a0") > at("b0") && at("b0") > at("c0"));
    for odd in [vec![], vec![(f32::NAN, vec![]); 50], vec![(0.0, vec![Block::PageBreak, Block::PageBreak])]] {
        let d = Doc { blocks: vec![Block::Columns(Columns { columns: odd, gap: f32::INFINITY })], ..Default::default() };
        assert!(pdf(&d, None).is_ok());
    }
}

/// In a language written from the right, the header's labels, a list's first column and its text
/// are at the right, and Hebrew is drawn in the order it's read (it printed backwards).
#[test]
fn a_document_written_from_the_right() {
    let Some(data) = system_font() else { return };
    let faces = writer::faces(Some(Fonts { regular: &data, ..Default::default() }), &[]).0;
    let d = Doc {
        title: "סיכום פגישה".into(),
        header: vec![("מאת".into(), "Zoe Park <zoe@studio.example>".into())],
        body: "שלום לכולם\nHello all".into(),
        blocks: vec![Block::Table(Table {
            rows: vec![vec![cell("אחד"), cell("שתיים")], vec![cell("one"), cell("two")]], ..Default::default()
        })],
        rtl: true,
        ..Default::default()
    };
    let texts: Vec<(String, f32, f32)> = layout::lay_out(&d, &faces, Vec::new(), None)
        .0
        .iter()
        .flatten()
        .filter_map(|op| match op {
            Op::Text { font, size, x, text, .. } => Some((text.clone(), *x, x + faces[*font].text_width(text, *size))),
            _ => None,
        })
        .collect();
    let find = |t: &str| texts.iter().find(|(x, ..)| x == t).unwrap_or_else(|| panic!("{t}: {texts:?}"));
    let right = Paper::A4.width - MARGIN;
    assert!((find("השיגפ םוכיס").2 - right).abs() < 0.1, "the title, against the right");
    assert!((find(":תאמ").2 - right).abs() < 0.1, "the label, its colon at its left");
    let address = find("Zoe Park <zoe@studio.example>");
    assert!((address.2 - (find(":תאמ").1 - 6.0)).abs() < 0.1, "an address reads from the left, beside its label: {address:?}");
    assert!((find("םלוכל םולש").2 - right).abs() < 0.1);
    assert!((find("Hello all").1 - MARGIN).abs() < 0.1);
    assert!(find("דחא").1 > find("םייתש").2, "the first column at the right");
    assert!((find("one").2 - (right - 3.0)).abs() < 0.1, "a list's cells start at the right, whatever they're written in");
}

/// Several messages printed at once: each starts on a page of its own, the pages numbered through;
/// too many, the last page says the rest didn't fit.
#[test]
fn documents_one_after_the_other() {
    let next = vec![Doc { title: "Second".into(), body: "two".into(), ..Default::default() }, Doc { title: "Third".into(), ..Default::default() }];
    let pages = laid(&Doc { next, ..doc("one") });
    assert_eq!(pages.len(), 3);
    for (page, title) in pages.iter().zip(["Storyboard (v2) review", "Second", "Third"]) {
        assert!(page.iter().any(|(t, ..)| t == title), "{title}: {page:?}");
    }
    assert!(pages[2].iter().any(|(t, ..)| t == "3 / 3"));
    let many = Doc { next: vec![doc("x"); 5_000], cut: "(More)".into(), ..doc("one") };
    let pages = laid(&many);
    assert_eq!(pages.len(), MAX_PAGES);
    assert!(pages[MAX_PAGES - 1].iter().any(|(t, ..)| t == "(More)"));
}
