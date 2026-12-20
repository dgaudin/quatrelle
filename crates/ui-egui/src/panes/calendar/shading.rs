// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The hours off work shaded, as Outlook's calendar has them: down each day's column of the Day,
//! Work week and Week views, and across the rows of the Schedule view and of the Scheduling
//! Assistant, the stretches outside someone's work time (the user's own, or a colleague's as
//! their server gave it, in their zone) drawn darker than those inside it.

use quatrelle_engine::model::pim::work_hours::{merged, outside};

use super::*;

/// Where a day's column isn't worked: the column's hours drawn from `top`, the day starting at
/// `day_start` (local midnight, Unix seconds), `work` the stretches worked. Within the hours
/// drawn, as the appointments are placed (seconds from the day's start).
pub(crate) fn off_rects(hours: &Hours, top: f32, column: Rect, day_start: i64, work: &[(i64, i64)]) -> Vec<Rect> {
    let (from, to) = (day_start.saturating_add(hours.from), day_start.saturating_add(hours.to));
    outside(&merged(work.to_vec()), from, to)
        .into_iter()
        .map(|(a, b)| Rect::from_x_y_ranges(column.x_range(), hours.y(top, a - day_start)..=hours.y(top, b - day_start)).intersect(column))
        .filter(|r| r.height() > 0.0)
        .collect()
}

/// Where a lane of hours across isn't worked between `from` and `to`, `x_of` placing an instant
/// along it.
pub(crate) fn off_across(lane: Rect, from: i64, to: i64, work: &[(i64, i64)], x_of: impl Fn(i64) -> f32) -> Vec<Rect> {
    outside(&merged(work.to_vec()), from, to)
        .into_iter()
        .map(|(a, b)| Rect::from_x_y_ranges(x_of(a)..=x_of(b), lane.y_range()).intersect(lane))
        .filter(|r| r.width() > 0.0)
        .collect()
}

/// The shade of the hours off: the hovered row's colour, lighter, so the half hour under the
/// pointer still shows over it.
pub(crate) fn off_color(t: &Tokens) -> Color32 {
    t.hover_row.gamma_multiply(0.6)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hours off a column: before and after the stretch worked, within the hours drawn; none
    /// past them, a day not worked shaded whole.
    #[test]
    fn a_column_is_shaded_outside_the_hours_worked() {
        let hours = Hours::DAY;
        let column = Rect::from_min_size(pos2(100.0, 0.0), vec2(80.0, hours.height()));
        let day = 20_000 * 86_400;
        let off = off_rects(&hours, 0.0, column, day, &[(day + 8 * 3600, day + 17 * 3600)]);
        assert_eq!(off.len(), 2);
        assert_eq!((off[0].min.y, off[0].max.y), (0.0, hours.y(0.0, 8 * 3600)));
        assert_eq!((off[1].min.y, off[1].max.y), (hours.y(0.0, 17 * 3600), column.max.y));
        assert!(off.iter().all(|r| r.x_range() == column.x_range()));
        assert_eq!(off_rects(&hours, 0.0, column, day, &[]), [column], "a day off: all of it");
        assert!(off_rects(&hours, 0.0, column, day, &[(day - 86_400, day + 2 * 86_400)]).is_empty(), "worked all day");
        // Out of order, overlapping: the same.
        let twice = off_rects(&hours, 0.0, column, day, &[(day + 12 * 3600, day + 17 * 3600), (day + 8 * 3600, day + 13 * 3600)]);
        assert_eq!(twice, off);
        let lane = Rect::from_min_size(pos2(0.0, 10.0), vec2(240.0, 20.0));
        let across = off_across(lane, day, day + 86_400, &[(day + 8 * 3600, day + 17 * 3600)], |t| (t - day) as f32 / 360.0);
        assert_eq!(across.iter().map(|r| (r.min.x, r.max.x)).collect::<Vec<_>>(), [(0.0, 80.0), (170.0, 240.0)]);
    }
}
