// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The Schedule view (Calendar › Home › Arrange, View › Arrangement): each calendar shown, or each
//! member of the calendar group opened, a row, the day shown across them: a column for each step
//! of the time scale, the hours its owner works lighter (a colleague's or a room's as their
//! server gave them, in their zone; the user's own otherwise), the whole day or only the working
//! hours as the Day view draws them. A row whose appointments are here shows them in their colour, with their
//! subject where it fits and how they take the time in the strip at their left (a colleague's
//! private one: only that); a colleague's whose calendar isn't here, the free/busy its server
//! gives, asked by `calendar.schedule`, or why there's none. A click on free time selects it on
//! its row, a drag a stretch of it; a double click there (or Enter, or New meeting) prepares a
//! meeting at that time with whose row it is invited (nothing goes before its own Send); a
//! double click on an appointment opens it. The names stay at the left and the hours on top as
//! the rows scroll.

use egui::{Layout, Stroke};
use quatrelle_engine::model::pim::teams::one_line;
use quatrelle_engine::model::scheduling::BusyKind;
use quatrelle_engine::{Lane, RowSource, ScheduleRow};

use super::*;
use crate::pim_dialogs::scheduling::{colors as busy_colors, kind_label as busy_label};

/// The names' column, the hours' heading and a row.
const NAMES_W: f32 = 200.0;
const HEAD_H: f32 = 24.0;
const ROW_H: f32 = 34.0;
/// How wide a line of the time scale is drawn (a half hour at first), and the narrowest hour
/// (wider when the hours shown fill less than the pane).
const LINE_W: f32 = 36.0;
const HOUR_MIN_W: f32 = 48.0;
/// The band at the top of a row an all-day appointment takes.
const ALL_DAY_H: f32 = 6.0;
/// The legend's height under the rows, till it's measured (it wraps onto more lines in a narrow
/// window).
const LEGEND_H: f32 = 26.0;

/// The rows' scrolled area.
fn grid_id() -> egui::Id {
    egui::Id::unique("calendar-schedule-grid")
}

/// The free time of a calendar's row (fixed, so a test can find it).
pub(crate) fn lane_id(account: &str, calendar: &str) -> egui::Id {
    egui::Id::unique(("calendar-schedule-lane", account, calendar))
}

/// The hours across: where a time of the day is drawn, and the line of the scale under a point.
struct Across {
    hours: Hours,
    hour_w: f32,
    /// Where the hours start on screen.
    x0: f32,
}

impl Across {
    /// The hours shown and an hour's width in a pane `width` wide: the time scale's, or as
    /// wide as fills the pane when they're fewer than fill it (Only work hours; upstream issue
    /// #206: nine hours took half of it, and a group's meetings were a letter or two each).
    fn of(s: &Session, width: f32) -> (Hours, f32) {
        let hours = Hours::of(s);
        let scaled = (LINE_W * 60.0 / hours.scale.max(1) as f32).max(HOUR_MIN_W);
        let count = ((hours.to - hours.from) as f32 / 3600.0).max(1.0);
        (hours, scaled.max(((width - NAMES_W - 2.0) / count).floor()))
    }

    /// Where `secs` from midnight is drawn.
    fn x(&self, secs: i64) -> f32 {
        self.x0 + (secs - self.hours.from) as f32 / 3600.0 * self.hour_w
    }

    fn width(&self) -> f32 {
        (self.hours.to - self.hours.from) as f32 / 3600.0 * self.hour_w
    }

    /// The line under `x`, counted from midnight, within those drawn.
    fn line_at(&self, x: f32) -> i64 {
        let secs = self.hours.from + ((x - self.x0) / self.hour_w * 3600.0).floor() as i64;
        let (first, last) = self.hours.lines();
        secs.div_euclid(self.hours.line_secs().max(1)).clamp(first, last)
    }

    /// Where `start`..`end` (seconds from midnight) is drawn within the hours: none when it's
    /// empty; a thin mark at the edge when it's all before or after them (nothing is hidden).
    fn span(&self, start: i64, end: i64) -> Option<(f32, f32)> {
        if end <= start {
            return None;
        }
        if end <= self.hours.from {
            return Some((self.x(self.hours.from), self.x(self.hours.from) + 4.0));
        }
        if start >= self.hours.to {
            return Some((self.x(self.hours.to) - 4.0, self.x(self.hours.to)));
        }
        let (a, b) = (self.x(start.max(self.hours.from)), self.x(end.min(self.hours.to)));
        Some((a, b.max(a + 3.0)))
    }
}

/// `YYYY-MM-DD` of a local day.
fn date_code(day: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    format!("{y:04}-{m:02}-{d:02}")
}

/// A row's name: its calendar's, on one line.
fn row_name(row: &ScheduleRow) -> String {
    if row.calendar == quatrelle_engine::model::pim::LOCAL { tl!("Calendar").to_string() } else { one_line(&row.name) }
}

/// The view, under the calendar's heading: whose time the rows show, the rows, the legend.
pub(super) fn schedule(s: &Session, st: &mut UiState, ui: &mut Ui, items: &[AgendaItem], day: i64, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let (rows, more) = s.schedule_rows();
    let (from, to) = (s.local_midnight(day), s.local_midnight(day.saturating_add(1)));
    // What isn't known for the day yet is asked for, once (the engine marks it as asked): the
    // free/busy of the rows whose appointments aren't here, the work hours of the owners of those
    // shared with the user.
    if rows.iter().any(|r| matches!(s.schedule_lane(r, from, to), Lane::NotAsked) || s.owner_unasked(r, from, to)) {
        acts.push(Action::Run("calendar.schedule", json!({"date": date_code(day)})));
    }
    egui::Frame::new().inner_margin(Margin { left: 14, right: 14, top: 0, bottom: 6 }).show(ui, |ui| bar(s, &t, ui, &rows, more, day, acts));
    if rows.is_empty() {
        ui.add_space(30.0);
        ui.vertical_centered(|ui| ui.label(RichText::new(tl!("Show a calendar, or open a calendar group, to see its day here")).color(t.dim)));
        return;
    }
    // The legend's room kept under the rows, as tall as it was drawn the frame before (with the
    // space before it): it went under the status bar.
    let legend_id = egui::Id::unique("schedule-legend-h");
    let legend_h = ui.ctx().data(|d| d.get_temp::<f32>(legend_id)).unwrap_or(LEGEND_H);
    let room = vec2(ui.available_width(), (ui.available_height() - legend_h).max(ROW_H * 2.0));
    ui.allocate_ui_with_layout(room, Layout::top_down(egui::Align::Min), |ui| grid(s, st, ui, &rows, items, day, acts));
    let drawn = legend(ui, &t) + ui.spacing().item_spacing.y;
    if (drawn - legend_h).abs() > 0.5 {
        ui.ctx().data_mut(|d| d.insert_temp(legend_id, drawn));
        ui.ctx().request_repaint();
    }
}

/// Whose time the rows show (the calendars shown, or a calendar group's members), the
/// free/busy asked again, and how many rows aren't drawn.
fn bar(s: &Session, t: &Tokens, ui: &mut Ui, rows: &[ScheduleRow], more: usize, day: i64, acts: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        let groups = s.schedule_groups();
        let several = groups.iter().any(|(a, _)| groups.first().is_some_and(|(b, _)| a != b));
        let label = |account: &str, group: &str| match s.account(account) {
            Some(a) if several => format!("{} ({})", one_line(group), a.config.email),
            _ => one_line(group),
        };
        let open = s.schedule_group();
        let current = open.map_or_else(|| tl!("Calendars shown").to_string(), |(a, g)| label(a, g));
        egui::ComboBox::from_id_salt("calendar-schedule-rows")
            .selected_text(current)
            .show_ui(ui, |ui| {
                if ui.selectable_label(open.is_none(), tl!("Calendars shown")).clicked() {
                    acts.push(Action::Run("calendar.schedule", json!({"group": null})));
                }
                for (a, g) in &groups {
                    let on = open.is_some_and(|(x, y)| x == a && y.eq_ignore_ascii_case(g));
                    if ui.selectable_label(on, label(a, g)).clicked() {
                        acts.push(Action::Run("calendar.schedule", json!({"group": g, "account": a})));
                    }
                }
            })
            .response
            .on_hover_text(tl!("Whose time the rows show"));
        if rows.iter().any(|r| r.source == RowSource::FreeBusy)
            && ui.button(tl!("Refresh")).on_hover_text(tl!("Ask the servers again when everyone is busy")).clicked()
        {
            acts.push(Action::Run("calendar.schedule", json!({"date": date_code(day), "refresh": true})));
        }
        if more > 0 {
            ui.label(RichText::new(tf!("{n} more not shown", n = more)).color(t.faint));
        }
    });
}

/// The rows, scrolled both ways under the hours' heading, beside the names.
fn grid(s: &Session, st: &mut UiState, ui: &mut Ui, rows: &[ScheduleRow], items: &[AgendaItem], day: i64, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let (hours, hour_w) = Across::of(s, ui.available_width());
    let mut area = egui::ScrollArea::both().id_salt(grid_id()).auto_shrink(false);
    // Opened on the working day, and again once the time scale or the hours drawn change.
    let opened = egui::Id::unique("calendar-schedule-opened");
    let shape = (hours.scale, hours.from, hours.to);
    if ui.ctx().data(|d| d.get_temp::<(i64, i64, i64)>(opened)) != Some(shape) {
        let start = (i64::from(s.prefs.calendar_look.work_hours().0) * 60 - 1800).max(hours.from);
        area = area.horizontal_scroll_offset((start - hours.from) as f32 / 3600.0 * hour_w).vertical_scroll_offset(0.0);
        ui.ctx().data_mut(|d| d.insert_temp(opened, shape));
    }
    area.show_viewport(ui, |ui, _| {
        let across_w = (hours.to - hours.from) as f32 / 3600.0 * hour_w;
        let size = vec2((NAMES_W + across_w).max(ui.available_width()), HEAD_H + ROW_H * rows.len() as f32);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let clip = ui.clip_rect();
        let across = Across { hours, hour_w, x0: rect.min.x + NAMES_W };
        // The part of the hours seen: right of the names, under the heading.
        let seen = Rect::from_min_max(pos2(clip.min.x + NAMES_W, clip.min.y + HEAD_H), clip.max);
        let (from, to) = (s.local_midnight(day), s.local_midnight(day.saturating_add(1)));
        for (i, row) in rows.iter().enumerate() {
            let y0 = rect.min.y + HEAD_H + ROW_H * i as f32;
            let lane = Rect::from_min_max(pos2(across.x0, y0), pos2(across.x0 + across.width(), y0 + ROW_H));
            if lane.max.y < seen.min.y || lane.min.y > seen.max.y {
                continue;
            }
            background(ui, s, &t, &across, lane, row, day, seen);
            let lane_now = s.schedule_lane(row, from, to);
            // On a colleague's busy time, its own hint (what and when: a plain block says
            // nothing else), not the free time's under it.
            let on_busy = match &lane_now {
                Lane::Busy(slots) => ui.ctx().pointer_hover_pos().is_some_and(|p| lane.contains(p) && busy_at(s, &across, slots, day, p.x)),
                _ => false,
            };
            free_time(ui, s, st, &across, lane.intersect(seen), row, day, !on_busy, acts);
            selection(ui, st, &t, &across, lane, row, day, seen);
            match lane_now {
                Lane::Events => {
                    // Dragged along the row, or by an edge (upstream issue #318).
                    let band = Rect::from_min_max(pos2(lane.min.x, lane.min.y + ALL_DAY_H + 2.0), pos2(lane.max.x, lane.max.y - 3.0));
                    let area = drag::Area::Schedule { x0: across.x0, hour_w: across.hour_w, hours: across.hours, day, band, seen };
                    let mine = |it: &AgendaItem| it.account == row.account && it.calendar == row.calendar;
                    for item in items.iter().filter(|it| mine(it)) {
                        appointment(ui, s, st, &across, lane, seen, item, row, day, &area, acts);
                    }
                    drag::paint(ui, st, s, &t, &area, i, &|it| if mine(it) { i } else { usize::MAX });
                }
                Lane::Busy(slots) => busy(ui, s, &t, &across, lane, seen, slots, row, day),
                other => said(ui, &t, lane, seen, &other, row),
            }
            ui.painter_at(seen).line_segment([pos2(lane.min.x, lane.max.y), lane.right_bottom()], Stroke::new(1.0, t.border));
        }
        scale_lines(ui, &t, &across, rect, seen);
        now_line(ui, s, &t, &across, day, seen);
        heading(ui, &t, &across, clip);
        names(ui, &t, rows, rect.min.y, clip);
    });
}

/// A row's hours: lighter where its owner works (the user's own hours; a colleague's or a room's
/// as their server gave them, in their zone), the hours off shaded.
#[allow(clippy::too_many_arguments)]
fn background(ui: &Ui, s: &Session, t: &Tokens, across: &Across, lane: Rect, row: &ScheduleRow, day: i64, seen: Rect) {
    let p = ui.painter_at(seen);
    p.rect_filled(lane, 0.0, t.hover_row);
    for (start, end) in s.row_work_spans(row, s.local_midnight(day), s.local_midnight(day.saturating_add(1))) {
        let (a, b) = hours::clock_span(s, day, start, end);
        let r = Rect::from_min_max(pos2(across.x(a), lane.min.y), pos2(across.x(b), lane.max.y));
        p.rect_filled(r.intersect(lane), 0.0, t.surface);
    }
}

/// The free time of a row: a click selects the line under it, a drag the stretch from the one
/// pressed, a double click prepares a meeting over what's selected, a right click offers it.
#[allow(clippy::too_many_arguments)]
fn free_time(
    ui: &mut Ui,
    s: &Session,
    st: &mut UiState,
    across: &Across,
    hit: Rect,
    row: &ScheduleRow,
    day: i64,
    hint: bool,
    acts: &mut Vec<Action>,
) {
    if hit.width() <= 0.0 || hit.height() <= 0.0 {
        return;
    }
    let resp = ui.interact(hit, lane_id(&row.account, &row.calendar), Sense::click_and_drag());
    let picked = matches!(&st.cal_pick, Some(Pick::Lane { account, calendar, .. }) if *account == row.account && *calendar == row.calendar);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::GridCell, true, picked, format!("{}, {}", row.name, super::long_date(day))));
    let here = |p: &Option<Pick>| matches!(p, Some(Pick::Lane { day: d, account, calendar, .. }) if *d == day && *account == row.account && *calendar == row.calendar);
    let inside = |p: &Option<Pick>, line: i64| {
        matches!(p, Some(Pick::Lane { first, last, .. }) if line >= (*first).min(*last) && line <= (*first).max(*last)) && here(p)
    };
    let one = |line: i64| Pick::Lane { day, first: line, last: line, account: row.account.clone(), calendar: row.calendar.clone() };
    if let Some(pos) = resp.interact_pointer_pos() {
        let line = across.line_at(pos.x);
        if resp.drag_started_by(egui::PointerButton::Primary) {
            st.cal_pick = Some(one(line));
        } else if resp.dragged_by(egui::PointerButton::Primary) && here(&st.cal_pick) {
            if let Some(Pick::Lane { last, .. }) = &mut st.cal_pick {
                *last = line;
            }
        } else if (resp.clicked() || resp.secondary_clicked() || resp.double_clicked()) && !inside(&st.cal_pick, line) {
            st.cal_pick = Some(one(line));
        }
    }
    if resp.double_clicked() {
        acts.extend(pick::new_meeting(s, st.cal_pick.as_ref()));
    }
    let tip = if row.own || !row.email.contains('@') {
        tl!("Double-click to prepare a meeting").to_string()
    } else {
        tf!("Double-click to prepare a meeting with {name}", name = row_name(row))
    };
    let resp = if hint { resp.on_hover_text(tip) } else { resp };
    let pick = st.cal_pick.clone();
    resp.context_menu(|ui| menu::selection_menu(ui, s, pick.as_ref(), acts));
}

/// The free time selected on this row, under what's drawn on it.
#[allow(clippy::too_many_arguments)]
fn selection(ui: &Ui, st: &UiState, t: &Tokens, across: &Across, lane: Rect, row: &ScheduleRow, day: i64, seen: Rect) {
    let Some(Pick::Lane { day: d, first, last, account, calendar }) = &st.cal_pick else { return };
    if *d != day || *account != row.account || *calendar != row.calendar {
        return;
    }
    let step = across.hours.line_secs();
    let (a, b) = ((*first).min(*last), (*first).max(*last));
    let r = Rect::from_min_max(pos2(across.x(a * step), lane.min.y + 1.0), pos2(across.x((b + 1) * step), lane.max.y - 1.0));
    let p = ui.painter_at(seen);
    p.rect_filled(r, 2.0, t.accent_soft);
    p.rect_stroke(r, 2.0, Stroke::new(1.0, t.accent), egui::StrokeKind::Inside);
}

/// How the strip at an appointment's left is drawn, by how it takes the time.
fn kind_strip(kind: BusyKind) -> StripLook {
    match kind {
        BusyKind::Busy => StripLook::Solid,
        BusyKind::Tentative => StripLook::Hatched,
        BusyKind::OutOfOffice => StripLook::Purple,
        BusyKind::WorkingElsewhere => StripLook::Dotted,
        BusyKind::Free | BusyKind::NoData => StripLook::Hollow,
    }
}

/// One of the row's appointments: in its colour, its subject where it fits (a colleague's
/// private one says only how it takes their time, and doesn't open); a click selects it, a
/// double click opens it, a right click opens its menu; an all-day one is a band at the top.
/// One the user can move, within the day, is dragged along the row or by its ends (`area`).
#[allow(clippy::too_many_arguments)]
fn appointment(
    ui: &mut Ui,
    s: &Session,
    st: &mut UiState,
    across: &Across,
    lane: Rect,
    seen: Rect,
    item: &AgendaItem,
    row: &ScheduleRow,
    day: i64,
    area: &drag::Area,
    acts: &mut Vec<Action>,
) {
    let t = st.tokens;
    let (a, b) = hours::clock_span(s, day, item.start, item.end);
    let Some((x0, x1)) = across.span(a, b) else { return };
    let rect = if item.all_day {
        Rect::from_min_max(pos2(x0, lane.min.y + 1.0), pos2(x1, lane.min.y + ALL_DAY_H))
    } else {
        Rect::from_min_max(pos2(x0, lane.min.y + ALL_DAY_H + 2.0), pos2(x1, lane.max.y - 3.0))
    };
    let secret = item.private && !row.own;
    let kind = quatrelle_engine::busy_kind(item);
    let c = item_color(item, &t);
    let picked = st.cal_pick.as_ref().is_some_and(|p| p.is(item));
    let hollow = matches!(kind, BusyKind::Tentative | BusyKind::Free);
    let fill = if hollow { t.surface } else { c.gamma_multiply(if t.dark { 0.35 } else { 0.18 }) };
    let stroke = if picked { Stroke::new(2.0, pick::outline(c, &t)) } else { Stroke::new(if hollow { 1.0 } else { 0.0 }, c) };
    let p = ui.painter_at(seen);
    if item.all_day {
        p.rect(rect, 2.0, if hollow { t.surface } else { c }, Stroke::new(1.0, c), egui::StrokeKind::Inside);
    } else {
        p.rect(rect, 3.0, fill, stroke, egui::StrokeKind::Inside);
        strip(&p, &t, Rect::from_min_size(rect.min, vec2(STRIP.min(rect.width()), rect.height())), c, kind_strip(kind));
        let text = if secret { tl!(busy_label(kind)).to_string() } else { title(item) };
        let room = rect.width() - TEXT_X - 3.0;
        // Where not even the first word fits, an event still shows as much of it as fits, cut
        // with "…" (upstream #382); a colleague's time taken (busy(), below) stays a plain block.
        let mut shown = whole_words(ui, &text, room);
        if shown.is_empty() {
            shown = cut_word(ui, &text, room).unwrap_or_default();
        }
        if !shown.is_empty() {
            let galley = ui.painter().layout_no_wrap(shown, theme::regular(12.0), t.text);
            p.with_clip_rect(rect.intersect(seen)).galley(pos2(rect.min.x + TEXT_X, rect.center().y - galley.size().y / 2.0), galley, t.text);
        }
    }
    let hit = rect.intersect(seen);
    if hit.width() <= 0.0 || hit.height() <= 0.0 {
        return;
    }
    // What can be dragged: the user's own (not a calendar that can't be changed, nor a meeting
    // someone else organizes), with its details shown, within the day, not an all-day band.
    let draggable =
        item.movable && !secret && !item.all_day && item.start >= s.local_midnight(day) && item.end <= s.local_midnight(day.saturating_add(1));
    let resp = ui.interact(hit, chip_id(item).with("schedule"), if draggable { Sense::click_and_drag() } else { Sense::click() });
    // A colleague's private one isn't selected (Enter would open it), opened, nor given a menu.
    if secret {
        let when = format!("{} – {}", hm(item.start, s), hm(item.end, s));
        resp.on_hover_text(format!("{}\n{when}", tl!(busy_label(kind))));
        return;
    }
    super::said(&resp, s, item, st.cal_pick.as_ref().is_some_and(|p| p.is(item)));
    if resp.clicked() || resp.secondary_clicked() || resp.double_clicked() {
        st.cal_pick = Some(Pick::of(item));
    }
    if resp.double_clicked() {
        acts.extend(open(s, item));
    }
    if draggable {
        drag::chip(ui, st, s, &resp, rect, item, area, acts);
    }
    if !ui.input(|i| i.pointer.primary_down()) && !resp.context_menu_opened() {
        hover_card(&resp, s, &t, item);
    }
    resp.context_menu(|ui| menu::menu(ui, s, item, acts));
}

/// The row's free/busy, as its server gave it: each stretch in the colour of how it's taken, its
/// subject where the server gave one and it fits.
#[allow(clippy::too_many_arguments)]
fn busy(
    ui: &mut Ui,
    s: &Session,
    t: &Tokens,
    across: &Across,
    lane: Rect,
    seen: Rect,
    slots: &[quatrelle_engine::model::scheduling::BusySlot],
    row: &ScheduleRow,
    day: i64,
) {
    let p = ui.painter_at(seen);
    for (n, slot) in slots.iter().enumerate() {
        if slot.kind == BusyKind::Free {
            continue;
        }
        let (a, b) = hours::clock_span(s, day, slot.start, slot.end);
        let Some((x0, x1)) = across.span(a, b) else { continue };
        let rect = Rect::from_min_max(pos2(x0, lane.min.y + ALL_DAY_H + 2.0), pos2(x1, lane.max.y - 3.0));
        let (fill, edge) = busy_colors(slot.kind, t);
        p.rect_filled(rect, 2.0, fill);
        p.rect_stroke(rect, 2.0, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        let ink = if matches!(slot.kind, BusyKind::Busy | BusyKind::OutOfOffice) { t.on_accent } else { t.text };
        let shown = whole_words(ui, &slot.subject, rect.width() - 8.0);
        if !shown.is_empty() {
            let galley = ui.painter().layout_no_wrap(shown, theme::regular(12.0), ink);
            p.with_clip_rect(rect.intersect(seen)).galley(pos2(rect.min.x + 4.0, rect.center().y - galley.size().y / 2.0), galley, ink);
        }
        let hit = rect.intersect(seen);
        if hit.width() > 0.0 && hit.height() > 0.0 {
            let what = if slot.subject.is_empty() {
                tl!(busy_label(slot.kind)).to_string()
            } else {
                format!("{} · {}", slot.subject, tl!(busy_label(slot.kind)))
            };
            let when = format!("{} – {}", hm(slot.start, s), hm(slot.end, s));
            ui.interact(hit, lane_id(&row.account, &row.calendar).with(("busy", n)), Sense::hover()).on_hover_text(format!("{what}\n{when}"));
        }
    }
}

/// Whether `x` is on one of a row's busy times of `day` (`slots`, from its server).
fn busy_at(s: &Session, across: &Across, slots: &[quatrelle_engine::model::scheduling::BusySlot], day: i64, x: f32) -> bool {
    slots
        .iter()
        .filter(|slot| slot.kind != BusyKind::Free)
        .map(|slot| hours::clock_span(s, day, slot.start, slot.end))
        .any(|(a, b)| across.span(a, b).is_some_and(|(x0, x1)| (x0..=x1).contains(&x)))
}

/// `text` on a line `width` wide in whole words, with "…" after them when more is left; nothing
/// where not even its first word fits, the box then a plain block, its title and time on hover
/// (upstream issue #206: a group's meetings were cut to a letter or two, "З…" for Занят). An
/// event's box then falls back to [`cut_word`] (upstream #382).
fn whole_words(ui: &Ui, text: &str, width: f32) -> String {
    if width < 4.0 {
        return String::new();
    }
    let font = theme::regular(12.0);
    let fits = |line: &str| ui.painter().layout_no_wrap(line.to_string(), font.clone(), Color32::PLACEHOLDER).size().x <= width;
    quatrelle_engine::print::whole_words(text, 1, false, fits).into_iter().next().unwrap_or_default()
}

/// The fewest letters of a word cut short that are worth showing (upstream #382): fewer, as `З…`,
/// told nothing (#206).
const CUT_LETTERS: usize = 3;

/// As much of `text`'s first word as fits on a line `width` wide, with "…" after it, when that's
/// [`CUT_LETTERS`] letters at least; else nothing, the box staying a plain block. No more than
/// 200 letters are tried: a word of a thousand marks of no width would be laid out a thousand
/// times a frame.
fn cut_word(ui: &Ui, text: &str, width: f32) -> Option<String> {
    if width < 4.0 {
        return None;
    }
    let word = text.split_whitespace().next()?;
    let font = theme::regular(12.0);
    let fits = |line: &str| ui.painter().layout_no_wrap(line.to_string(), font.clone(), Color32::PLACEHOLDER).size().x <= width;
    let mut kept = String::new();
    let mut letters = 0;
    for c in word.chars().take(200) {
        kept.push(c);
        if !fits(&format!("{kept}…")) {
            kept.pop();
            break;
        }
        letters += 1;
    }
    (letters >= CUT_LETTERS).then(|| format!("{kept}…"))
}

/// A row with nothing to draw yet, or nothing at all: said across it (the reason under the
/// pointer for a refusal).
fn said(ui: &mut Ui, t: &Tokens, lane: Rect, seen: Rect, lane_now: &Lane<'_>, row: &ScheduleRow) {
    let text = match lane_now {
        Lane::NotAsked | Lane::Loading => tl!("Loading availability…"),
        Lane::Late => tl!("No answer from the server yet"),
        Lane::Failed(_) => tl!("No information"),
        Lane::CantAsk => tl!("This account can't ask its server who is free"),
        Lane::NoAddress => tl!("Whose calendar this is can't be told"),
        Lane::Events | Lane::Busy(_) => return,
    };
    let p = ui.painter_at(seen);
    let band = lane.shrink2(vec2(0.0, 5.0));
    p.rect_filled(band, 2.0, busy_colors(BusyKind::NoData, t).0);
    let x = lane.min.x.max(seen.min.x) + 8.0;
    p.text(pos2(x, band.center().y), Align2::LEFT_CENTER, text, theme::regular(11.5), t.dim);
    if let Lane::Failed(why) = lane_now {
        let hit = band.intersect(seen);
        if hit.width() > 0.0 && hit.height() > 0.0 && !why.is_empty() {
            ui.interact(hit, lane_id(&row.account, &row.calendar).with("why"), Sense::hover()).on_hover_text(*why);
        }
    }
}

/// A line down the rows at each step of the time scale, stronger at each hour.
fn scale_lines(ui: &Ui, t: &Tokens, across: &Across, rect: Rect, seen: Rect) {
    let p = ui.painter_at(seen);
    let (first, last) = across.hours.lines();
    let step = across.hours.line_secs();
    let per_hour = (3600 / step.max(1)).max(1);
    for l in first..=last + 1 {
        let x = across.x(l * step);
        if x < seen.min.x - 1.0 || x > seen.max.x + 1.0 {
            continue;
        }
        let ink = if l % per_hour == 0 { t.border } else { t.border.gamma_multiply(0.45) };
        p.line_segment([pos2(x, seen.min.y), pos2(x, rect.max.y)], Stroke::new(1.0, ink));
    }
}

/// Now, down the rows, on today.
fn now_line(ui: &Ui, s: &Session, t: &Tokens, across: &Across, day: i64, seen: Rect) {
    if day != today(s) {
        return;
    }
    let secs = hours::clock_secs(s, day, s.clock.now);
    if across.hours.shows(secs) {
        let x = across.x(secs);
        ui.painter_at(seen).line_segment([pos2(x, seen.min.y), pos2(x, seen.max.y)], Stroke::new(1.5, t.danger));
    }
}

/// The hours on top, as the rows scroll under them.
fn heading(ui: &Ui, t: &Tokens, across: &Across, clip: Rect) {
    let head = Rect::from_min_max(clip.min, pos2(clip.max.x, clip.min.y + HEAD_H));
    let p = ui.painter_at(head);
    p.rect_filled(head, 0.0, t.surface);
    let first = across.hours.from / 3600;
    let last = (across.hours.to / 3600).min(23);
    for h in first..=last {
        let x = across.x(h * 3600);
        if x > clip.max.x || x + across.hour_w < clip.min.x + NAMES_W {
            continue;
        }
        p.line_segment([pos2(x, head.max.y - 6.0), pos2(x, head.max.y)], Stroke::new(1.0, t.border));
        p.text(pos2(x + 4.0, head.center().y), Align2::LEFT_CENTER, format!("{h:02}:00"), theme::regular(11.0), t.faint);
    }
    p.line_segment([head.left_bottom(), head.right_bottom()], Stroke::new(1.0, t.border));
}

/// The rows' names at the left, as the hours scroll beside them: each calendar's colour, its
/// name, whose it is under the pointer.
fn names(ui: &mut Ui, t: &Tokens, rows: &[ScheduleRow], top: f32, clip: Rect) {
    let column = Rect::from_min_max(clip.min, pos2(clip.min.x + NAMES_W, clip.max.y));
    let p = ui.painter_at(column);
    p.rect_filled(column, 0.0, t.surface);
    let under_head = Rect::from_min_max(pos2(column.min.x, column.min.y + HEAD_H), column.max);
    let rows_p = ui.painter_at(under_head);
    for (i, row) in rows.iter().enumerate() {
        let r = Rect::from_min_size(pos2(column.min.x, top + HEAD_H + ROW_H * i as f32), vec2(NAMES_W, ROW_H));
        if r.max.y < under_head.min.y || r.min.y > under_head.max.y {
            continue;
        }
        let swatch = Rect::from_center_size(pos2(r.min.x + 14.0, r.center().y), vec2(10.0, 10.0));
        rows_p.rect_filled(swatch, 2.0, color(row.color, t));
        let galley = widgets::one_line(ui, &row_name(row), theme::regular(12.5), t.text, NAMES_W - 34.0);
        rows_p.galley(pos2(r.min.x + 26.0, r.center().y - galley.size().y / 2.0), galley, t.text);
        rows_p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, t.border));
        let hit = r.intersect(under_head);
        if hit.height() > 0.0 && !row.email.is_empty() {
            ui.interact(hit, egui::Id::unique(("calendar-schedule-who", &row.account, &row.calendar)), Sense::hover())
                .on_hover_text(row.email.as_str());
        }
    }
    p.line_segment([column.right_top(), column.right_bottom()], Stroke::new(1.0, t.border));
}

/// What the colours of a server's free/busy mean, and what a double click does; how tall it's
/// drawn.
fn legend(ui: &mut Ui, t: &Tokens) -> f32 {
    let shown = egui::Frame::new().inner_margin(Margin::symmetric(14, 4)).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            for kind in [BusyKind::Busy, BusyKind::Tentative, BusyKind::OutOfOffice, BusyKind::WorkingElsewhere, BusyKind::NoData] {
                let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                let (fill, edge) = busy_colors(kind, t);
                ui.painter().rect_filled(r, 2.0, fill);
                ui.painter().rect_stroke(r, 2.0, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
                ui.label(RichText::new(tl!(busy_label(kind))).color(t.dim).small());
                ui.add_space(6.0);
            }
            ui.label(RichText::new(tl!("A double click on free time prepares a meeting with that person")).color(t.faint).small());
        });
    });
    shown.response.rect.height()
}

/// The row a selection of free time is on and its start and end, while the Schedule view shows
/// it.
fn lane_shown(s: &Session, pick: &Pick) -> Option<(ScheduleRow, i64, i64)> {
    let Pick::Lane { day, first, last, account, calendar } = pick else { return None };
    if s.cal_mode != CalMode::Schedule || s.cal_days().0 != *day {
        return None;
    }
    let row = s.schedule_rows().0.into_iter().find(|r| r.account == *account && r.calendar == *calendar)?;
    let step = Hours::of(s).line_secs();
    let (a, b) = ((*first).min(*last), (*first).max(*last));
    Some((row, hours::instant(s, *day, a * step), hours::instant(s, *day, (b + 1) * step)))
}

/// A meeting over the free time selected on a row, in the row's account (its calendar when it's
/// the user's own), with whose row it is invited, or booked when it's a room's. Nothing is sent:
/// the form waits for its own Send.
pub(super) fn meeting(s: &Session, pick: &Pick) -> Option<Action> {
    let (row, start, end) = lane_shown(s, pick)?;
    let mut d = Dialog::new_event(s, Some(start));
    if let Dialog::Event(f) = &mut d {
        f.set_times(s, start, end);
        f.inviting = true;
        let own = row.own.then(|| f.calendars.iter().position(|(a, c, _)| *a == row.account && *c == row.calendar)).flatten();
        let same_account = f.calendars.get(f.calendar).is_some_and(|c| c.0 == row.account);
        let first_of_account = f.calendars.iter().position(|(a, _, _)| *a == row.account);
        if let Some(i) = own.or(if same_account { None } else { first_of_account }) {
            f.calendar = i;
        }
        if !row.own && row.email.contains('@') {
            if row.room {
                f.add_room(&row_name(&row), &row.email);
            } else {
                let guest = quatrelle_engine::model::EmailAddress { name: row_name(&row), email: row.email.clone() };
                f.guests = quatrelle_engine::model::addr::format_field(&[guest]);
            }
        }
    }
    Some(Action::Dialog(d))
}

/// What Ctrl+N opens over the free time selected on a row: an appointment there, in that
/// calendar when it's the user's own (else where a new one goes), inviting no one.
pub(super) fn event(s: &Session, pick: &Pick) -> Option<Action> {
    let (row, start, end) = lane_shown(s, pick)?;
    let own = row.own.then(|| (row.account.clone(), row.calendar.clone(), String::new(), 0));
    Some(days::new_event_in(s, start, end, false, own.as_ref()))
}
