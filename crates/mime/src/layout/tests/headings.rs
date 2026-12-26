// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A table's headings: bold, and in the colours and the letters their row and section set.

use super::*;

fn spans(html: &str) -> Vec<crate::Span> {
    fn walk(b: &[Block], out: &mut Vec<crate::Span>) {
        for x in b {
            match x {
                Block::Text(l) => out.extend(l.iter().flatten().cloned()),
                Block::Table(t) => t.rows.iter().flatten().for_each(|c| walk(&c.blocks, out)),
            }
        }
    }
    let mut out = Vec::new();
    walk(&html_layout(html), &mut out);
    out
}

fn of(spans: &[crate::Span], text: &str) -> crate::Span {
    spans.iter().find(|s| s.text.contains(text)).cloned().unwrap_or_else(|| panic!("no {text}: {spans:?}"))
}

#[test]
fn a_heading_is_bold_and_in_its_rows_colours() {
    let s = spans(
        r#"<div style="color:#222222"><table border="1"><thead style="font-style:italic"><tr style="background:#1f5fbf;color:white"><th>Ref</th><th style="font-weight:normal">Light</th><td>Cell</td></tr></thead><tr><th>Side</th><td>Plain</td><td>x</td></tr></table></div>"#,
    );
    let (head, light, cell) = (of(&s, "Ref"), of(&s, "Light"), of(&s, "Cell"));
    assert!(head.bold && !light.bold && !cell.bold && of(&s, "Side").bold && !of(&s, "Plain").bold, "{s:?}");
    assert_eq!([head.color, light.color, cell.color], [Some([255; 3]); 3]);
    assert_eq!(of(&s, "Plain").color, Some([0x22; 3]));
    assert!(head.italic && cell.italic && !of(&s, "Side").italic);
    // In text that flows, with no table drawn, too.
    let flowing = crate::html_to_rich("<table><tr><th>Ref</th></tr><tr><td>Plain</td></tr></table>");
    let flowing: Vec<crate::Span> = flowing.into_iter().flatten().collect();
    assert!(of(&flowing, "Ref").bold && !of(&flowing, "Plain").bold, "{flowing:?}");
}
