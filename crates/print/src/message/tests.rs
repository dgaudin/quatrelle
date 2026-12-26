// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message laid out on paper: its words, its lists, its tables, where its pages end, and what a
//! hostile one is held to.

use super::*;
use crate::layout::{Op, lay_out};
use crate::{Block, Doc, Paper, writer};

fn run(text: &str) -> Run {
    Run { text: text.into(), size: Some(11.0), ..Default::default() }
}

fn para(text: &str) -> Para {
    Para { runs: vec![run(text)], ..Default::default() }
}

fn lines(text: &str) -> Vec<Part> {
    vec![Part::Lines(text.lines().map(para).collect())]
}

fn cell(text: &str) -> GridCell {
    GridCell { parts: lines(text), padding: [2.0; 4], ..Default::default() }
}

fn ink() -> Option<Line> {
    Some(Line { width: 1.0, color: [10, 20, 30] })
}

fn bordered(text: &str) -> GridCell {
    GridCell { borders: [ink(); 4], ..cell(text) }
}

fn table(rows: Vec<Vec<GridCell>>) -> Grid {
    Grid { rows, spacing: Some(0.0), ..Default::default() }
}

fn laid(parts: Vec<Part>) -> (Vec<Vec<Op>>, bool) {
    let doc = Doc { blocks: vec![Block::Message(parts)], ..Default::default() };
    let (faces, _, families) = writer::faces(None, &[]);
    let (pages, told) = lay_out(&doc, &faces, families, None);
    (pages, told.cut)
}

/// A page's words, each piece with where it is: its left, its baseline.
fn words(page: &[Op]) -> Vec<(String, f32, f32)> {
    page.iter()
        .filter_map(|o| match o {
            Op::Text { text, x, y, .. } => Some((text.trim().to_string(), *x, *y)),
            _ => None,
        })
        .filter(|(t, ..)| !t.is_empty())
        .collect()
}

fn at(page: &[Op], text: &str) -> (f32, f32) {
    words(page).into_iter().find(|(t, ..)| t.starts_with(text)).map(|(_, x, y)| (x, y)).unwrap_or_else(|| panic!("no {text}: {:?}", words(page)))
}

fn has(page: &[Op], text: &str) -> bool {
    words(page).iter().any(|(t, ..)| t.contains(text))
}

fn right() -> f32 {
    let p = Paper::A4;
    p.width - at(&laid(lines("Left")).0[0], "Left").0
}

#[test]
fn words_keep_their_looks() {
    let runs = vec![
        Run { italic: true, underline: true, ..run("slanted ") },
        Run { bold: true, background: Some([255, 255, 0]), color: Some([200, 0, 0]), ..run("marked ") },
        Run { family: Some(crate::MONOSPACE.into()), strike: true, ..run("code") },
    ];
    let (pages, _) = laid(vec![Part::Lines(vec![Para { runs, ..Default::default() }])]);
    let page = &pages[0];
    let font_of = |t: &str| page.iter().find_map(|o| matches!(o, Op::Text { text, .. } if text.contains(t)).then(|| o.clone()));
    assert!(matches!(font_of("slanted"), Some(Op::Text { font: 0, italic: true, .. })));
    assert!(matches!(font_of("marked"), Some(Op::Text { font: 1, italic: false, color: Some([200, 0, 0]), .. })));
    assert!(matches!(font_of("code"), Some(Op::Text { font: 2, .. })));
    let fill = page.iter().position(|o| matches!(o, Op::Fill { color: [255, 255, 0], .. })).unwrap();
    let mark = page.iter().position(|o| matches!(o, Op::Text { text, .. } if text.contains("marked"))).unwrap();
    assert!(fill < mark, "the colour is behind the words");
    // (The one under the document's heading aside.)
    let lines: Vec<&Op> = page.iter().filter(|o| matches!(o, Op::Line { y1, .. } if *y1 < 745.0)).collect();
    assert_eq!(lines.len(), 2, "one under, one through: {lines:?}");
}

#[test]
fn a_lists_lines_hang_after_their_mark_and_a_quote_has_its_line() {
    let long = "word ".repeat(60);
    let list = Para { mark: 2, ..para(&format!("• {long}")) };
    let quote = Para { quotes: 2, ..para(&long) };
    let (pages, _) = laid(vec![Part::Lines(vec![list, quote])]);
    let page = &pages[0];
    let bullet = at(page, "•");
    let xs: Vec<(f32, f32)> = words(page).into_iter().filter(|(t, ..)| t.starts_with("word")).map(|(_, x, y)| (x, y)).collect();
    let after: Vec<f32> = xs.iter().filter(|(_, y)| *y < bullet.1 - 1.0).map(|(x, _)| *x).collect();
    assert!(after[0] > bullet.0 + 3.0, "{bullet:?} {after:?}");
    let bars = page.iter().filter(|o| matches!(o, Op::Line { x1, x2, .. } if x1 == x2)).count()
        + page.iter().filter(|o| matches!(o, Op::Fill { w, h, .. } if w < h)).count();
    assert!(bars >= 2, "a line for each quote: {bars}");
}

#[test]
fn a_line_read_from_the_right_starts_there() {
    let (pages, _) = laid(lines("שלום לכולם\nHello"));
    let page = &pages[0];
    let hebrew = words(page).into_iter().find(|(t, ..)| t.contains('?') || t.chars().any(|c| c > '\u{590}'));
    assert!(hebrew.is_some_and(|(_, x, _)| x > 300.0) && at(page, "Hello").0 < 100.0);
}

#[test]
fn columns_share_the_width_as_a_browser_shares_it() {
    let set = |w, text: &str| GridCell { width: Some(w), padding: [0.0; 4], ..cell(text) };
    // A quarter and the rest; a set one, and one that takes what's left.
    let g = Grid { width: Some(Width::Percent(100.0)), ..table(vec![vec![set(Width::Percent(25.0), "A"), set(Width::Percent(75.0), "B")]]) };
    let (pages, _) = laid(vec![Part::Table(g)]);
    let (a, b) = (at(&pages[0], "A").0, at(&pages[0], "B").0);
    let whole = right() - a;
    assert!(((b - a) / whole - 0.25).abs() < 0.01, "{a} {b} {whole}");
    let g = Grid { width: Some(Width::Percent(100.0)), ..table(vec![vec![set(Width::Pt(120.0), "A"), GridCell { padding: [0.0; 4], ..cell("B") }]]) };
    let (pages, _) = laid(vec![Part::Table(g)]);
    assert!((at(&pages[0], "B").0 - at(&pages[0], "A").0 - 120.0).abs() < 0.5);
}

/// A line between two rows isn't half under the next one's colour, and an amount keeps its line.
#[test]
fn lines_are_over_colours_and_narrow_columns_keep_their_line() {
    let g = Grid {
        width: Some(Width::Percent(100.0)),
        ..table(vec![
            vec![bordered(&"long words ".repeat(30)), bordered("6,405.00 USD")],
            vec![GridCell { background: Some([1, 2, 3]), ..bordered("a") }, bordered("b")],
        ])
    };
    let (pages, _) = laid(vec![Part::Table(g)]);
    assert!(has(&pages[0], "6,405.00 USD"), "{:?}", words(&pages[0]));
    let fill = pages[0].iter().rposition(|o| matches!(o, Op::Fill { .. })).unwrap();
    let line = pages[0].iter().position(|o| matches!(o, Op::Line { y1, .. } if *y1 < 745.0)).unwrap();
    assert!(fill < line);
}

/// A cell across two columns, and one beside two rows: the others stay in their columns.
#[test]
fn merged_cells_keep_the_columns_in_line() {
    let beside = GridCell {
        span: 2,
        parts: vec![Part::Table(Grid {
            joined: true,
            ..table(vec![vec![bordered("one"), bordered("two")], vec![bordered("three"), bordered("four")]])
        })],
        ..Default::default()
    };
    let g = table(vec![
        vec![bordered("a"), bordered("bbbbbbbbbbbb"), bordered("c")],
        vec![GridCell { span: 2, ..bordered("wide") }, bordered("end")],
        vec![bordered("tall\ntall\ntall\ntall\ntall\ntall"), beside],
    ]);
    let (pages, _) = laid(vec![Part::Table(g)]);
    let p = &pages[0];
    let x = |t: &str| at(p, t).0;
    assert!((x("wide") - x("a")).abs() < 0.1 && (x("end") - x("c")).abs() < 0.1);
    assert!((x("one") - x("bbb")).abs() < 0.1 && (x("two") - x("c")).abs() < 0.1 && (x("four") - x("two")).abs() < 0.1);
    // The rows beside reach the foot of the tall cell: as low a line under each.
    let low = |from: f32| {
        p.iter()
            .filter_map(|o| match o {
                Op::Line { x1, x2, y1, y2, .. } if y1 == y2 && *x1 <= from && *x2 >= from => Some(*y1),
                _ => None,
            })
            .fold(f32::INFINITY, f32::min)
    };
    assert!((low(x("tall") + 1.0) - low(x("four") + 1.0)).abs() < 0.1);
}

#[test]
fn a_tables_headings_come_back_on_each_page_and_no_row_is_cut() {
    let head = |t: &str| GridCell { heading: true, background: Some([1, 2, 3]), ..bordered(t) };
    let mut rows = vec![vec![head("Item"), head("Price")]];
    rows.extend((0..120).map(|i| vec![bordered(&format!("first {i}.\nsecond {i}.")), bordered("9")]));
    let (pages, cut) = laid(vec![Part::Table(table(rows.clone()))]);
    assert!(pages.len() > 2 && !cut);
    for (n, p) in pages.iter().enumerate() {
        assert_eq!(words(p).iter().filter(|(t, ..)| t == "Item").count(), 1, "page {n}");
        assert!(p.iter().any(|o| matches!(o, Op::Fill { color: [1, 2, 3], .. })), "with their colour");
        assert!(at(p, "Item").1 > at(p, "first").1);
    }
    // Wherever on the page it starts.
    for above in 0..4 {
        let (pages, _) = laid(vec![Part::Lines(vec![para("above."); above]), Part::Table(table(rows.clone()))]);
        for i in 0..120 {
            let on: Vec<usize> = pages.iter().enumerate().filter(|(_, p)| has(p, &format!("first {i}."))).map(|(n, _)| n).collect();
            assert_eq!(on.len(), 1);
            assert!(has(&pages[on[0]], &format!("second {i}.")), "row {i} is on one page");
        }
    }
}

/// A row taller than a page is cut between two lines, none lost, none said twice.
#[test]
fn a_row_taller_than_a_page_is_cut_between_its_lines() {
    let tall: String = (0..150).map(|i| format!("line {i}.\n")).collect();
    let (pages, cut) = laid(vec![Part::Table(table(vec![vec![bordered(&tall), bordered("beside")]]))]);
    assert!(!cut && pages.len() >= 3);
    for i in 0..150 {
        assert_eq!(pages.iter().filter(|p| has(p, &format!("line {i}."))).count(), 1, "line {i}");
    }
    let (low, high) = (Paper::A4.height, 0.0f32);
    for p in &pages {
        let (l, h) = words(p).iter().filter(|(t, ..)| t.contains('.')).fold((low, high), |(l, h), (_, _, y)| (l.min(*y), h.max(*y)));
        assert!(l > 30.0 && h < Paper::A4.height - 30.0);
        let sides = p.iter().filter(|o| matches!(o, Op::Line { x1, x2, .. } if x1 == x2)).count();
        assert!(sides >= 2, "its sides go down each page");
    }
}

#[test]
fn a_title_goes_with_what_its_over() {
    for before in 40..60 {
        let mut all: Vec<Para> = (0..before).map(|i| para(&format!("text {i}."))).collect();
        all.push(Para { title: true, ..para("The title") });
        all.extend((0..6).map(|_| para("under it")));
        let (pages, _) = laid(vec![Part::Lines(all)]);
        let on = pages.iter().find(|p| has(p, "The title")).unwrap();
        assert!(has(on, "under it"), "{before}");
    }
}

/// Too wide for the paper: smaller, and what's still too wide is cut, never past the edge.
#[test]
fn a_table_too_wide_is_made_smaller() {
    let row = |n: usize| (0..n).map(|i| bordered(&format!("column{i}"))).collect::<Vec<_>>();
    let end = right();
    for n in [3, 14, 60] {
        let (pages, _) = laid(vec![Part::Table(table(vec![row(n)]))]);
        for o in &pages[0] {
            if let Op::Line { x1, x2, .. } = o {
                assert!(x1.max(*x2) <= end + 0.6, "{n}: {x1} {x2} {end}");
            }
        }
        let size =
            pages[0].iter().find_map(|o| if let Op::Text { size, text, .. } = o { text.starts_with('c').then_some(*size) } else { None }).unwrap();
        assert!(if n == 3 { size == 11.0 } else { (11.0 * SMALLEST - 0.01..11.0).contains(&size) }, "{n}: {size}");
    }
}

fn picture(w: u32, h: u32) -> Image {
    Image::over_white(w, h, &vec![9; (w * h * 4) as usize]).unwrap()
}

fn drawing(own: (f32, f32), width: Option<Width>) -> Para {
    let d = Drawing { image: picture(4, 2), own, width, height: None, most: None, room: [0.0; 4], place: Place::Bottom };
    Para { runs: vec![Run { picture: Some(Arc::new(d)), ..Default::default() }], ..Default::default() }
}

#[test]
fn a_picture_keeps_its_shape_and_stays_on_the_page() {
    let sizes = |p: Para| -> Vec<(f32, f32)> {
        laid(vec![Part::Lines(vec![p])])
            .0
            .iter()
            .flatten()
            .filter_map(|o| if let Op::Picture { w, h, .. } = o { Some((*w, *h)) } else { None })
            .collect()
    };
    assert_eq!(sizes(drawing((80.0, 40.0), None)), [(80.0, 40.0)]);
    assert_eq!(sizes(drawing((80.0, 40.0), Some(Width::Pt(20.0)))), [(20.0, 10.0)]);
    let wide = sizes(drawing((8000.0, 4000.0), None));
    assert!(wide[0].0 < 600.0 && (wide[0].0 / wide[0].1 - 2.0).abs() < 0.01, "{wide:?}");
    // As tall as ten pages: on one.
    let tall = sizes(drawing((100.0, 8000.0), None));
    assert!(tall.len() == 1 && tall[0].1 < Paper::A4.height, "{tall:?}");
    for bad in [(f32::NAN, 4.0), (0.0, 0.0), (f32::INFINITY, -3.0)] {
        for (w, h) in sizes(drawing(bad, Some(Width::Pt(f32::NAN)))) {
            assert!(w.is_finite() && h.is_finite() && h < Paper::A4.height);
        }
    }
}

/// Numbers that aren't lengths, spans past any table: laid out all the same.
#[test]
fn lengths_that_make_no_sense_are_held() {
    for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -50.0, 1e30] {
        let line = Some(Line { width: v, color: [0; 3] });
        let c = GridCell {
            padding: [v; 4],
            beside: [v; 2],
            radius: v,
            span: usize::MAX,
            borders: [line; 4],
            width: Some(Width::Percent(v)),
            over: vec![Over { x: v, y: v, width: Some(Width::Pt(v)), parts: lines("over"), from_bottom: true, ..Default::default() }],
            ..cell("held")
        };
        let g = Grid {
            width: Some(Width::Pt(v)),
            spacing: Some(v),
            beside: [v; 2],
            radius: v,
            borders: [line; 4],
            wrap: v > 0.0,
            ..table(vec![vec![c.clone(), c]])
        };
        let (pages, _) =
            laid(vec![Part::Table(g), Part::Lines(vec![Para { runs: vec![Run { size: Some(v), ..run("after") }], ..Default::default() }])]);
        for o in pages.iter().flatten() {
            if let Op::Text { x, y, size, .. } = o {
                assert!(x.is_finite() && y.is_finite() && size.is_finite(), "{v}: {o:?}");
            }
        }
    }
}

/// Tables in tables without end, rows beside cells nested in each other (each laid out twice),
/// a hundred thousand cells: done, and soon.
#[test]
fn hostile_tables_end() {
    let began = std::time::Instant::now();
    let mut nested = lines("deep");
    for _ in 0..1_500 {
        nested = vec![Part::Table(table(vec![vec![GridCell { parts: nested, ..Default::default() }]]))];
    }
    let (pages, _) = laid(nested);
    assert!(!pages.is_empty());
    let mut twice = lines("x");
    for _ in 0..38 {
        let inner = Grid { joined: true, ..table(vec![vec![GridCell { parts: twice, ..Default::default() }]]) };
        let tall = cell("a\nb\nc");
        twice = vec![Part::Table(table(vec![vec![tall, GridCell { parts: vec![Part::Table(inner)], ..Default::default() }]]))];
    }
    laid(twice);
    let cells = (0..10_000).map(|_| (0..10).map(|_| cell("cell")).collect()).collect();
    laid(vec![Part::Table(table(cells))]);
    let empty = (0..300_000).map(|_| vec![GridCell::default()]).collect();
    // (Rows that hold nothing take no room on the pages: they're counted.)
    assert!(laid(vec![Part::Table(table(empty))]).1, "too many rows");
    assert!(began.elapsed().as_secs() < 40, "{:?}", began.elapsed());
}

/// Set to stop, it's given up at once.
#[test]
fn it_stops_when_told() {
    let doc = Doc { blocks: vec![Block::Message(lines(&"line\n".repeat(50_000)))], ..Default::default() };
    let stop = Arc::new(AtomicBool::new(true));
    let picked = crate::Picked::default();
    let (faces, _, families) = writer::faces(None, &[]);
    let (pages, _) = lay_out(&doc, &faces, families, Some(stop.clone()));
    assert!(!pages.iter().any(|p| has(p, "line")), "nothing more is laid out");
    assert!(crate::pdf_unless(&doc, None, &picked, Some(stop.clone())).is_err());
    stop.store(false, Ordering::Relaxed);
    assert!(crate::pdf_unless(&doc, None, &picked, Some(stop)).is_ok_and(|m| m.cut));
}

/// As `mime` reads `<td rowspan=2>` in the one before, `deep` times, `words` at the bottom.
fn spanned(deep: usize, words: Vec<Part>) -> Vec<Part> {
    (0..deep).fold(words, |inside, _| {
        let mut own = inside;
        own.extend(lines("x\nx\nx\nx"));
        let beside = Grid { joined: true, ..table(vec![vec![cell("beside")], vec![cell("under")]]) };
        let joined = GridCell { parts: vec![Part::Table(beside)], ..Default::default() };
        vec![Part::Table(table(vec![vec![GridCell { parts: own, ..Default::default() }, joined]]))]
    })
}

/// Cells across rows in each other, a long line of characters with no width at the bottom: what
/// they hold is laid out once, not twice for each table around.
#[test]
fn cells_across_rows_in_each_other_are_laid_once() {
    let words = format!("first{}last", "\u{200C}".repeat(20_000));
    let began = std::time::Instant::now();
    let (pages, cut) = laid(spanned(11, lines(&words)));
    assert!(began.elapsed().as_secs_f32() < 3.0, "{:?}", began.elapsed());
    assert!(!cut && pages.iter().any(|p| has(p, "first")) && pages.iter().any(|p| has(p, "beside")));
}

/// More letters than are ever measured: its text alone, which says so, and what's after it as ever.
#[test]
fn past_its_work_a_message_is_its_text_alone() {
    let long = format!("first{}last", "\u{2060}".repeat(5_000_000));
    let deep = spanned(8, lines(&long));
    let next =
        Doc { title: "Second".into(), blocks: vec![Block::Message(vec![Part::Table(table(vec![vec![bordered("kept")]]))])], ..Default::default() };
    let doc = Doc { blocks: vec![Block::Message(deep)], next: vec![next], ..Default::default() };
    let began = std::time::Instant::now();
    let (faces, _, families) = writer::faces(None, &[]);
    let (pages, told) = lay_out(&doc, &faces, families, None);
    assert!(told.alone && !told.cut && began.elapsed().as_secs() < 20, "{:?}", began.elapsed());
    assert!(has(&pages[0], "too complex") && has(&pages[0], "firstlast"), "{:?}", words(&pages[0]));
    let last = pages.last().unwrap();
    assert!(has(last, "kept") && last.iter().any(|o| matches!(o, Op::Line { color: [10, 20, 30], .. })), "the next keeps its lines");
}

/// Rows beside a taller cell go down to its foot, on each side of it.
#[test]
fn rows_beside_a_cell_reach_its_foot() {
    let beside = |rows: Vec<Vec<GridCell>>| GridCell { parts: vec![Part::Table(Grid { joined: true, ..table(rows) })], ..Default::default() };
    let low = |t: &str| GridCell { place: Place::Bottom, ..bordered(t) };
    let left = beside(vec![vec![bordered("one")], vec![low("left")]]);
    let right = beside(vec![vec![bordered("1")], vec![bordered("2")], vec![low("right")]]);
    let page = &laid(vec![Part::Table(table(vec![vec![left, bordered("a\nb\nc\nd\ne\nlast"), right]]))]).0[0];
    let foot = at(page, "last").1;
    for said in ["left", "right"] {
        assert!((at(page, said).1 - foot).abs() < 0.6, "{said}: {:?}", words(page));
    }
}

/// A line of characters with no width costs what it's long, not its square, in a text too.
#[test]
fn a_text_with_no_width_is_wrapped_once() {
    let face = crate::face::Face::Helvetica { bold: false };
    let began = std::time::Instant::now();
    let text = format!("{}{}", "W".repeat(60), "\u{AD}".repeat(100_000));
    assert_eq!(crate::layout::wrap(&face, &text, 11.0, 400.0).len(), 2);
    assert!(began.elapsed().as_secs() < 3, "{:?}", began.elapsed());
}
