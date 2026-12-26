// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The message list as a table, as Outlook's: its columns (dragged wider or narrower, kept
//! with the settings), their headings that sort it, and its rows.

use quatrelle_engine::ListLook;

use super::*;

mod header;
mod row;
pub(crate) use header::column_name;
pub(super) use header::{columns_menu, table_header};
pub(super) use row::{added_text, preview_shown, table_row};

/// The table's headings, and its date headings.
pub(super) const TABLE_HEADER_H: f32 = 24.0;
pub(super) const TABLE_HEADING_H: f32 = 24.0;

/// A table row: one line, or two with the preview under the sender and subject.
pub(super) fn table_row_height(s: &Session) -> f32 {
    if s.prefs.show_preview && !s.prefs.compact { 40.0 } else { 26.0 }
}

/// The table's columns, as Outlook's: importance, attachment, sender (recipients in Sent),
/// subject, received, size, categories, flag; then those added.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Col {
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
    /// Those added when asked (Choose columns): everyone it's to and copied to, when it was
    /// sent, the folder and the account it's in, how private it is, the day its follow-up is due
    /// and when it expires.
    To,
    Cc,
    Sent,
    Folder,
    Account,
    Sensitivity,
    Due,
    Expires,
}

impl Col {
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
            Col::To => "to",
            Col::Cc => "cc",
            Col::Sent => "sent",
            Col::Folder => "folder",
            Col::Account => "account",
            Col::Sensitivity => "sensitivity",
            Col::Due => "due",
            Col::Expires => "expires",
        }
    }

    const ALL: [Col; 18] = [
        Col::Check,
        Col::Importance,
        Col::Icon,
        Col::Attach,
        Col::Who,
        Col::Subject,
        Col::Received,
        Col::Size,
        Col::Categories,
        Col::Flag,
        Col::To,
        Col::Cc,
        Col::Sent,
        Col::Folder,
        Col::Account,
        Col::Sensitivity,
        Col::Due,
        Col::Expires,
    ];

    pub(crate) fn from_code(code: &str) -> Option<Col> {
        Col::ALL.into_iter().find(|c| c.code() == code)
    }

    /// One added when asked, the first to go when the list is narrow.
    fn is_added(self) -> bool {
        quatrelle_engine::ADDED_COLUMNS.contains(&self.code())
    }

    /// A narrow column of a mark (no line between two of them, as Outlook's).
    fn is_mark(self) -> bool {
        matches!(self, Col::Check | Col::Importance | Col::Icon | Col::Attach | Col::Flag)
    }

    /// Its width when it's neither the sender nor the subject (which share what the others
    /// leave): the marks' fixed, the others' as `dragged` or their own; `None` for a column a
    /// list of `width` leaves out (size under 620 points, categories under 760).
    fn fixed(self, width: f32, dragged: impl Fn(Col) -> Option<f32>) -> Option<f32> {
        let own = match self {
            Col::Check => return Some(24.0),
            Col::Importance => return Some(18.0),
            Col::Icon | Col::Attach => return Some(20.0),
            Col::Flag => return Some(26.0),
            Col::Who | Col::Subject => return None,
            Col::Size if width < 620.0 => return None,
            Col::Categories if width < 760.0 => return None,
            Col::Received | Col::Sent | Col::Expires => 156.0,
            Col::Size => 64.0,
            Col::Categories => 110.0,
            Col::To | Col::Cc => 140.0,
            Col::Folder | Col::Account => 120.0,
            Col::Sensitivity | Col::Due => 100.0,
        };
        Some(dragged(self).unwrap_or(own))
    }
}

/// The room the sender and the subject keep: a column added goes, in a narrow list, before they
/// have less.
const TEXT_ROOM: f32 = 200.0;

/// Each column's span from the row's left edge, in the order they stand (#358), those left out
/// aside (the checkboxes when not `check`): the marks and the dates fixed (or as wide as they
/// were dragged; `dragging`: the one being dragged now), the sender and subject sharing the
/// rest. When the list is narrow the size and the categories go first, and those added, the last
/// first.
pub(super) fn columns(width: f32, look: &ListLook, check: bool, dragging: Option<(Col, f32)>) -> Vec<(Col, f32, f32)> {
    let dragged = |c: Col| match dragging {
        Some((d, w)) if d == c => Some(w),
        _ => look.widths.get(c.code()).map(|w| f32::from(*w)),
    };
    let mut laid: Vec<(Col, f32)> = look
        .columns()
        .into_iter()
        .filter(|code| if *code == "checkboxes" { check } else { look.shows(code) })
        .filter_map(Col::from_code)
        .filter_map(|c| match c {
            Col::Who | Col::Subject => Some((c, 0.0)),
            _ => c.fixed(width, dragged).map(|w| (c, w)),
        })
        .collect();
    // After a margin; the sender and the subject share what the others leave.
    let left = |laid: &[(Col, f32)]| width - 8.0 - laid.iter().map(|c| c.1).sum::<f32>() - 6.0;
    while left(&laid) < TEXT_ROOM {
        let Some(last) = laid.iter().rposition(|c| c.0.is_added()) else { break };
        laid.remove(last);
    }
    let rest = left(&laid).max(120.0);
    // The subject keeps 80 points whatever the sender's width, and has it all without a sender.
    let who = match laid.iter().any(|c| c.0 == Col::Who) {
        true => dragged(Col::Who).unwrap_or((rest * 0.34).clamp(90.0, 260.0)).min((rest - 80.0).max(60.0)),
        false => 0.0,
    };
    let mut out = Vec::with_capacity(laid.len());
    let mut x = 8.0;
    for (c, w) in laid {
        let cw = match c {
            Col::Who => who,
            Col::Subject => rest - who,
            _ => w,
        };
        out.push((c, x, x + cw));
        x += cw;
    }
    out
}

/// Whether the sender's column names the recipients: in Sent and the like, unless a column of
/// its own does.
pub(super) fn who_is_to(cols: &[(Col, f32, f32)], sent_view: bool) -> bool {
    sent_view && !cols.iter().any(|c| c.0 == Col::To)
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
        Col::To => Some(A::To),
        Col::Cc => Some(A::Cc),
        Col::Sent => Some(A::Sent),
        Col::Folder => Some(A::Folder),
        Col::Account => Some(A::Account),
        Col::Sensitivity => Some(A::Sensitivity),
        Col::Due => Some(A::Due),
        Col::Expires => Some(A::Expires),
        Col::Icon | Col::Check => None,
    }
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
mod column_tests;
