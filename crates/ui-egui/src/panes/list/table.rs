// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The message list as a table, as Outlook's: its columns (dragged wider or narrower, kept
//! with the settings), their headings that sort it, and its rows.

use super::*;

mod header;
mod row;
pub(super) use header::{columns_menu, table_header};
pub(super) use row::{preview_shown, table_row};

/// The table's headings, and its date headings.
pub(super) const TABLE_HEADER_H: f32 = 24.0;
pub(super) const TABLE_HEADING_H: f32 = 24.0;

/// A table row: one line, or two with the preview under the sender and subject.
pub(super) fn table_row_height(s: &Session) -> f32 {
    if s.prefs.show_preview && !s.prefs.compact { 40.0 } else { 26.0 }
}

/// The table's columns, as Outlook's: importance, attachment, sender (recipients in Sent),
/// subject, received, size, categories, flag.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Col {
    Importance,
    Icon,
    Attach,
    Who,
    Subject,
    Received,
    Size,
    Categories,
    Flag,
}

/// The widths the table's columns were dragged to (`None`: as wide as it sets them), kept with
/// the app's settings. The subject takes what the others leave.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize)]
pub struct ColumnWidths {
    pub who: Option<f32>,
    pub received: Option<f32>,
    pub size: Option<f32>,
    pub categories: Option<f32>,
}

/// Read leniently, width by width (#345): one that isn't a number, or is out of bounds, is
/// set aside or brought within them, and never takes the others with it.
impl<'de> serde::Deserialize<'de> for ColumnWidths {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let read = <serde_json::Value as serde::Deserialize>::deserialize(d)?;
        let width = |k: &str| read.get(k).and_then(serde_json::Value::as_f64).map(|w| w as f32);
        Ok(ColumnWidths { who: width("who"), received: width("received"), size: width("size"), categories: width("categories") }.clamped())
    }
}

impl ColumnWidths {
    const WHO: (f32, f32) = (60.0, 600.0);
    const RECEIVED: (f32, f32) = (70.0, 320.0);
    const SIZE: (f32, f32) = (40.0, 160.0);
    const CATEGORIES: (f32, f32) = (50.0, 320.0);

    /// Within reason (a hand-edited or damaged setting can't hide a column).
    pub fn clamped(self) -> ColumnWidths {
        let c = |v: Option<f32>, (lo, hi): (f32, f32)| v.filter(|w| w.is_finite()).map(|w| w.clamp(lo, hi));
        ColumnWidths {
            who: c(self.who, Self::WHO),
            received: c(self.received, Self::RECEIVED),
            size: c(self.size, Self::SIZE),
            categories: c(self.categories, Self::CATEGORIES),
        }
    }

    /// The width a column's drag handle changes: the sender's by its right edge, the columns
    /// after the subject by their left edge.
    fn slot(&mut self, c: Col) -> Option<(&mut Option<f32>, (f32, f32), f32)> {
        match c {
            Col::Who => Some((&mut self.who, Self::WHO, 1.0)),
            Col::Received => Some((&mut self.received, Self::RECEIVED, -1.0)),
            Col::Size => Some((&mut self.size, Self::SIZE, -1.0)),
            Col::Categories => Some((&mut self.categories, Self::CATEGORIES, -1.0)),
            _ => None,
        }
    }
}

impl Col {
    /// The name a column that can be left out goes by (View › Add columns,
    /// `quatrelle_engine::LIST_COLUMNS`); the sender, subject and date are always there.
    fn name(self) -> Option<&'static str> {
        match self {
            Col::Importance => Some("importance"),
            Col::Icon => Some("icon"),
            Col::Attach => Some("attachments"),
            Col::Size => Some("size"),
            Col::Categories => Some("categories"),
            Col::Flag => Some("flag"),
            Col::Who | Col::Subject | Col::Received => None,
        }
    }
}

/// Each column's span from the row's left edge: the narrow and dated ones fixed (or as wide as
/// they were dragged), the sender and subject sharing the rest; size and categories go first
/// when the list is narrow. Those named in `hidden` are left out.
pub(super) fn columns(width: f32, w: &ColumnWidths, hidden: &std::collections::BTreeSet<String>) -> Vec<(Col, f32, f32)> {
    let shown = |c: Col| c.name().is_none_or(|n| !hidden.contains(n));
    let mut fixed_right = vec![(Col::Received, w.received.unwrap_or(156.0))];
    if width >= 620.0 && shown(Col::Size) {
        fixed_right.push((Col::Size, w.size.unwrap_or(64.0)));
    }
    if width >= 760.0 && shown(Col::Categories) {
        fixed_right.push((Col::Categories, w.categories.unwrap_or(110.0)));
    }
    if shown(Col::Flag) {
        fixed_right.push((Col::Flag, 26.0));
    }
    // The narrow ones at the left, after a margin.
    let mut out = Vec::new();
    let mut left = 8.0;
    for (c, cw) in [(Col::Importance, 18.0), (Col::Icon, 20.0), (Col::Attach, 20.0)] {
        if shown(c) {
            out.push((c, left, left + cw));
            left += cw;
        }
    }
    let right: f32 = fixed_right.iter().map(|(_, w)| w).sum();
    let rest = (width - left - right - 6.0).max(120.0);
    // The subject keeps 80 points whatever the sender's width.
    let who = w.who.unwrap_or((rest * 0.34).clamp(90.0, 260.0)).min((rest - 80.0).max(60.0));
    out.push((Col::Who, left, left + who));
    out.push((Col::Subject, left + who, left + rest));
    let mut x = left + rest;
    for (c, w) in fixed_right {
        out.push((c, x, x + w));
        x += w;
    }
    out
}

/// What a column's heading arranges the list by, when it does.
pub(super) fn column_arrange(c: Col, sent_view: bool) -> Option<quatrelle_engine::Arrange> {
    use quatrelle_engine::Arrange as A;
    match c {
        Col::Attach => Some(A::Attachments),
        Col::Who => Some(if sent_view { A::To } else { A::From }),
        Col::Subject => Some(A::Subject),
        Col::Received => Some(A::Date),
        Col::Size => Some(A::Size),
        Col::Flag => Some(A::Flag),
        Col::Importance => Some(A::Importance),
        Col::Categories => Some(A::Categories),
        Col::Icon => None,
    }
}

#[cfg(test)]
mod column_tests {
    use super::*;

    /// Columns dragged keep their width; the subject takes the rest and keeps some; a damaged
    /// setting can't hide a column.
    #[test]
    fn dragged_columns_keep_their_width() {
        let width = |cols: &[(Col, f32, f32)], c: Col| cols.iter().find(|x| x.0 == c).map(|x| x.2 - x.1).unwrap_or(0.0);
        let plain = columns(900.0, &ColumnWidths::default(), &Default::default());
        assert_eq!(width(&plain, Col::Received), 156.0);
        let dragged = ColumnWidths { who: Some(300.0), received: Some(100.0), ..Default::default() };
        let cols = columns(900.0, &dragged, &Default::default());
        assert_eq!(width(&cols, Col::Who), 300.0);
        assert_eq!(width(&cols, Col::Received), 100.0);
        assert!(width(&cols, Col::Subject) > width(&plain, Col::Subject) - 300.0);
        // Too wide a sender for the list: the subject keeps 80 points.
        let cols = columns(500.0, &ColumnWidths { who: Some(600.0), ..Default::default() }, &Default::default());
        assert!(width(&cols, Col::Subject) >= 80.0);
        let bad = ColumnWidths { who: Some(-5.0), received: Some(f32::NAN), size: Some(1e9), categories: None }.clamped();
        assert_eq!((bad.who, bad.received, bad.size), (Some(60.0), None, Some(160.0)));
    }

    /// Saved widths a hand or a damaged disk changed are read width by width (#345): one that
    /// isn't a number is set aside alone, one too big for a float too, the rest brought within
    /// bounds; what isn't widths at all is none.
    #[test]
    fn hostile_saved_widths_are_read_one_by_one() {
        let read = |v: serde_json::Value| serde_json::from_value::<ColumnWidths>(v).unwrap();
        let w = read(serde_json::json!({"who": "wide", "received": 5000, "size": -5, "categories": 100, "later": [1, 2]}));
        assert_eq!(w, ColumnWidths { who: None, received: Some(320.0), size: Some(40.0), categories: Some(100.0) });
        assert_eq!(read(serde_json::json!({"who": 1e300, "size": null})), ColumnWidths::default());
        for odd in [serde_json::json!("zoe@studio.example"), serde_json::json!(42), serde_json::json!([200, 100])] {
            assert_eq!(read(odd), ColumnWidths::default());
        }
        let kept = ColumnWidths { who: Some(300.0), received: Some(100.0), size: None, categories: Some(80.0) };
        assert_eq!(read(serde_json::to_value(kept).unwrap()), kept, "saved and read back");
    }

    /// The icon column sits between the importance mark and the paperclip, and isn't a heading
    /// that arranges the list.
    #[test]
    fn the_icon_column_sits_between_importance_and_the_paperclip() {
        let cols = columns(900.0, &ColumnWidths::default(), &Default::default());
        assert_eq!(cols[..4].iter().map(|c| c.0).collect::<Vec<_>>(), [Col::Importance, Col::Icon, Col::Attach, Col::Who]);
        assert_eq!((cols[1].1, cols[1].2, cols[2].1, cols[2].2, cols[3].1), (26.0, 46.0, 46.0, 66.0, 66.0));
        assert_eq!(column_arrange(Col::Icon, false), None);
        let narrow = columns(500.0, &ColumnWidths { who: Some(600.0), ..Default::default() }, &Default::default());
        assert!(narrow.iter().find(|c| c.0 == Col::Subject).is_some_and(|c| c.2 - c.1 >= 80.0));
    }

    /// Columns left out (View › Add columns) aren't laid out, the sender taking their room at
    /// the left; the importance and categories headings arrange the list by them.
    #[test]
    fn columns_left_out_give_their_room() {
        let hidden = std::collections::BTreeSet::from(["importance", "icon", "size", "flag"].map(String::from));
        let cols = columns(900.0, &ColumnWidths::default(), &hidden);
        let has = |c: Col| cols.iter().any(|x| x.0 == c);
        assert!(!has(Col::Importance) && !has(Col::Icon) && !has(Col::Size) && !has(Col::Flag));
        assert!(has(Col::Attach) && has(Col::Categories) && has(Col::Who) && has(Col::Subject) && has(Col::Received));
        assert_eq!(cols[0], (Col::Attach, 8.0, 28.0));
        assert_eq!(cols[1].1, 28.0, "the sender starts after the paperclip");
        assert_eq!(column_arrange(Col::Importance, false), Some(quatrelle_engine::Arrange::Importance));
        assert_eq!(column_arrange(Col::Categories, false), Some(quatrelle_engine::Arrange::Categories));
    }
}
