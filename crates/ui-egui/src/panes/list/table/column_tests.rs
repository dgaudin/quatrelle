// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! How the table's columns share the list's width.

use super::*;

fn look(widths: &[(&str, f64)]) -> ListLook {
    let mut l = ListLook::default();
    widths.iter().for_each(|(name, w)| l.set_width(name, Some(*w)));
    l
}

fn laid(width: f32, l: &ListLook) -> Vec<(Col, f32, f32)> {
    columns(width, l, false, None)
}

fn names(cols: &[(Col, f32, f32)]) -> Vec<Col> {
    cols.iter().map(|c| c.0).collect()
}

fn width(cols: &[(Col, f32, f32)], c: Col) -> f32 {
    cols.iter().find(|x| x.0 == c).map_or(0.0, |x| x.2 - x.1)
}

/// Columns dragged keep their width; the subject takes the rest and keeps some; the one being
/// dragged is as wide as it's dragged.
#[test]
fn dragged_columns_keep_their_width() {
    let plain = laid(900.0, &look(&[]));
    assert_eq!(width(&plain, Col::Received), 156.0);
    let l = look(&[("from", 300.0), ("received", 100.0)]);
    let cols = laid(900.0, &l);
    assert_eq!((width(&cols, Col::Who), width(&cols, Col::Received)), (300.0, 100.0));
    assert!(width(&cols, Col::Subject) > width(&plain, Col::Subject) - 300.0);
    assert_eq!(width(&columns(900.0, &l, false, Some((Col::Received, 140.0))), Col::Received), 140.0);
    // Too wide a sender for the list: the subject keeps 80 points.
    let cols = laid(500.0, &look(&[("from", 600.0)]));
    assert!(width(&cols, Col::Subject) >= 80.0);
}

/// Moved (#358), the columns stand in their new order, the sender and the subject still sharing
/// what the others leave.
#[test]
fn moved_columns_stand_in_their_order() {
    let mut l = look(&[]);
    l.set_order(&["flag", "received", "from", "subject", "attachments", "importance", "icon", "size", "categories"]);
    let cols = laid(900.0, &l);
    let want = [Col::Flag, Col::Received, Col::Who, Col::Subject, Col::Attach, Col::Importance, Col::Icon, Col::Size, Col::Categories];
    assert_eq!(names(&cols), want);
    assert_eq!((cols[0].1, cols[0].2, cols[1].1, cols[1].2), (8.0, 34.0, 34.0, 190.0));
    assert!(cols.windows(2).all(|w| w[0].2 == w[1].1), "side by side");
    assert_eq!(cols.last().map(|c| c.2), laid(900.0, &look(&[])).last().map(|c| c.2), "as wide in all");
}

/// The icon column sits between the importance mark and the paperclip, and isn't a heading
/// that arranges the list.
#[test]
fn the_icon_column_sits_between_importance_and_the_paperclip() {
    let cols = laid(900.0, &look(&[]));
    assert_eq!(names(&cols[..4]), [Col::Importance, Col::Icon, Col::Attach, Col::Who]);
    assert_eq!((cols[1].1, cols[1].2, cols[2].1, cols[2].2, cols[3].1), (26.0, 46.0, 46.0, 66.0, 66.0));
    assert_eq!(column_arrange(Col::Icon, false), None);
}

/// Columns left out aren't laid out, the sender taking their room at the left; the sender and
/// the date can be too, the subject having what they leave.
#[test]
fn columns_left_out_give_their_room() {
    let mut l = look(&[]);
    ["importance", "icon", "size", "flag"].iter().for_each(|c| l.show(c, false));
    let cols = laid(900.0, &l);
    assert_eq!(names(&cols), [Col::Attach, Col::Who, Col::Subject, Col::Received, Col::Categories]);
    assert_eq!((cols[0], cols[1].1), ((Col::Attach, 8.0, 28.0), 28.0));
    l.show("from", false);
    l.show("received", false);
    let cols = laid(900.0, &l);
    assert_eq!(names(&cols), [Col::Attach, Col::Subject, Col::Categories]);
    assert_eq!(width(&cols, Col::Subject), 900.0 - 14.0 - 20.0 - 110.0);
}

/// Those added stand at their place, and go, the last first, before a narrow list leaves the
/// sender and the subject no room; whatever is shown and however wide, every column has a width
/// and starts where the one before ends.
#[test]
fn added_columns_go_first_in_a_narrow_list() {
    let mut l = look(&[]);
    quatrelle_engine::ADDED_COLUMNS.iter().for_each(|c| l.show(c, true));
    let wide = laid(2400.0, &l);
    assert_eq!(wide.len(), quatrelle_engine::TABLE_COLUMNS.len() - 1, "every one but the checkboxes");
    let at = |cols: &[(Col, f32, f32)], c: Col| cols.iter().position(|x| x.0 == c);
    assert!(at(&wide, Col::Who) < at(&wide, Col::To) && at(&wide, Col::To) < at(&wide, Col::Subject));
    let own = names(&laid(400.0, &look(&[])));
    assert_eq!(names(&laid(400.0, &l)), own, "too narrow for any");
    l.set_width("cc", Some(600.0));
    for w in [0.0, 50.0, 300.0, 700.0, 1100.0, 1600.0] {
        let cols = laid(w, &l);
        assert!(cols.iter().all(|c| c.2 > c.1), "{w}: {cols:?}");
        assert!(cols.windows(2).all(|p| p[0].2 == p[1].1), "{w}: {cols:?}");
    }
}
