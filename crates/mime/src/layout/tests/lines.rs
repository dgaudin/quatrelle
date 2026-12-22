// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The lines between a table's cells: where its borders collapse (`border-collapse: collapse`),
//! two cells side by side or one over the other share one line, as a browser draws it. Each
//! drew its own, and a line between them was twice as thick as the table's others.

use super::*;

/// The tables in `blocks`, at any depth.
fn tables(blocks: &[Block]) -> Vec<&Table> {
    let mut out = Vec::new();
    fn walk<'a>(bs: &'a [Block], out: &mut Vec<&'a Table>) {
        for b in bs {
            if let Block::Table(t) = b {
                out.push(t);
                for row in &t.rows {
                    for c in row {
                        walk(&c.blocks, out);
                    }
                }
            }
        }
    }
    walk(blocks, &mut out);
    out
}

/// The grid of a table's cells' lines: `[top, right, bottom, left]` widths, 0 for none.
fn grid(html: &str) -> Vec<Vec<[u8; 4]>> {
    let b = html_layout(html);
    let t = tables(&b).into_iter().find(|t| t.rows.iter().flatten().any(|c| !c.borders.is_none()));
    let t = t.unwrap_or_else(|| panic!("a table with lines: {b:?}"));
    t.rows
        .iter()
        .map(|r| {
            r.iter()
                .map(|c| {
                    let e = c.borders;
                    [e.top, e.right, e.bottom, e.left].map(|l| l.map_or(0, |l| l.width))
                })
                .collect()
        })
        .collect()
}

const CELL: &str = "border:1px solid #444";

/// Every cell with a line all round, the borders collapsing (a table copied in a browser, or one
/// Quatrelle writes): one line where two meet, the one above or to the left.
#[test]
fn cells_in_a_collapsed_table_share_their_lines() {
    let html = format!(
        r#"<table style="border-collapse:collapse"><tr><td style="{CELL}">A</td><td style="{CELL}">B</td></tr><tr><td style="{CELL}">C</td><td style="{CELL}">D</td></tr></table>"#
    );
    assert_eq!(grid(&html), vec![vec![[1, 1, 1, 1], [1, 1, 1, 0]], vec![[0, 1, 1, 1], [0, 1, 1, 0]]]);
}

/// Cells apart (`cellspacing`, or none said): each keeps its lines, as a browser draws them, even
/// with no room between (LibreOffice's tables: their lines are two wide in a browser too).
#[test]
fn cells_apart_keep_their_own_lines() {
    for table in [r#"<table cellspacing="0">"#, "<table>"] {
        let html = format!(r#"{table}<tr><td style="{CELL}">A</td><td style="{CELL}">B</td></tr></table>"#);
        assert_eq!(grid(&html), vec![vec![[1, 1, 1, 1], [1, 1, 1, 1]]], "{table}");
    }
}

/// Of two lines that meet, the wider is the one drawn; a cell's side with no line of its own
/// keeps its neighbour's.
#[test]
fn the_wider_of_two_lines_is_drawn() {
    let html = r#"<table style="border-collapse:collapse"><tr>
        <td style="border:1px solid #444">A</td><td style="border:3px solid #000">B</td><td style="border-right:1px solid #444">C</td>
    </tr></table>"#;
    assert_eq!(grid(html), vec![vec![[1, 0, 1, 1], [3, 3, 3, 3], [0, 1, 0, 0]]]);
}

/// A cell across two columns under two cells: its top is theirs when both have a line along their
/// bottom; when only one does, it keeps its own (a line can't be drawn in part).
#[test]
fn a_merged_cell_shares_its_top_with_the_cells_over_it() {
    let row = |cells: &str| format!("<tr>{cells}</tr>");
    let two = format!(r#"<td style="{CELL}">A</td><td style="{CELL}">B</td>"#);
    let merged = format!(r#"<td colspan="2" style="{CELL}">Total</td>"#);
    let html = format!(r#"<table style="border-collapse:collapse">{}{}</table>"#, row(&two), row(&merged));
    assert_eq!(grid(&html)[1], vec![[0, 1, 1, 1]]);
    let half = format!(r#"<td style="{CELL}">A</td><td>B</td>"#);
    let html = format!(r#"<table style="border-collapse:collapse">{}{}</table>"#, row(&half), row(&merged));
    assert_eq!(grid(&html)[1], vec![[1, 1, 1, 1]]);
}

/// A table written collapsed, as Quatrelle writes one, has each line two cells share once: a
/// table of `border=1` (each cell lined all round) read again is the same, and drawn as sent.
#[test]
fn a_pasted_tables_shared_lines_are_written_once() {
    let b = html_layout(r#"<table border="1" style="border-collapse:collapse"><tr><td>A</td><td>B</td></tr><tr><td>C</td><td>D</td></tr></table>"#);
    let code = to_html(&b, &mut |n| format!("t{n}"));
    // The cells' lines only (the table's own edge is one more of each).
    let cells = code.split_once("<tr>").map(|(_, rest)| rest).unwrap_or(code.as_str());
    assert_eq!(cells.matches("border-left:").count(), 2, "the first column's: {code}");
    assert_eq!(cells.matches("border-top:").count(), 2, "the first row's: {code}");
    assert_eq!(cells.matches("border-right:").count(), 4, "{code}");
    let again = html_layout(&code);
    assert_eq!(to_html(&again, &mut |n| format!("t{n}")), code);
}

/// The room each table with a line, and each cell of it, keeps beside it.
fn beside(b: &[Block]) -> Vec<[u16; 2]> {
    let lined = |t: &&Table| t.rows.iter().flatten().any(|c| !c.borders.is_none());
    tables(b).into_iter().filter(lined).map(|t| t.beside).collect()
}

/// A box with a line on one side and room past it (`border-right; margin-right: 20px`, a
/// signature's phone numbers beside its logo, upstream #445): the room is kept outside the line,
/// and its own inside.
#[test]
fn a_boxs_side_margins_stay_outside_its_line() {
    let html = r#"<table cellpadding="0" cellspacing="0"><tr><td><div style="border-right: 2px solid gray; margin-right: 20px; padding-right: 20px">T +1 555 0100</div></td><td>Logo</td></tr></table>"#;
    let b = html_layout(html);
    // Kept on the box itself, straight in the outer table's cell: no table around it.
    let Some(Block::Table(outer)) = b.first() else { panic!("{b:?}") };
    let [Block::Table(boxed)] = outer.rows[0][0].blocks.as_slice() else { panic!("the box: {b:?}") };
    assert_eq!((boxed.beside, boxed.rows[0][0].padding), ([20, 0], Some([0, 20, 0, 0])));
    assert_eq!(boxed.rows[0][0].borders.right.map(|b| b.width), Some(2));

    // `margin`'s lengths, a side's after them; `auto` and a negative length keep none.
    for (style, want) in [
        ("margin: 0 12px", [12, 12]),
        ("margin: 0 12px 0 4px", [12, 4]),
        ("margin: 8px; margin-left: 0", [8, 0]),
        ("margin-left: 0; margin: 8px", [8, 8]),
        ("margin: 0 auto", [0, 0]),
        ("margin-right: -10px", [0, 0]),
        ("margin: 0 1e30px", [MAX_BESIDE, MAX_BESIDE]),
        ("width: 100px; margin-right: 20px", [20, 0]),
        ("width: 100px; margin: 0 auto", [0, 0]),
        ("text-align: center; margin-left: 20px", [0, 20]),
    ] {
        let html = format!(r#"<table><tr><td><div style="border: 1px solid #444; {style}">Note</div></td><td>Logo</td></tr></table>"#);
        assert_eq!(beside(&html_layout(&html)), [want], "{style}");
    }
}

/// Its words line up as those around it, as CSS inherits it.
#[test]
fn a_lined_boxs_words_line_up_as_the_cells() {
    let b = html_layout(r#"<table><tr><td align="center"><div style="border-left: 1px solid #444">Note</div></td><td>Side</td></tr></table>"#);
    let boxed = tables(&b).into_iter().find(|t| !t.rows[0][0].borders.is_none()).unwrap_or_else(|| panic!("{b:?}"));
    assert_eq!(boxed.rows[0][0].align, Align::Center);
}

/// Such a box outside a table's cell is a message quoted, as Outlook and Gmail put one: it flows
/// as text, as before. In a cell, one box in another past the depth a layout keeps is read as
/// what it holds.
#[test]
fn a_quotes_line_makes_no_layout() {
    let quote = r#"<p>Fine.</p><div style="border:none;border-left:solid blue 1.5pt;padding:0cm 0cm 0cm 4.0pt"><p>The plan</p></div>"#;
    assert!(html_layout(quote).is_empty());
    let deep = format!(
        "<table><tr><td>A</td><td>{}<table><tr><td>B</td><td>C</td></tr></table>{}</td></tr></table>",
        r#"<div style="border-left:1px solid #444">"#.repeat(30),
        "</div>".repeat(30)
    );
    let b = html_layout(&deep);
    assert!(tables(&b).iter().filter(|t| t.rows[0].len() == 2).count() == 2, "the table in them is still one: {b:?}");
}

/// Side by side with CSS, with a colour, a picture behind it or as a button, a box keeps the room
/// beside it too. In a line of boxes the room is its cell's: the box keeps the width it sets.
#[test]
fn every_kind_of_box_keeps_its_side_margins() {
    let row = r#"<div style="display: flex"><div style="width: 100px; border: 1px solid #444; margin-right: 20px">Phone</div><div style="margin-left: 8px">Logo</div></div>"#;
    let b = html_layout(row);
    let Some(Block::Table(t)) = b.first() else { panic!("{b:?}") };
    assert_eq!(t.rows[0].iter().map(|c| (c.width, c.beside)).collect::<Vec<_>>(), [(Some(Width::Px(100)), [20, 0]), (None, [0, 8])]);
    for boxed in [
        r#"<div style="background: #eee; text-align: center; margin-left: 20px">Title</div>"#,
        r#"<div style="background: #eee; width: 200px; margin-left: 20px">Note</div>"#,
        r#"<div style="background-image: url(https://example.com/a.png); margin-left: 20px">Sale</div>"#,
        r#"<div style="background-image: url(https://example.com/a.png); width: 200px; margin-left: 20px; border-left: 1px solid #444">Sale</div>"#,
        r#"<a href="https://example.com" style="display: inline-block; background: #07c; padding: 8px; margin-left: 20px">Go</a>"#,
    ] {
        let b = html_layout(&format!("<table><tr><td>{boxed}</td><td>Side</td></tr></table>"));
        let kept: Vec<[u16; 2]> = tables(&b).iter().map(|t| t.beside).filter(|r| *r != [0, 0]).collect();
        assert_eq!(kept, [[0, 20]], "once: {b:?}");
    }
}

/// Written out again (an original changed under a reply), the room beside a box, and beside each
/// of a line of boxes, goes with it.
#[test]
fn the_room_beside_a_box_is_written_out() {
    let boxed = r#"<table><tr><td><div style="border-left: 1px solid #444; margin: 0 20px 0 4px">Note</div></td><td>Side</td></tr></table>"#;
    let code = to_html(&html_layout(boxed), &mut |n| format!("t{n}"));
    assert!(code.contains(r#"<div style="margin:0 20px 0 4px"><table"#), "{code}");
    let row = r#"<div style="display: flex"><div style="margin-right: 20px">Phone</div><div>Logo</div></div>"#;
    let code = to_html(&html_layout(row), &mut |n| format!("t{n}"));
    assert_eq!(code.matches(r#"<td width="20" style="padding:0"></td>"#).count(), 1, "{code}");
    assert!(code.find("t0") < code.find(r#"<td width="20""#) && code.find(r#"<td width="20""#) < code.find("t1"), "{code}");
}
