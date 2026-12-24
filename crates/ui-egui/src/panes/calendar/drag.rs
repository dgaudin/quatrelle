// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Appointments dragged to another time, as Outlook's calendar has it: a chip's body moves it
//! (the day from where the pointer is, the time snapped to the quarter hour; in the month and
//! the all-day strip, to another day as long as it was; in the Schedule view, along its row),
//! its bottom edge changes when it ends and its top edge when it starts (in the Schedule view
//! its right and left edges: upstream issue #318; the edges show a grip on the chip pointed
//! at), a ghost shows where it would land, Esc lets go, and letting go asks the engine to move it —
//! after asking the user what Outlook asks: one occurrence or the whole series, and whether
//! the guests of a meeting they organize hear of it ([`crate::dialogs::MoveForm`]).
//!
//! What can't be dragged starts no drag: an appointment in a read-only calendar, or a meeting
//! someone else organizes ([`AgendaItem::movable`]).

use super::*;

/// The grain a dragged time snaps to at most (Outlook's quarter hour; a finer time scale's line
/// where it's finer: [`Hours::snap`]).
#[cfg(test)]
const SNAP: i64 = 900;

/// A drag in progress.
#[derive(Clone, Debug)]
pub struct Drag {
    pub item: AgendaItem,
    /// An edge is dragged: the bottom one changes only the end, the top one (`top`) only the
    /// start.
    pub resize: bool,
    pub top: bool,
    /// Seconds from the item's start to where it was taken hold of, so it keeps its place under
    /// the pointer.
    pub grab: i64,
    /// Where it's going, in the item's own times, once the pointer has said.
    pub to: Option<(i64, i64)>,
}

/// Where chips are drawn, to work out where the pointer puts one.
pub(super) enum Area<'a> {
    /// The hours of the Day and Week views: the grid, where the chip's pane starts, a day's
    /// width, the days shown (a column each, in order: a work week's may skip some), and the
    /// hours drawn.
    Hours { grid: Rect, pane_x: f32, cw: f32, days: &'a [i64], hours: Hours },
    /// The all-day strip above them: by day only.
    Strip { rect: Rect, x0: f32, cw: f32, days: &'a [i64] },
    /// The month's cells: the heading's height, a cell's size, the first day shown.
    Month { area: Rect, head: f32, cw: f32, rh: f32, day0: i64 },
    /// A row of the Schedule view: where its hours start and an hour's width, the hours drawn,
    /// the day shown, the band its appointments are drawn in, and the part of the rows seen.
    Schedule { x0: f32, hour_w: f32, hours: Hours, day: i64, band: Rect, seen: Rect },
}

/// The time at `x` across the Schedule view's hours (`x0` where they start), in seconds from
/// midnight, kept within the day before and the day after.
fn secs_across(x0: f32, hour_w: f32, hours: &Hours, x: f32) -> i64 {
    (hours.from as f32 + (x - x0) / hour_w.max(1.0) * 3600.0).clamp(-86_400.0, 2.0 * 86_400.0) as i64
}

fn snap(secs: i64, grain: i64) -> i64 {
    let grain = grain.max(1);
    (secs as f64 / grain as f64).round() as i64 * grain
}

/// The day of column `i` of `days`.
fn day_in(days: &[i64], i: i64) -> Option<i64> {
    usize::try_from(i).ok().and_then(|i| days.get(i)).copied()
}

/// The column of `days` that holds `day`.
fn column_of(days: &[i64], day: i64) -> Option<i64> {
    days.iter().position(|d| *d == day).and_then(|i| i64::try_from(i).ok())
}

impl Area<'_> {
    /// The day under `p` (none outside the days shown).
    fn day_at(&self, p: egui::Pos2) -> Option<i64> {
        let col = |x0: f32, cw: f32, days: i64| {
            let i = ((p.x - x0) / cw).floor();
            (i >= 0.0 && (i as i64) < days).then_some(i as i64)
        };
        let count = |days: &[i64]| i64::try_from(days.len()).unwrap_or(0);
        match self {
            Area::Hours { grid, pane_x, cw, days, .. } => day_in(days, col(grid.min.x + pane_x, *cw, count(days))?),
            Area::Strip { x0, cw, days, .. } => day_in(days, col(*x0, *cw, count(days))?),
            Area::Month { area, head, cw, rh, day0 } => {
                let i = col(area.min.x, *cw, 7)?;
                let i = if crate::i18n::current().rtl() { 6 - i } else { i };
                let w = ((p.y - area.min.y - head) / rh).floor();
                (0.0..6.0).contains(&w).then(|| day0 + (w as i64) * 7 + i)
            }
            Area::Schedule { day, .. } => Some(*day),
        }
    }

    /// Where the item lands with the pointer at `p`: its new start and end.
    fn target(&self, p: egui::Pos2, d: &Drag, s: &Session) -> Option<(i64, i64)> {
        let it = &d.item;
        match self {
            Area::Hours { grid, hours, .. } => {
                let day = self.day_at(p)?;
                let secs = hours.secs_at(grid.min.y, p.y).clamp(-86_400, 2 * 86_400);
                let grain = hours.snap();
                // Bounded with max/min, not clamp: a chip near midnight has bounds the wrong way
                // round (one starting at 23:50 ends after the day), and clamp panics on those.
                let own = day_of(it.start, s);
                let at = |day: i64, secs: i64, now: i64| super::hours::instant_from(s, day, snap(secs, grain).clamp(0, 86_400), now);
                if d.resize && d.top {
                    Some((at(own, secs, it.start).min(it.end - grain), it.end))
                } else if d.resize {
                    Some((it.start, at(own, secs, it.end).max(it.start + grain)))
                } else {
                    let len = (it.end - it.start).clamp(grain, 86_400);
                    let start = at(day, snap(secs - d.grab, grain).clamp(0, 86_400 - len), it.start);
                    Some((start, start + len))
                }
            }
            Area::Strip { x0, cw, days, .. } if d.resize => {
                // An edge dragged along the strip: the day it's over (the nearest one past the
                // ends), whole days, never less than the one day the chip keeps.
                let last_col = i64::try_from(days.len()).unwrap_or(1).saturating_sub(1).max(0);
                let at = day_in(days, (((p.x - x0) / cw).floor() as i64).clamp(0, last_col))?;
                let (first, last) = (day_of(it.start, s), day_of(it.end.max(it.start + 1) - 1, s));
                // Whole days: an all-day event's are midnights, a longer timed one keeps its times.
                let (new_first, new_last) = if d.top { (at.min(last), last) } else { (first, at.max(first)) };
                let start = if it.all_day { s.local_midnight(new_first) } else { super::hours::days_after(s, it.start, new_first - first) };
                let end = if it.all_day { s.local_midnight(new_last + 1) } else { super::hours::days_after(s, it.end, new_last - last) };
                Some((start, end))
            }
            Area::Strip { .. } | Area::Month { .. } => {
                let day = self.day_at(p)?;
                let shift = day - day_of(it.start, s);
                let on = |t: i64| super::hours::days_after(s, t, shift);
                Some((on(it.start), on(it.end)))
            }
            Area::Schedule { x0, hour_w, hours, day, .. } => {
                // The hours across, as the Day view's down: the right edge the end, the left one
                // the start, the body along the row, within its day.
                let secs = secs_across(*x0, *hour_w, hours, p.x);
                let grain = hours.snap();
                let at = |secs: i64, now: i64| super::hours::instant_from(s, *day, snap(secs, grain).clamp(0, 86_400), now);
                if d.resize && d.top {
                    Some((at(secs, it.start).min(it.end - grain), it.end))
                } else if d.resize {
                    Some((it.start, at(secs, it.end).max(it.start + grain)))
                } else {
                    let len = (it.end - it.start).clamp(grain, 86_400);
                    let start = at(snap(secs - d.grab, grain).clamp(0, 86_400 - len), it.start);
                    Some((start, start + len))
                }
            }
        }
    }

    /// The ghost: where the item would land, in its colour, with its new time (or its name).
    fn ghost(&self, ui: &Ui, t: &Tokens, s: &Session, d: &Drag, start: i64, end: i64) {
        let c = item_color(&d.item, t);
        let fill = c.gamma_multiply(if t.dark { 0.5 } else { 0.35 });
        let stroke = egui::Stroke::new(1.5, c);
        let painter = ui.painter();
        match self {
            Area::Hours { grid, pane_x, cw, days, hours } => {
                let day = day_of(start, s);
                let Some(i) = column_of(days, day) else { return };
                let y = |time: i64| hours.y(grid.min.y, super::hours::clock_secs(s, day, time).min(86_400));
                let x = grid.min.x + pane_x + cw * i as f32;
                let r = Rect::from_min_max(pos2(x + 3.0, y(start) + 1.0), pos2(x + cw - 3.0, y(end).max(y(start) + 4.0) - 1.0));
                painter.rect(r, 4.0, fill, stroke, egui::StrokeKind::Inside);
                let label = format!("{} – {}", hm(start, s), hm(end, s));
                painter.with_clip_rect(r).text(r.min + vec2(6.0, 2.0), Align2::LEFT_TOP, label, theme::bold(12.0), t.text);
            }
            Area::Strip { rect, x0, cw, days } => {
                let Some((a, b)) = super::days::span_columns(days, day_of(start, s), day_of(end.max(start + 1) - 1, s)) else { return };
                let r = Rect::from_min_size(pos2(x0 + cw * a as f32 + 2.0, rect.min.y + 3.0), vec2(cw * (b - a + 1) as f32 - 4.0, 18.0));
                painter.rect(r, 4.0, fill, stroke, egui::StrokeKind::Inside);
                painter.with_clip_rect(r).text(r.min + vec2(6.0, 2.0), Align2::LEFT_TOP, title(&d.item), theme::regular(12.0), t.text);
            }
            Area::Month { area, head, cw, rh, day0 } => {
                let day = day_of(start, s);
                if day < *day0 || day >= day0 + 42 {
                    return;
                }
                let (w, i) = ((day - day0).div_euclid(7), (day - day0).rem_euclid(7));
                let cell = Rect::from_min_size(pos2(super::day_x(*area, *cw, i), area.min.y + head + rh * w as f32), vec2(*cw, *rh));
                painter.rect_stroke(cell.shrink(1.0), 0.0, egui::Stroke::new(2.0, t.accent), egui::StrokeKind::Inside);
                // As tall as the month's boxes, its line in the middle.
                let r = Rect::from_min_size(cell.min + vec2(3.0, 24.0), vec2(cw - 6.0, super::month_chip(painter.ctx()).0));
                painter.rect(r, 4.0, fill, stroke, egui::StrokeKind::Inside);
                let text = if d.item.all_day { title(&d.item) } else { format!("{} {}", hm(start, s), title(&d.item)) };
                painter.with_clip_rect(r).text(r.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, text, theme::regular(12.0), t.text);
            }
            Area::Schedule { x0, hour_w, hours, day, band, seen } => {
                let x = |time: i64| x0 + ((super::hours::clock_secs(s, *day, time) - hours.from) as f32 / 3600.0) * hour_w;
                let r = Rect::from_min_max(pos2(x(start), band.min.y), pos2(x(end).max(x(start) + 3.0), band.max.y));
                // On the pane's colour first: the appointment's own title doesn't show through.
                let painter = ui.painter_at(*seen);
                painter.rect_filled(r, 3.0, t.surface);
                painter.rect(r, 3.0, fill, stroke, egui::StrokeKind::Inside);
                let label = format!("{} – {}", hm(start, s), hm(end, s));
                painter.with_clip_rect(r.intersect(*seen)).text(
                    r.left_center() + vec2(6.0, 0.0),
                    Align2::LEFT_CENTER,
                    label,
                    theme::bold(12.0),
                    t.text,
                );
            }
        }
    }
}

/// Where a chip's bottom edge is taken hold of to change when the appointment ends.
fn handle_rect(rect: Rect) -> Rect {
    Rect::from_min_max(pos2(rect.min.x, (rect.max.y - 7.0).max(rect.min.y + 4.0)), rect.max)
}

/// Where its top edge is taken hold of to change when it starts: none on a chip too short to
/// have both and still a body to move it by.
fn top_rect(rect: Rect) -> Option<Rect> {
    (rect.height() >= 26.0).then(|| Rect::from_min_max(rect.min, pos2(rect.max.x, rect.min.y + 6.0)))
}

/// Where a chip of the all-day strip is taken hold of by its right edge to change its last day,
/// and by its left one (`left`) its first.
fn side_rect(rect: Rect, left: bool) -> Rect {
    let w = (rect.width() / 3.0).clamp(2.0, 6.0);
    if left { Rect::from_min_max(rect.min, pos2(rect.min.x + w, rect.max.y)) } else { Rect::from_min_max(pos2(rect.max.x - w, rect.min.y), rect.max) }
}

/// After a chip is drawn: a drag of it started, followed, or ended (`resp`: the chip's).
#[allow(clippy::too_many_arguments)]
pub(super) fn chip(
    ui: &mut Ui,
    st: &mut UiState,
    s: &Session,
    resp: &egui::Response,
    rect: Rect,
    item: &AgendaItem,
    area: &Area,
    acts: &mut Vec<Action>,
) {
    if !item.movable {
        return;
    }
    let same = |d: &Drag| d.item.uid == item.uid && d.item.occurrence == item.occurrence && d.item.start == item.start;
    // The edges, in the hours: the bottom one dragged, the end moves and the start stays; the top
    // one, the start moves and the end stays.
    let edge = |r: Rect, name: &str, cursor| ui.interact(r, resp.id.with(name), Sense::drag()).on_hover_cursor(cursor);
    let down = egui::CursorIcon::ResizeVertical;
    // In the all-day strip, the right edge changes the last day and the left one the first (none
    // where the chip runs on past the days shown).
    let (handle, top_handle) = match area {
        Area::Hours { .. } => (Some(edge(handle_rect(rect), "resize", down)), top_rect(rect).map(|r| edge(r, "resize-top", down))),
        // In the Schedule view, the right edge changes the end and the left one the start: its
        // own ends only, seen, on a box wide enough to keep a body to move it by (not where
        // the hours drawn cut it).
        Area::Schedule { hours, day, seen, .. } => {
            let (from, to) = super::hours::clock_span(s, *day, item.start, item.end);
            let side = egui::CursorIcon::ResizeHorizontal;
            let end = |left: bool, own: bool| {
                let r = side_rect(rect, left);
                (own && rect.width() >= 18.0 && seen.contains_rect(r)).then(|| edge(r, if left { "resize-top" } else { "resize" }, side))
            };
            (end(false, to <= hours.to), end(true, from >= hours.from))
        }
        Area::Strip { days, .. } => {
            let (first, last) = (day_of(item.start, s), day_of(item.end.max(item.start + 1) - 1, s));
            let side = egui::CursorIcon::ResizeHorizontal;
            (
                days.last().is_some_and(|d| last <= *d).then(|| edge(side_rect(rect, false), "resize", side)),
                days.first().is_some_and(|d| first >= *d).then(|| edge(side_rect(rect, true), "resize-top", side)),
            )
        }
        _ => (None, None),
    };
    // A grip on each edge of the chip pointed at, so it's seen that they can be taken hold of.
    if (handle.is_some() || top_handle.is_some())
        && st.cal_drag.is_none()
        && (resp.hovered() || handle.as_ref().is_some_and(|h| h.hovered()) || top_handle.as_ref().is_some_and(|h| h.hovered()))
    {
        let grip = st.tokens.text.gamma_multiply(0.55);
        if matches!(area, Area::Strip { .. } | Area::Schedule { .. }) {
            let bar = |x: f32| Rect::from_center_size(pos2(x, rect.center().y), vec2(3.0, 10.0_f32.min(rect.height() - 4.0).max(4.0)));
            if handle.is_some() {
                ui.painter().rect_filled(bar(rect.max.x - 3.0), 1.5, grip);
            }
            if top_handle.is_some() {
                ui.painter().rect_filled(bar(rect.min.x + 3.0), 1.5, grip);
            }
        } else {
            let bar = |y: f32| Rect::from_center_size(pos2(rect.center().x, y), vec2(18.0_f32.min(rect.width() - 8.0).max(4.0), 3.0));
            ui.painter().rect_filled(bar(rect.max.y - 3.0), 1.5, grip);
            if top_handle.is_some() {
                ui.painter().rect_filled(bar(rect.min.y + 3.0), 1.5, grip);
            }
        }
    }
    // Taken hold of with the left button only: the right one opens its menu.
    let left = egui::PointerButton::Primary;
    let top = top_handle.as_ref().is_some_and(|h| h.drag_started_by(left));
    let resize = top || handle.as_ref().is_some_and(|h| h.drag_started_by(left));
    if (resp.drag_started_by(left) || resize) && st.cal_drag.is_none() {
        // Where it was taken hold of: the press, not where the pointer is once the drag is
        // decided (it has moved by then).
        let at = ui.input(|i| i.pointer.press_origin()).or_else(|| resp.interact_pointer_pos());
        let grab = match (area, at) {
            (Area::Hours { grid, hours, .. }, Some(p)) => {
                hours.secs_at(grid.min.y, p.y).clamp(-86_400, 2 * 86_400) - super::hours::clock_secs(s, day_of(item.start, s), item.start)
            }
            (Area::Schedule { x0, hour_w, hours, day, .. }, Some(p)) => {
                secs_across(*x0, *hour_w, hours, p.x) - super::hours::clock_secs(s, *day, item.start)
            }
            _ => 0,
        };
        st.cal_drag = Some(Drag { item: item.clone(), resize, top, grab, to: None });
    }
    if !st.cal_drag.as_ref().is_some_and(same) {
        return;
    }
    if ui.input(|i| i.key_pressed(Key::Escape)) {
        st.cal_drag = None;
        return;
    }
    let pointer = ui.input(|i| i.pointer.latest_pos());
    if let (Some(d), Some(p)) = (st.cal_drag.as_mut(), pointer) {
        d.to = area.target(p, d, s);
        let sideways = matches!(area, Area::Strip { .. } | Area::Schedule { .. });
        ui.ctx().set_cursor_icon(match (d.resize, sideways) {
            (true, true) => egui::CursorIcon::ResizeHorizontal,
            (true, false) => egui::CursorIcon::ResizeVertical,
            _ => egui::CursorIcon::Grabbing,
        });
    }
    // Let go: moved, when it went anywhere.
    let released = resp.drag_stopped()
        || handle.as_ref().is_some_and(|h| h.drag_stopped())
        || top_handle.as_ref().is_some_and(|h| h.drag_stopped())
        || !ui.input(|i| i.pointer.primary_down());
    if released
        && let Some(d) = st.cal_drag.take()
        && let Some((start, end)) = d.to
        && (start, end) != (d.item.start, d.item.end)
    {
        commit(s, &d.item, start, end, acts);
    }
}

/// The ghost of what's being dragged over an area, for the pane (`col`) the item is drawn in.
pub(super) fn paint(ui: &Ui, st: &UiState, s: &Session, t: &Tokens, area: &Area, col: usize, col_of: &dyn Fn(&AgendaItem) -> usize) {
    let Some(d) = st.cal_drag.as_ref() else { return };
    let Some((start, end)) = d.to else { return };
    if col_of(&d.item) != col {
        return;
    }
    // Only the area the item was taken from draws it: an all-day item never lands in the
    // hours, a timed one never in the strip.
    let fits = match area {
        Area::Hours { .. } => !d.item.all_day && d.item.end - d.item.start < 86_400,
        Area::Strip { .. } => d.item.all_day || d.item.end - d.item.start >= 86_400,
        Area::Month { .. } => true,
        Area::Schedule { .. } => !d.item.all_day,
    };
    if fits {
        area.ghost(ui, t, s, d, start, end);
    }
}

/// Ask the engine to move it: at once when nothing needs asking; else after Outlook's
/// questions (one occurrence or the series; the guests told or not).
fn commit(s: &Session, item: &AgendaItem, start: i64, end: i64, acts: &mut Vec<Action>) {
    // All-day events keep their days as UTC midnights.
    let (start, end) = if item.all_day { (s.clock.local(start), s.clock.local(end)) } else { (start, end) };
    let copy = crate::pim_dialogs::EventCopy::of(item);
    if !item.recurring && !item.organized {
        acts.push(Action::Run("event.move", copy.named(json!({"uid": item.uid, "start": start, "end": end}))));
        return;
    }
    let graph = s.account(&item.account).is_some_and(|a| a.config.graph.is_some());
    acts.push(Action::Dialog(Dialog::MoveEvent(Box::new(crate::dialogs::MoveForm {
        uid: item.uid.clone(),
        summary: item.summary.clone(),
        occurrence: item.occurrence,
        recurring: item.recurring,
        occurrence_allowed: s.occurrence_moves(&item.account),
        start,
        end,
        meeting: item.organized,
        quiet_allowed: !graph,
        this_occurrence: None,
        error: None,
        copy,
    }))));
}

#[cfg(test)]
mod edge_tests {
    use super::*;

    /// An edge of an appointment near midnight dragged (one starting at 23:50 ends the next
    /// day): the bounds are the wrong way round, which `clamp` panicked on.
    #[test]
    fn edges_dragged_near_midnight_stay_in_bounds() {
        let noon = 1_800_000_000 - 1_800_000_000 % 86_400 + 12 * 3600;
        let s = Session::open(None, quatrelle_engine::model::dates::Clock::new(noon, 0));
        let midnight = s.local_midnight(day_of(noon, &s));
        let start = midnight + 23 * 3600 + 50 * 60;
        let item = AgendaItem { start, end: start + 1800, movable: true, ..Default::default() };
        let grid = Rect::from_min_size(pos2(0.0, 0.0), vec2(700.0, 24.0 * HOUR));
        let shown = [day_of(start, &s)];
        let area = Area::Hours { grid, pane_x: 0.0, cw: 700.0, days: &shown, hours: Hours::DAY };
        let drag = |top: bool| Drag { item: item.clone(), resize: true, top, grab: 0, to: None };
        // The bottom edge anywhere: it still ends a quarter hour after it starts, at least.
        for y in [0.0, 12.0 * HOUR, 24.0 * HOUR - 1.0] {
            let (a, b) = area.target(pos2(10.0, y), &drag(false), &s).unwrap();
            assert_eq!(a, start);
            assert!(b >= start + SNAP, "{y}: {b}");
        }
        // The top edge: starts at the day's first hour at the earliest, its last at the latest
        // (still before it ends).
        let (a, b) = area.target(pos2(10.0, 0.0), &drag(true), &s).unwrap();
        assert_eq!((a, b), (midnight, start + 1800));
        let (a, b) = area.target(pos2(10.0, 24.0 * HOUR - 1.0), &drag(true), &s).unwrap();
        assert_eq!((a, b), (midnight + 86_400, start + 1800));
    }

    /// In the Schedule view, the pointer anywhere along the row (far off either side, or no
    /// number at all): the appointment stays within its day, as long as it was, and an end
    /// dragged never passes the other.
    #[test]
    fn the_schedule_views_drags_stay_in_the_day() {
        let noon = 1_800_000_000 - 1_800_000_000 % 86_400 + 12 * 3600;
        let s = Session::open(None, quatrelle_engine::model::dates::Clock::new(noon, 0));
        let day = day_of(noon, &s);
        let midnight = s.local_midnight(day);
        let item = AgendaItem { start: midnight + 10 * 3600, end: midnight + 11 * 3600, movable: true, ..Default::default() };
        let band = Rect::from_min_size(pos2(0.0, 0.0), vec2(2400.0, 30.0));
        let area = Area::Schedule { x0: 0.0, hour_w: 100.0, hours: Hours::DAY, day, band, seen: band };
        let drag = |resize: bool, top: bool| Drag { item: item.clone(), resize, top, grab: 1800, to: None };
        for x in [f32::MIN, -1e9, -10.0, 0.0, 1050.0, 2399.0, 1e9, f32::MAX, f32::NAN] {
            let p = pos2(x, 10.0);
            let (a, b) = area.target(p, &drag(false, false), &s).unwrap();
            assert!(a >= midnight && b <= midnight + 86_400 && b - a == 3600, "{x}: {a} {b}");
            let (a, b) = area.target(p, &drag(true, false), &s).unwrap();
            assert!(a == item.start && b >= a + SNAP && b <= midnight + 86_400, "{x}: {a} {b}");
            let (a, b) = area.target(p, &drag(true, true), &s).unwrap();
            assert!(b == item.end && a >= midnight && a <= b - SNAP, "{x}: {a} {b}");
        }
        // An hour on from 10:30, where it was taken hold of: 11:00 to 12:00.
        assert_eq!(area.target(pos2(1150.0, 10.0), &drag(false, false), &s), Some((midnight + 11 * 3600, midnight + 12 * 3600)));
    }

    /// Dragged to a day past a change of the clocks (Paris goes back an hour on 25 October 2026), an
    /// appointment keeps its hour, and a whole day is the day it's dropped on, not the one before.
    #[test]
    fn a_change_of_the_clocks_between_two_days_moves_nothing_by_an_hour() {
        let mut clock = quatrelle_engine::model::dates::Clock::new(1_792_000_000, 0);
        clock.zone = quatrelle_engine::model::zone::Zone::named("Europe/Paris");
        let s = Session::open(None, clock);
        // Thursday 22 to Wednesday 28 October.
        let day0 = quatrelle_engine::model::dates::days_from_civil(2026, 10, 22);
        let days: Vec<i64> = (day0..day0 + 7).collect();
        let area = Area::Strip { x0: 0.0, cw: 100.0, days: &days, rect: Rect::from_min_size(pos2(0.0, 0.0), vec2(700.0, 40.0)) };
        let at = |day: i64, h: i64| super::super::hours::instant(&s, day, h * 3600);
        let drag = |start: i64, end: i64, all_day: bool, resize: bool| Drag {
            item: AgendaItem { start, end, all_day, movable: true, ..Default::default() },
            resize,
            top: false,
            grab: 0,
            to: None,
        };
        let on = |n: f32| pos2(n * 100.0 + 50.0, 10.0);
        assert_eq!(area.target(on(5.0), &drag(at(day0, 9), at(day0, 10), false, false), &s), Some((at(day0 + 5, 9), at(day0 + 5, 10))));
        assert_eq!(area.target(on(5.0), &drag(at(day0, 0), at(day0 + 1, 0), true, false), &s), Some((at(day0 + 5, 0), at(day0 + 6, 0))));
        // One of two days, its last day dragged past the change: it still ends at ten.
        assert_eq!(area.target(on(5.0), &drag(at(day0, 9), at(day0 + 1, 10), false, true), &s), Some((at(day0, 9), at(day0 + 5, 10))));
    }

    /// On the night the clocks go back (Paris, 25 October 2026), two o'clock comes twice: an edge of an
    /// appointment of the second one, or its body, dragged within that hour stays in it, down the hours as
    /// across the Schedule view. It went to the first, an hour before: the end jumped to a quarter of an hour
    /// after the start, whatever the drag, and the start an hour back.
    #[test]
    fn an_appointment_of_the_hour_that_comes_twice_stays_in_its_own() {
        let mut clock = quatrelle_engine::model::dates::Clock::new(1_792_000_000, 0);
        clock.zone = quatrelle_engine::model::zone::Zone::named("Europe/Paris");
        let s = Session::open(None, clock);
        let day = quatrelle_engine::model::dates::days_from_civil(2026, 10, 25);
        let shown = [day];
        let band = Rect::from_min_size(pos2(0.0, 0.0), vec2(2400.0, 24.0 * HOUR));
        let down = Area::Hours { grid: band, pane_x: 0.0, cw: 2400.0, days: &shown, hours: Hours::DAY };
        let across = Area::Schedule { x0: 0.0, hour_w: 100.0, hours: Hours::DAY, day, band, seen: band };
        let first = |min: i64| super::super::hours::instant(&s, day, 2 * 3600 + min * 60);
        let second = |min: i64| first(0) + 3600 + min * 60;
        let to = |from: i64, till: i64, edge: Option<bool>, min: i64| {
            let d = Drag {
                item: AgendaItem { start: from, end: till, movable: true, ..Default::default() },
                resize: edge.is_some(),
                top: edge == Some(true),
                grab: 0,
                to: None,
            };
            let at = 2.0 + min as f32 / 60.0;
            let got = [&down, &across].map(|area| area.target(pos2(at * 100.0, at * HOUR), &d, &s).unwrap());
            assert_eq!(got[0], got[1], "one way in both views");
            got[0]
        };
        assert_eq!(to(second(15), second(45), Some(false), 60), (second(15), second(60)));
        assert_eq!(to(second(0), second(45), Some(false), 30), (second(0), second(30)));
        assert_eq!(to(second(15), second(45), Some(true), 30), (second(30), second(45)));
        assert_eq!(to(second(15), second(45), None, 30), (second(30), second(60)));
        // From three o'clock back into the hour before it, that is the second.
        assert_eq!(to(second(75), second(120), Some(true), 45), (second(45), second(120)));
        // Those of the first stay in it, and one that spans both ends where its end was.
        assert_eq!(to(first(0), first(30), Some(false), 45), (first(0), first(45)));
        assert_eq!(to(first(15), first(45), Some(true), 30), (first(30), first(45)));
        assert_eq!(to(first(0), second(30), Some(false), 45), (first(0), second(45)));
        // Past the other edge, a quarter of an hour is left.
        assert_eq!(to(second(30), second(45), Some(false), 0), (second(30), second(45)));
        assert_eq!(to(second(15), second(30), Some(true), 45), (second(15), second(30)));
    }
}
