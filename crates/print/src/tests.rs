// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The print crate's tests: pages, fonts, wrapping, blocks and hostile input.

use super::*;
use crate::face::{Face, win_ansi};
use crate::layout::wrap;
use crate::setup::MARGIN;

mod pages;

fn doc(body: &str) -> Doc {
    Doc {
        title: "Storyboard (v2) review".into(),
        header: vec![("From".into(), "Zoe Park <zoe@studio.example>".into()), ("Date".into(), "Wed 14 Oct 2026 09:30".into())],
        body: body.into(),
        ..Default::default()
    }
}

fn system_font() -> Option<Vec<u8>> {
    [
        "C:\\Windows\\Fonts\\segoeui.ttf",
        "C:\\Windows\\Fonts\\arial.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
    ]
    .iter()
    .find_map(|p| std::fs::read(p).ok())
}

/// Upstream issue #291: what's drawn as nothing (a newsletter's padding of joiners and
/// marks) prints as nothing, taking no room, in Helvetica and in an embedded font: each was
/// a box or a `?`.
#[test]
fn what_shows_as_nothing_prints_as_nothing() {
    let padded = "A\u{34F}\u{200C}\u{A0}\u{200B}\u{FEFF}B\u{FE0F}";
    let mut helvetica = Face::Helvetica { bold: false };
    assert_eq!(helvetica.encode(padded), "(A\\240B)");
    assert_eq!(helvetica.text_width(padded, 10.0), helvetica.text_width("A\u{A0}B", 10.0));
    let Some(data) = system_font() else { return };
    let face = Face::parse(&data).unwrap();
    assert_eq!(face.pieces(padded), [(0, "A\u{A0}B".to_string())]);
    assert_eq!(face.text_width(padded, 10.0), face.text_width("A\u{A0}B", 10.0));
}

/// The words a text too long for the pages ends with are the document's (the window's
/// language), English when it gives none.
#[test]
fn a_text_too_long_ends_with_the_documents_words() {
    let huge = "y\n".repeat(30_000);
    let made = pdf_of(&doc(&huge), None, &Picked::default()).unwrap();
    assert!(made.cut && !pdf_of(&doc("y"), None, &Picked::default()).unwrap().cut, "and it's told");
    let english = text_of(&made.pdf);
    assert!(english.contains("(\\(The rest of the message didn't fit in this document.\\)) Tj"), "{}", english.len());
    let own = Doc { cut: "(La suite n'a pas tenu.)".into(), ..doc(&huge) };
    let said = text_of(&pdf(&own, None).unwrap());
    assert!(said.contains("(\\(La suite n'a pas tenu.\\)) Tj") && !said.contains("didn't fit"));
}

/// A fallback font is embedded and named on the pages only when a character needs it; one
/// that isn't a usable font is left out.
#[test]
fn a_fallback_is_embedded_only_for_what_needs_it() {
    let Some(data) = system_font() else { return };
    let fallbacks: [&[u8]; 2] = [b"not a font", &data];
    // The regular font can't be embedded (not a font): Helvetica, no fallback.
    let p = pdf(&doc("x"), Some(Fonts { regular: b"junk", fallbacks: &fallbacks, ..Default::default() })).unwrap();
    assert!(!text_of(&p).contains("/F3 "));
    // A regular font, and the same as its fallback: it has every character, none is used.
    let p = pdf(&doc("plain"), Some(Fonts { regular: &data, fallbacks: &fallbacks, ..Default::default() })).unwrap();
    assert!(!text_of(&p).contains("/F3 ") && !String::from_utf8_lossy(&p).contains("/F3 "));
    objects_are_where_the_xref_says(&p);
}

/// Every object starts exactly where the cross-reference table says (on the bytes: the
/// streams are binary).
fn objects_are_where_the_xref_says(pdf: &[u8]) {
    let find_last = |needle: &[u8]| pdf.windows(needle.len()).rposition(|w| w == needle);
    let sx = find_last(b"startxref\n").unwrap() + 10;
    let tail = String::from_utf8_lossy(&pdf[sx..]);
    let start: usize = tail.lines().next().unwrap().trim().parse().unwrap();
    assert!(pdf[start..].starts_with(b"xref"));
    let table = String::from_utf8_lossy(&pdf[start..sx]).to_string();
    let mut n = 0;
    for (i, line) in table.lines().skip(3).take_while(|l| l.ends_with(" n ")).enumerate() {
        let off: usize = line[..10].parse().unwrap();
        assert!(pdf[off..].starts_with(format!("{} 0 obj", i + 1).as_bytes()), "object {} at {off}", i + 1);
        n += 1;
    }
    assert!(n >= 4);
}

#[test]
fn helvetica_pages() {
    let long = (0..400).map(|i| format!("Line {i}: the quick brown fox jumps over the lazy dog (café, “quotes”)")).collect::<Vec<_>>().join("\n");
    let p = pdf(&doc(&long), None).unwrap();
    assert!(p.starts_with(b"%PDF-1.7"));
    assert!(p.ends_with(b"%%EOF\n"));
    let text = String::from_utf8_lossy(&p);
    assert!(text.contains("/BaseFont /Helvetica"));
    let count: usize = text.split("/Count ").nth(1).and_then(|r| r.split_whitespace().next()).and_then(|n| n.parse().ok()).unwrap();
    assert!(count >= 8, "{count} pages");
    assert!(text.contains("/Title (Storyboard \\(v2\\) review)"));
    objects_are_where_the_xref_says(&p);
}

#[test]
fn wrapping() {
    let f = Face::Helvetica { bold: false };
    let lines = wrap(&f, "a b c", 11.0, 1000.0);
    assert_eq!(lines, vec!["a b c".to_string()]);
    let lines = wrap(&f, &"word ".repeat(100), 11.0, 200.0);
    assert!(lines.len() > 5 && lines.iter().all(|l| f.text_width(l, 11.0) <= 200.0));
    let lines = wrap(&f, &"x".repeat(500), 11.0, 100.0);
    assert!(lines.len() > 5 && lines.iter().all(|l| f.text_width(l, 11.0) <= 100.0), "long words are cut");
    assert_eq!(wrap(&f, "> quoted\n\n  indented", 11.0, 400.0), vec!["> quoted".to_string(), String::new(), "  indented".to_string()]);
    assert_eq!(win_ansi('é'), 0xE9);
    assert_eq!(win_ansi('€'), 0x80);
    assert_eq!(win_ansi('漢'), b'?');
}

#[test]
fn empty_and_hostile_input() {
    let p = pdf(&Doc::default(), None).unwrap();
    objects_are_where_the_xref_says(&p);
    // Not a font: falls back to Helvetica rather than failing.
    let p = pdf(&doc("x"), Some(Fonts { regular: b"not a font", ..Default::default() })).unwrap();
    assert!(String::from_utf8_lossy(&p).contains("/Helvetica"));
    let huge = "y\n".repeat(200_000);
    let p = pdf(&doc(&huge), None).unwrap();
    assert!(String::from_utf8_lossy(&p).contains(&format!("/Count {MAX_PAGES}")));
}

#[test]
fn embeds_a_system_font_when_there_is_one() {
    let Some(data) = system_font() else { return };
    let p = pdf(&doc("Hello café — ünïcödé"), Some(Fonts { regular: &data, ..Default::default() })).unwrap();
    let text = String::from_utf8_lossy(&p);
    assert!(text.contains("/Subtype /CIDFontType2") && text.contains("/FontFile2") && text.contains("/ToUnicode"));
    assert!(p.len() < data.len(), "the font file is compressed");
    objects_are_where_the_xref_says(&p);
}

/// A desktop's font with PostScript outlines (Red Hat's, GNOME's) is embedded too, by its outlines
/// alone; without a bold one, the regular stands in for it, drawn thicker, and is there once.
/// Everything was in Helvetica, its other letters printed as `?`.
#[test]
fn a_font_with_postscript_outlines_is_embedded() {
    let there = ["/usr/share/fonts/redhat/RedHatText-Regular.otf", "/usr/share/fonts/opentype/cantarell/Cantarell-Regular.otf"];
    let Some(data) = there.iter().find_map(|p| std::fs::read(p).ok()) else { return };
    assert!(embeds(&data) && !embeds(b"OTTO not a font") && !embeds(b"ttcf"));
    let p = pdf(&doc("Hello café — ünïcödé"), Some(Fonts { regular: &data, ..Default::default() })).unwrap();
    let text = String::from_utf8_lossy(&p);
    assert!(
        text.contains("/Subtype /CIDFontType0C")
            && text.contains("/Subtype /CIDFontType0 ")
            && text.contains("/FontFile3")
            && !text.contains("/Helvetica")
    );
    assert_eq!(text.matches("/Length1 ").count(), 1, "one file for the regular and the bold");
    assert!(text_of(&p).contains(" 2 Tr "), "the title is thicker");
    objects_are_where_the_xref_says(&p);
}

/// How many pages a PDF says it has.
fn page_count(pdf: &[u8]) -> usize {
    let text = String::from_utf8_lossy(pdf);
    text.split("/Count ").nth(1).and_then(|r| r.split_whitespace().next()).and_then(|n| n.parse().ok()).unwrap_or(0)
}

fn run(text: &str) -> Run {
    Run { text: text.into(), ..Default::default() }
}

fn cell(text: &str) -> Cell {
    Cell { blocks: vec![Block::Text(vec![vec![run(text)]])], ..Default::default() }
}

/// A list of many rows goes on over pages, its headings said again at the top of each, every
/// row whole on one page.
#[test]
fn a_long_list_goes_on_over_pages_under_its_headings() {
    let mut rows = vec![vec![cell("Name"), cell("Email")]];
    rows.extend((0..300).map(|i| vec![cell(&format!("Person {i}")), cell(&format!("p{i}@studio.example"))]));
    let doc = Doc {
        title: "Contacts".into(),
        blocks: vec![Block::Table(Table { rows, repeat_heading: true, ..Default::default() })],
        ..Default::default()
    };
    let p = pdf(&doc, None).unwrap();
    let n = page_count(&p);
    assert!((4..20).contains(&n), "{n} pages");
    let text = text_of(&p);
    assert_eq!(text.matches("(Name) Tj").count(), n, "the headings on each page");
    assert!(text.contains("(Person 0) Tj") && text.contains("(p299@studio.example) Tj"));
    // Each page's rows are under its headings, none below the bottom margin.
    let laid = layout::lay_out(&doc, &writer::faces(None, &[]).0, Vec::new(), None).0;
    for page in &laid {
        for op in page {
            if let layout::Op::Text { y, size, .. } = op
                && *size > 8.5
            {
                assert!(*y >= MARGIN, "{y}");
            }
        }
    }
}

/// A box of a fixed height keeps what fits, the last line saying how many were left out (those
/// given and those it was told of); a cell's lines kept on one line are cut, not wrapped.
#[test]
fn a_box_says_how_many_it_left_out() {
    let lines: Vec<Vec<Run>> = (0..30).map(|i| vec![run(&format!("Event number {i} with a rather long title"))]).collect();
    let boxed =
        Cell { blocks: vec![Block::Text(lines)], height: Some(60.0), nowrap: true, more: "+{n} more".into(), hidden: 5, ..Default::default() };
    let doc = Doc {
        blocks: vec![Block::Table(Table { rows: vec![vec![boxed]], width: Some(Width::Pt(120.0)), ..Default::default() })],
        ..Default::default()
    };
    let laid = layout::lay_out(&doc, &writer::faces(None, &[]).0, Vec::new(), None).0;
    let texts: Vec<&str> =
        laid.iter().flatten().filter_map(|op| if let layout::Op::Text { text, .. } = op { Some(text.as_str()) } else { None }).collect();
    let events = texts.iter().filter(|t| t.starts_with("Event")).count();
    // 60 points less 6 of padding, lines 12.35 high: four, the last of them saying the rest.
    assert_eq!(events, 3, "{texts:?}");
    assert!(texts.contains(&"+32 more"), "27 not laid out, the one replaced and 5 more: {texts:?}");
    assert!(texts.iter().filter(|t| t.starts_with("Event")).all(|t| !t.contains("rather long title")), "cut at the width: {texts:?}");
}

/// A line kept on one line (a month's day's box) is cut at whole words with "…", after the
/// runs before it (the event's time): never in the middle of a word as "Team stan".
#[test]
fn a_line_kept_on_one_line_is_cut_at_whole_words() {
    let faces = writer::faces(None, &[]).0;
    let line = vec![Run { color: Some([128, 128, 128]), ..run("09:30 ") }, run("Team stand-up meeting")];
    let width = 70.0;
    let laid = blocks::wrap_runs(&faces, &[line], width, true);
    let text: String = laid.iter().flat_map(|l| l.pieces.iter().map(|p| p.text.as_str())).collect();
    assert_eq!(text, "09:30 Team…", "the time kept, the title at whole words");
    assert!(laid.iter().all(|l| l.pieces.iter().map(|p| p.width).sum::<f32>() <= width + 0.01), "within the box: {laid:?}");
    // What fits is left as it is.
    let short = blocks::wrap_runs(&faces, &[vec![run("09:30 "), run("Team")]], 200.0, true);
    let text: String = short.iter().flat_map(|l| l.pieces.iter().map(|p| p.text.as_str())).collect();
    assert_eq!(text, "09:30 Team");
}

/// A line is never cut inside a character's cluster: an accent typed after its letter, an
/// emoji with its skin tone, a family joined by ZWJ stay whole.
#[test]
fn a_line_is_cut_between_clusters_only() {
    assert_eq!(layout::clusters("e\u{301}a"), ["e\u{301}", "a"]);
    assert_eq!(layout::clusters("\u{1F44B}\u{1F3FD}!"), ["\u{1F44B}\u{1F3FD}", "!"]);
    assert_eq!(layout::clusters("\u{1F468}\u{200D}\u{1F469}x"), ["\u{1F468}\u{200D}\u{1F469}", "x"]);
    assert_eq!(layout::clusters("\u{915}\u{93F}"), ["\u{915}\u{93F}"], "a Hindi vowel sign with its consonant");
    assert!(layout::clusters("").is_empty());
    let f = Face::Helvetica { bold: false };
    let word = "e\u{301}".repeat(200);
    for line in wrap(&f, &word, 11.0, 50.0) {
        assert!(!line.starts_with('\u{301}'), "{line:?}");
    }
    let faces = writer::faces(None, &[]).0;
    for line in blocks::wrap_runs(&faces, &[vec![run(&word)]], 50.0, false) {
        for p in &line.pieces {
            assert!(!p.text.starts_with('\u{301}'), "{:?}", p.text);
        }
    }
}

/// Hostile blocks: no rows, empty rows, a span past the columns, sizes and widths that aren't
/// numbers, a row taller than a page, a text of many lines: a PDF, its pages bounded.
#[test]
fn hostile_blocks_still_make_a_pdf() {
    let tall = Cell { blocks: vec![Block::Text((0..500).map(|i| vec![run(&format!("line {i}"))]).collect())], ..Default::default() };
    let odd = Cell {
        blocks: vec![Block::Text(vec![vec![Run { text: "x".into(), size: Some(f32::NAN), ..Default::default() }]])],
        width: Some(Width::Percent(f32::INFINITY)),
        padding: Some([f32::NAN, -5.0, 1e9, 0.0]),
        span: usize::MAX,
        height: Some(f32::NEG_INFINITY),
        ..Default::default()
    };
    let blocks = vec![
        Block::Table(Table::default()),
        Block::Table(Table { rows: vec![vec![], vec![odd], vec![tall]], width: Some(Width::Pt(-3.0)), ..Default::default() }),
        Block::PageBreak,
        Block::PageBreak,
        Block::Text(vec![vec![run(&"word ".repeat(200_000))]]),
    ];
    let p = pdf(&Doc { blocks, ..Default::default() }, None).unwrap();
    assert!(p.ends_with(b"%%EOF\n"));
    assert!(page_count(&p) <= MAX_PAGES);
    objects_are_where_the_xref_says(&p);
}

/// A run struck through gets a line through its letters; one in colour is drawn in it.
#[test]
fn runs_keep_their_style() {
    let line = vec![
        Run { text: "Done ".into(), strike: true, ..Default::default() },
        Run { text: "late".into(), bold: true, color: Some([200, 0, 0]), ..Default::default() },
    ];
    let doc = Doc { blocks: vec![Block::Text(vec![line])], ..Default::default() };
    let text = text_of(&pdf(&doc, None).unwrap());
    assert!(text.contains("(Done) Tj"), "{text}");
    assert!(text.contains("0.784 0.000 0.000 rg") && text.contains("/F2 9.5 Tf (late) Tj"), "{text}");
    assert!(text.lines().any(|l| l.ends_with(" l S") && l.starts_with("0.000 0.000 0.000 RG")), "the strike: {text}");
}

/// A text cut to a number of characters keeps whole clusters, and whole characters.
#[test]
fn a_text_is_cut_between_clusters() {
    assert_eq!(cut("abc", 2), "ab");
    assert_eq!(cut("ae\u{301}", 2), "a", "the accent goes with its letter");
    assert_eq!(cut("ae\u{301}", 3), "ae\u{301}");
    assert_eq!(cut("日本語", 2), "日本");
    assert_eq!(cut("", 5), "");
    assert_eq!(cut("abc", 0), "");
    let long = "x".repeat(1_000_000);
    assert_eq!(cut(&long, 300).len(), 300);
}

/// A box whose lines wrap counts what it leaves out by its lines as given, not as wrapped: an
/// event whose title takes two lines is one (counted by its lines, this box said `+45 more`).
#[test]
fn a_wrapped_box_counts_its_items() {
    let item = |t: &str| vec![run(t)];
    let lines: Vec<Vec<Run>> = (0..12).map(|i| item(&format!("Event {i} with a title long enough to wrap twice in a narrow box"))).collect();
    let boxed = Cell {
        blocks: vec![Block::Text(lines)],
        width: Some(Width::Pt(80.0)),
        height: Some(60.0),
        more: "+{n} more".into(),
        hidden: 3,
        ..Default::default()
    };
    let doc = Doc { title: "Box".into(), blocks: vec![Block::Table(Table { rows: vec![vec![boxed]], ..Default::default() })], ..Default::default() };
    let text = text_of(&pdf(&doc, None).unwrap());
    let said: Vec<&str> = text.lines().filter(|l| l.contains(" more)")).collect();
    assert_eq!(said.len(), 1, "{text}");
    let n: usize = said[0].split("(+").nth(1).and_then(|r| r.split(' ').next()).and_then(|n| n.parse().ok()).unwrap();
    // Each event shown or counted, the one cut by the box counted too (once).
    let started = text.matches("(Event ").count();
    assert!(n == 12 + 3 - started || n == 12 + 3 - started + 1, "{started} started, {n} counted\n{text}");
}

/// Pages were A4 whatever the paper: a PDF printed on Letter in the US was scaled down. The
/// document's paper is its pages' size, its lines laid across it and down from its top.
#[test]
fn pages_are_the_papers_size() {
    for paper in [Paper::A4, Paper::LETTER, Paper::LEGAL] {
        let bytes = pdf(&Doc { setup: Setup::on(paper), ..doc("Hello") }, None).unwrap();
        let raw = String::from_utf8_lossy(&bytes).into_owned();
        assert!(raw.contains(&format!("/MediaBox [0 0 {:.2} {:.2}]", paper.width, paper.height)), "{paper:?}");
        let text = text_of(&bytes);
        // The rule under the header goes to the right margin; the title starts at the top's.
        let right = format!(" {:.2} ", paper.width - MARGIN);
        let rule = text.lines().find(|l| l.ends_with(" l S")).unwrap_or_default();
        assert!(rule.contains(&right), "{paper:?}: {rule}");
        let title = text.lines().find(|l| l.contains("(Storyboard")).unwrap_or_default();
        let y: f32 = title.split(" Tm").next().and_then(|t| t.split(' ').next_back()).and_then(|y| y.parse().ok()).unwrap_or(0.0);
        assert!(y < paper.height - MARGIN && y > paper.height - MARGIN - 30.0, "{paper:?}: {title}");
    }
    // A size no paper has is A4.
    let odd = String::from_utf8_lossy(&pdf(&Doc { setup: Setup::on(Paper { width: -1.0, height: 1e9 }), ..doc("x") }, None).unwrap()).into_owned();
    assert!(odd.contains("/MediaBox [0 0 595.28 841.89]"));
}
