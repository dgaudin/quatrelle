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
    /// A message's checkbox (#358), shown only when chosen.
    Check,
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

    /// The width a column's drag handle changes, with its bounds: the sender's, the date's, the
    /// size's and the categories'.
    fn slot(&mut self, c: Col) -> Option<(&mut Option<f32>, (f32, f32))> {
        match c {
            Col::Who => Some((&mut self.who, Self::WHO)),
            Col::Received => Some((&mut self.received, Self::RECEIVED)),
            Col::Size => Some((&mut self.size, Self::SIZE)),
            Col::Categories => Some((&mut self.categories, Self::CATEGORIES)),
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
            Col::Check | Col::Who | Col::Subject | Col::Received => None,
        }
    }

    /// Its name in `quatrelle_engine::TABLE_COLUMNS`, the order the columns stand in (#358).
    fn code(self) -> &'static str {
        match self {
            Col::Check => "checkboxes",
            Col::Who => "from",
            Col::Subject => "subject",
            Col::Received => "received",
            Col::Importance => "importance",
            Col::Icon => "icon",
            Col::Attach => "attachments",
            Col::Size => "size",
            Col::Categories => "categories",
            Col::Flag => "flag",
        }
    }

    fn from_code(code: &str) -> Option<Col> {
        [Col::Check, Col::Importance, Col::Icon, Col::Attach, Col::Who, Col::Subject, Col::Received, Col::Size, Col::Categories, Col::Flag]
            .into_iter()
            .find(|c| c.code() == code)
    }

    /// A narrow column of a mark (no line between two of them, as Outlook's).
    fn is_mark(self) -> bool {
        matches!(self, Col::Check | Col::Importance | Col::Icon | Col::Attach | Col::Flag)
    }

    /// Its width when it's neither the sender nor the subject (which share what the others
    /// leave): the marks' fixed, the others' as dragged or their own; `None` for a column a list
    /// of `width` leaves out (size under 620 points, categories under 760).
    fn fixed(self, width: f32, w: &ColumnWidths) -> Option<f32> {
        match self {
            Col::Check => Some(24.0),
            Col::Importance => Some(18.0),
            Col::Icon | Col::Attach => Some(20.0),
            Col::Flag => Some(26.0),
            Col::Received => Some(w.received.unwrap_or(156.0)),
            Col::Size => (width >= 620.0).then(|| w.size.unwrap_or(64.0)),
            Col::Categories => (width >= 760.0).then(|| w.categories.unwrap_or(110.0)),
            Col::Who | Col::Subject => None,
        }
    }
}

/// Each column's span from the row's left edge, in the order they stand (`order`, names of
/// `quatrelle_engine::TABLE_COLUMNS`, as `Prefs::table_columns` gives them; #358): the marks
/// and the date fixed (or as wide as they were dragged), the sender and subject sharing the
/// rest; size and categories go first when the list is narrow. Those named in `hidden` are left
/// out.
pub(super) fn columns(width: f32, w: &ColumnWidths, hidden: &std::collections::BTreeSet<String>, order: &[&str]) -> Vec<(Col, f32, f32)> {
    let shown = |c: &Col| c.name().is_none_or(|n| !hidden.contains(n));
    let laid: Vec<Col> = order
        .iter()
        .filter_map(|code| Col::from_code(code))
        .filter(|c| shown(c) && (matches!(c, Col::Who | Col::Subject) || c.fixed(width, w).is_some()))
        .collect();
    let fixed: f32 = laid.iter().filter_map(|c| c.fixed(width, w)).sum();
    // After a margin; the sender and the subject share what the others leave.
    let rest = (width - 8.0 - fixed - 6.0).max(120.0);
    // The subject keeps 80 points whatever the sender's width.
    let who = w.who.unwrap_or((rest * 0.34).clamp(90.0, 260.0)).min((rest - 80.0).max(60.0));
    let mut out = Vec::with_capacity(laid.len());
    let mut x = 8.0;
    for c in laid {
        let cw = match c {
            Col::Who => who,
            Col::Subject => rest - who,
            _ => c.fixed(width, w).unwrap_or(0.0),
        };
        out.push((c, x, x + cw));
        x += cw;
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
        Col::Icon | Col::Check => None,
    }
}

/// The columns to lay out, in the order they stand: the checkboxes only while chosen (#358).
pub(super) fn laid_order(s: &Session) -> Vec<&'static str> {
    s.prefs.table_columns().into_iter().filter(|c| *c != "checkboxes" || s.prefs.checkbox_column).collect()
}

/// A checkbox centred at `at`, as egui draws its own (the box, a tick in it), in the look `resp`
/// has (pointed at, pressed): ticked, not, or `None` half (some of the list selected; #358).
fn paint_check(ui: &Ui, at: egui::Pos2, resp: &egui::Response, state: Option<bool>) {
    let v = ui.style().interact(resp);
    let (outer, inner) = (ui.spacing().icon_width, ui.spacing().icon_width_inner);
    let big = Rect::from_center_size(at, vec2(outer, outer));
    let small = Rect::from_center_size(at, vec2(inner, inner));
    ui.painter().rect(big.expand(v.expansion), v.corner_radius, v.bg_fill, v.bg_stroke, egui::StrokeKind::Inside);
    match state {
        Some(true) => {
            let tick = vec![pos2(small.left(), small.center().y), pos2(small.center().x, small.bottom()), pos2(small.right(), small.top())];
            ui.painter().add(egui::Shape::line(tick, v.fg_stroke));
        }
        None => {
            ui.painter().hline(small.x_range(), small.center().y, v.fg_stroke);
        }
        Some(false) => {}
    }
}

#[cfg(test)]
mod column_tests {
    use super::*;

    /// Quatrelle's own order, the checkboxes not chosen.
    fn own() -> Vec<&'static str> {
        quatrelle_engine::TABLE_COLUMNS.into_iter().filter(|c| *c != "checkboxes").collect()
    }

    /// Columns dragged keep their width; the subject takes the rest and keeps some; a damaged
    /// setting can't hide a column.
    #[test]
    fn dragged_columns_keep_their_width() {
        let width = |cols: &[(Col, f32, f32)], c: Col| cols.iter().find(|x| x.0 == c).map(|x| x.2 - x.1).unwrap_or(0.0);
        let plain = columns(900.0, &ColumnWidths::default(), &Default::default(), &own());
        assert_eq!(width(&plain, Col::Received), 156.0);
        let dragged = ColumnWidths { who: Some(300.0), received: Some(100.0), ..Default::default() };
        let cols = columns(900.0, &dragged, &Default::default(), &own());
        assert_eq!(width(&cols, Col::Who), 300.0);
        assert_eq!(width(&cols, Col::Received), 100.0);
        assert!(width(&cols, Col::Subject) > width(&plain, Col::Subject) - 300.0);
        // Too wide a sender for the list: the subject keeps 80 points.
        let cols = columns(500.0, &ColumnWidths { who: Some(600.0), ..Default::default() }, &Default::default(), &own());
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

    /// Moved (#358), the columns stand in their new order, the sender and the subject still
    /// sharing what the others leave; a name the table doesn't know is passed over.
    #[test]
    fn moved_columns_stand_in_their_order() {
        let order = ["flag", "received", "zoe", "from", "subject", "attachments", "importance", "icon", "size", "categories"];
        let cols = columns(900.0, &ColumnWidths::default(), &Default::default(), &order);
        let laid: Vec<Col> = cols.iter().map(|c| c.0).collect();
        assert_eq!(laid, [Col::Flag, Col::Received, Col::Who, Col::Subject, Col::Attach, Col::Importance, Col::Icon, Col::Size, Col::Categories]);
        assert_eq!((cols[0].1, cols[0].2, cols[1].1, cols[1].2), (8.0, 34.0, 34.0, 190.0));
        assert!(cols.windows(2).all(|w| w[0].2 == w[1].1), "side by side");
        let own = columns(900.0, &ColumnWidths::default(), &Default::default(), &own());
        assert_eq!(cols.last().map(|c| c.2), own.last().map(|c| c.2), "as wide in all");
    }

    /// The icon column sits between the importance mark and the paperclip, and isn't a heading
    /// that arranges the list.
    #[test]
    fn the_icon_column_sits_between_importance_and_the_paperclip() {
        let cols = columns(900.0, &ColumnWidths::default(), &Default::default(), &own());
        assert_eq!(cols[..4].iter().map(|c| c.0).collect::<Vec<_>>(), [Col::Importance, Col::Icon, Col::Attach, Col::Who]);
        assert_eq!((cols[1].1, cols[1].2, cols[2].1, cols[2].2, cols[3].1), (26.0, 46.0, 46.0, 66.0, 66.0));
        assert_eq!(column_arrange(Col::Icon, false), None);
        let narrow = columns(500.0, &ColumnWidths { who: Some(600.0), ..Default::default() }, &Default::default(), &own());
        assert!(narrow.iter().find(|c| c.0 == Col::Subject).is_some_and(|c| c.2 - c.1 >= 80.0));
    }

    /// Columns left out (View › Add columns) aren't laid out, the sender taking their room at
    /// the left; the importance and categories headings arrange the list by them.
    #[test]
    fn columns_left_out_give_their_room() {
        let hidden = std::collections::BTreeSet::from(["importance", "icon", "size", "flag"].map(String::from));
        let cols = columns(900.0, &ColumnWidths::default(), &hidden, &own());
        let has = |c: Col| cols.iter().any(|x| x.0 == c);
        assert!(!has(Col::Importance) && !has(Col::Icon) && !has(Col::Size) && !has(Col::Flag));
        assert!(has(Col::Attach) && has(Col::Categories) && has(Col::Who) && has(Col::Subject) && has(Col::Received));
        assert_eq!(cols[0], (Col::Attach, 8.0, 28.0));
        assert_eq!(cols[1].1, 28.0, "the sender starts after the paperclip");
        assert_eq!(column_arrange(Col::Importance, false), Some(quatrelle_engine::Arrange::Importance));
        assert_eq!(column_arrange(Col::Categories, false), Some(quatrelle_engine::Arrange::Categories));
    }
}
