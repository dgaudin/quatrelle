// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The Day, Work week, Week and Next 7 days views: the days in columns over the hours (each
//! calendar in a pane of its own when side by side), a line for each step of the time scale and
//! the whole day or only the working hours ([`Hours`]), the all-day events in a strip above (a
//! double click on a day's empty part of it adding an all-day event), the tasks due in one below
//! ([`super::daily_tasks`]), a click on an empty line selecting it, a drag selecting a stretch of
//! them and a double click adding an event over it ([`super::pick`]), appointments dragged to
//! another time ([`super::drag`]), and the hours off work shaded ([`super::shading`]). The days
//! are those the view shows, in order: a work week's may skip some (Monday, Wednesday and Friday
//! worked: three columns).

use quatrelle_engine::model::pim::shared_calendar_owner;
use quatrelle_engine::{RowSource, ScheduleRow};

use super::*;
use drag::Area;
use pick::StripDrag;

/// The columns of `days` (in order) that the local days `first` to `last` cover: from the first
/// shown on or after `first` to the last shown on or before `last`; none when no day of theirs is
/// shown.
pub(super) fn span_columns(days: &[i64], first: i64, last: i64) -> Option<(i64, i64)> {
    let a = days.iter().position(|d| *d >= first)?;
    let b = days.iter().rposition(|d| *d <= last)?;
    (a <= b).then(|| (i64::try_from(a).unwrap_or(0), i64::try_from(b).unwrap_or(0)))
}

/// A new event from `start` to `end`, in calendar `cal` (account, calendar id) when it can take
/// one; `inviting` as a meeting, else an appointment.
pub(super) fn new_event_in(s: &Session, start: i64, end: i64, inviting: bool, cal: Option<&(String, String, String, u8)>) -> Action {
    let mut d = Dialog::new_event(s, Some(start));
    if let Dialog::Event(f) = &mut d {
        f.set_times(s, start, end);
        f.inviting = inviting;
        if let Some((account, id, _, _)) = cal
            && let Some(i) = f.calendars.iter().position(|(a, c, _)| a == account && c == id)
        {
            f.calendar = i;
        }
    }
    Action::Dialog(d)
}

/// A new all-day event over the local days `first` to `last` included, in calendar `cal` when it
/// can take one; `inviting` as a meeting, else an appointment.
pub(super) fn new_all_day_in(s: &Session, first: i64, last: i64, inviting: bool, cal: Option<&(String, String, String, u8)>) -> Action {
    let mut d = Dialog::new_event(s, Some(s.local_midnight(first)));
    if let Dialog::Event(f) = &mut d {
        f.set_all_day_range(s, first, last);
        f.inviting = inviting;
        if let Some((account, id, _, _)) = cal
            && let Some(i) = f.calendars.iter().position(|(a, c, _)| a == account && c == id)
        {
            f.calendar = i;
        }
    }
    Action::Dialog(d)
}

/// The id of `day`'s part of the all-day strip in pane `pane` (the tests find it by this).
pub(crate) fn all_day_id(day: i64, pane: usize) -> egui::Id {
    egui::Id::unique(("calendar-all-day", day, pane))
}

/// The strip's label "All day" laid out to fit the gutter whatever the language: on up to two
/// lines within the gutter less a margin, in a smaller size (down to 9) when a word is still too
/// wide, then as small as it goes.
pub(super) fn strip_label(ui: &Ui, gutter: f32, color: Color32) -> std::sync::Arc<egui::Galley> {
    let text = tl!("All day").to_string();
    layout_label(ui.ctx(), &text, gutter - 8.0, color)
}

/// `text` wrapped within `width`: the first size from 11 down to 9 that makes it fit in two
/// lines, else the smallest.
pub(super) fn layout_label(ctx: &egui::Context, text: &str, width: f32, color: Color32) -> std::sync::Arc<egui::Galley> {
    let mut galley = None;
    for size in [11.0, 10.0, 9.0] {
        let job = egui::text::LayoutJob::simple(text.to_string(), theme::regular(size), color, width);
        let g = ctx.fonts_mut(|f| f.layout_job(job));
        let fits = g.rows.len() <= 2 && g.size().x <= width + 0.5;
        galley = Some(g);
        if fits {
            break;
        }
    }
    galley.unwrap_or_else(|| ctx.fonts_mut(|f| f.layout_no_wrap(text.to_string(), theme::regular(9.0), color)))
}

/// The space between calendars shown side by side.
const PANE_GAP: f32 = 10.0;

#[allow(clippy::too_many_arguments)]
pub(super) fn days(s: &Session, st: &mut UiState, ui: &mut Ui, items: &[AgendaItem], days: &[i64], acts: &mut Vec<Action>) {
    let t = st.tokens;
    let one = [s.cal_day()];
    let days = if days.is_empty() { &one[..] } else { days };
    let n = i64::try_from(days.len()).unwrap_or(1).max(1);
    // The day of column `i`.
    let day_in = |i: i64| usize::try_from(i).ok().and_then(|i| days.get(i)).copied();
    // The hours here, after a second time zone's when one is shown.
    let other = second_zone::Column::of(s, days);
    let gutter = 52.0 + other.as_ref().map_or(0.0, |_| second_zone::WIDTH);
    let now = today(s);
    let full = ui.available_rect_before_wrap();
    // Side by side (Outlook's): each calendar shown a pane of its own, its days in it, under a
    // heading in its colour.
    let cals: Vec<(String, String, String, u8)> = if s.prefs.calendars_side_by_side { s.shown_calendars() } else { Vec::new() };
    let k = if cals.len() > 1 { cals.len() } else { 1 };
    let gaps = PANE_GAP * (k - 1) as f32;
    let pane = ((full.width() - gutter - 16.0 - gaps) / k as f32).max(40.0 * n as f32);
    let cw = pane / n as f32;
    let col_of = |it: &AgendaItem| if k > 1 { cals.iter().position(|(a, c, _, _)| *a == it.account && *c == it.calendar).unwrap_or(0) } else { 0 };
    // Where calendar `j`'s pane starts, and day `i`'s column in it (from the left edge).
    let pane_x = |j: usize| gutter + (pane + PANE_GAP) * j as f32;
    let day_x = |i: i64, j: usize| pane_x(j) + cw * i as f32;
    let tint = |j: usize| cals.get(j).map(|(_, _, _, c)| color(*c, &t));
    // The calendars' headings: the name on its colour, × to hide it.
    if k > 1 {
        let (names, _) = ui.allocate_exact_size(vec2(full.width(), 24.0), Sense::hover());
        for (j, (account, id, name, c)) in cals.iter().enumerate() {
            let r = Rect::from_min_size(pos2(names.min.x + pane_x(j), names.min.y), vec2(pane, 24.0)).shrink2(vec2(0.0, 1.0));
            ui.painter().rect_filled(r, 3.0, color(*c, &t).gamma_multiply(if t.dark { 0.45 } else { 0.3 }));
            let label = if id == quatrelle_engine::model::pim::LOCAL { tl!("Calendar").to_string() } else { name.clone() };
            ui.painter().with_clip_rect(r.shrink2(vec2(6.0, 0.0)).with_max_x(r.max.x - 24.0)).text(
                pos2(r.min.x + 8.0, r.center().y),
                Align2::LEFT_CENTER,
                label.clone(),
                theme::bold(12.0),
                t.text,
            );
            let x = Rect::from_center_size(pos2(r.max.x - 12.0, r.center().y), vec2(18.0, 18.0));
            let resp = ui.interact(x, ui.scope_id().with(("hide-calendar", account, id)), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(x, 3.0, t.hover);
            }
            icons::paint(ui.painter(), x.shrink(4.0), Icon::Close, if resp.hovered() { t.text } else { t.dim });
            if resp.on_hover_text(tf!("Hide {calendar}", calendar = label)).clicked() {
                acts.push(Action::Run("calendar.show", json!({"account": account, "calendar": id, "shown": false})));
            }
        }
    }
    // Day headings, in every pane, as Outlook's: the weekday, the date under it, at the column's
    // left; today's in the app colour with a bar over it.
    let (head, _) = ui.allocate_exact_size(vec2(full.width(), 44.0), Sense::hover());
    const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
    for j in 0..k {
        for (i, &d) in (0..).zip(days) {
            let x = head.min.x + day_x(i, j);
            let (_, _, dd) = civil_from_days(d);
            let wd = WEEKDAYS.get(((d + 3).rem_euclid(7)) as usize).copied().unwrap_or("");
            let today_col = d == now;
            if today_col {
                ui.painter().rect_filled(Rect::from_min_size(pos2(x + 1.0, head.min.y), vec2(cw - 2.0, 3.0)), 0.0, t.accent);
            }
            if i > 0 {
                ui.painter().line_segment([pos2(x, head.min.y + 6.0), pos2(x, head.max.y)], egui::Stroke::new(1.0, t.border));
            }
            let clip = ui.painter().with_clip_rect(Rect::from_x_y_ranges(x..=x + cw - 2.0, head.y_range()));
            clip.text(pos2(x + 8.0, head.min.y + 13.0), Align2::LEFT_CENTER, tl!(wd), theme::regular(12.5), if today_col { t.accent } else { t.dim });
            let font = if today_col { theme::bold(17.0) } else { theme::regular(17.0) };
            clip.text(pos2(x + 8.0, head.min.y + 32.0), Align2::LEFT_CENTER, dd.to_string(), font, if today_col { t.accent } else { t.text });
            // The second zone isn't as far off that day as its hours at the left have it.
            if let Some((other, shift)) = other.as_ref().and_then(|o| Some((o, o.shift(s, d)?))) {
                let r = Rect::from_x_y_ranges(x + 34.0..=x + cw - 6.0, head.min.y + 22.0..=head.max.y);
                other.note(ui, &t, r, &shift, (d, j));
            }
        }
    }
    if let Some(other) = &other {
        other.names(ui, s, &t, head, gutter);
    }
    // The calendar of pane `j`, when calendars are side by side.
    let pane_cal = |j: usize| cals.get(j).filter(|_| k > 1);
    // All-day events, across their days (in their calendar's pane), in a strip always shown: a
    // double click on a day's empty part of it adds an all-day event on that day, as Outlook's.
    let all_day: Vec<&AgendaItem> = items.iter().filter(|i| i.all_day || i.end - i.start >= 86_400).collect();
    {
        let mut lanes: Vec<Vec<(usize, i64, i64)>> = Vec::new();
        let mut placed: Vec<(usize, &AgendaItem)> = Vec::new();
        let columns = |it: &AgendaItem| span_columns(days, day_of(it.start, s), day_of(it.end.max(it.start + 1) - 1, s));
        for it in &all_day {
            // On no day shown (a day the work week skips): not drawn.
            let Some((a, b)) = columns(it) else { continue };
            let j = col_of(it);
            let lane = lanes.iter().position(|l| l.iter().all(|(pj, x, y)| *pj != j || b < *x || a > *y)).unwrap_or(lanes.len());
            if lane == lanes.len() {
                lanes.push(Vec::new());
            }
            if let Some(l) = lanes.get_mut(lane) {
                l.push((j, a, b));
            }
            placed.push((lane, it));
        }
        // The label first: it may take two lines, and the strip grows to hold them.
        let label = strip_label(ui, gutter, t.faint);
        let height = (20.0 * lanes.len().clamp(1, 4) as f32 + 6.0).max(label.size().y + 8.0);
        let (strip, _) = ui.allocate_exact_size(vec2(full.width(), height), Sense::hover());
        let gutter_box = Rect::from_min_max(strip.min, pos2(strip.min.x + gutter, strip.max.y));
        let at = pos2(strip.min.x + gutter - 6.0 - label.size().x, strip.center().y - label.size().y / 2.0);
        ui.painter().with_clip_rect(gutter_box).galley(at, label, t.faint);
        // Each day's part of the strip, under the chips (made first, so a chip over it takes the
        // pointer): lit under the pointer; a click selects the day, a drag selects the days it
        // goes over (in the pane where it began), a double click adds an all-day event over the
        // days selected (or on the day clicked) in that pane's calendar, as Outlook's.
        let sel = |st: &UiState, day: i64, j: usize| matches!(&st.cal_pick, Some(Pick::Strip { first, last, pane }) if *pane == j && day >= (*first).min(*last) && day <= (*first).max(*last));
        let day_at = |x: f32, j: usize| (((x - strip.min.x - pane_x(j)) / cw).floor() as i64).clamp(0, n - 1);
        for j in 0..k {
            for (i, &day) in (0..).zip(days) {
                let r = Rect::from_min_size(pos2(strip.min.x + day_x(i, j), strip.min.y), vec2(cw, strip.height()));
                let resp = ui.interact(r, all_day_id(day, j), Sense::click_and_drag());
                part_said(&resp, day, tl!("All day"), sel(st, day, j));
                if sel(st, day, j) {
                    ui.painter().rect_filled(r.shrink(1.0), 2.0, t.accent_soft);
                } else if resp.hovered() && st.cal_drag.is_none() && st.cal_strip_drag.is_none() {
                    ui.painter().rect_filled(r.shrink(1.0), 2.0, t.hover_row);
                }
                // Taken hold of on a day: the selection begins there, in this pane.
                if resp.drag_started_by(egui::PointerButton::Primary)
                    && st.cal_drag.is_none()
                    && st.cal_slot_drag.is_none()
                    && st.cal_strip_drag.is_none()
                {
                    st.cal_strip_drag = Some(StripDrag { pane: j, anchor: day });
                    st.cal_pick = Some(Pick::Strip { first: day, last: day, pane: j });
                }
                if resp.double_clicked() {
                    // Inside several days selected: over all of them; else that day alone.
                    let (first, last) = match &st.cal_pick {
                        Some(Pick::Strip { first, last, pane }) if *pane == j && first != last && sel(st, day, j) => {
                            ((*first).min(*last), (*first).max(*last))
                        }
                        _ => (day, day),
                    };
                    st.cal_pick = Some(Pick::Strip { first, last, pane: j });
                    acts.push(new_all_day_in(s, first, last, false, pane_cal(j)));
                } else if (resp.clicked() || resp.secondary_clicked()) && !sel(st, day, j) {
                    st.cal_pick = Some(Pick::Strip { first: day, last: day, pane: j });
                }
                let pick = st.cal_pick.clone();
                resp.context_menu(|ui| menu::selection_menu(ui, s, pick.as_ref(), acts));
            }
        }
        // The days dragged out: the other end follows the pointer, within the pane; Esc lets go
        // of it and the selection with it.
        if let Some(d) = st.cal_strip_drag {
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                st.cal_strip_drag = None;
                st.cal_pick = None;
            } else if !ui.input(|i| i.pointer.primary_down()) {
                st.cal_strip_drag = None;
            } else if let Some(p) = ui.input(|i| i.pointer.latest_pos())
                && let Some(day) = day_in(day_at(p.x, d.pane))
            {
                st.cal_pick = Some(Pick::Strip { first: d.anchor.min(day), last: d.anchor.max(day), pane: d.pane });
            }
        }
        for (lane, it) in placed.into_iter().filter(|(l, _)| *l < 4) {
            let Some((a, b)) = columns(it) else { continue };
            let r = Rect::from_min_size(
                pos2(strip.min.x + day_x(a, col_of(it)) + 2.0, strip.min.y + 3.0 + 20.0 * lane as f32),
                vec2(cw * (b - a + 1) as f32 - 4.0, 18.0),
            );
            let resp = chip(ui, s, st, r, it, &title(it), day_of(it.start, s), acts);
            // Dragged along the strip: another day, as long as it was.
            let area = Area::Strip { rect: strip, x0: strip.min.x + pane_x(col_of(it)), cw, days };
            drag::chip(ui, st, s, &resp, r, it, &area, acts);
        }
        for j in 0..k {
            drag::paint(ui, st, s, &t, &Area::Strip { rect: strip, x0: strip.min.x + pane_x(j), cw, days }, j, &col_of);
        }
    }
    let line = ui.available_rect_before_wrap();
    ui.painter().line_segment([line.left_top(), line.right_top()], egui::Stroke::new(1.0, t.border));
    let hours = Hours::of(s);
    // The tasks due under the days, in a strip of their own below the hours.
    let tasks = s.prefs.calendar_look.daily_tasks.then(|| daily_tasks::due(s, st, days));
    let below = tasks.as_ref().map_or(0.0, |by_day| daily_tasks::height(by_day));
    // The hours.
    let mut scroll = egui::ScrollArea::vertical().auto_shrink(false).id_salt(("calendar-hours", s.cal_mode == CalMode::Day));
    // Each view (day, week) opens on the working day the first time it's shown, and again once
    // the time scale or the hours drawn change (the same height is another time then).
    let view = usize::from(s.cal_mode == CalMode::Day);
    if st.cal_scrolled[view] != Some(hours) {
        scroll = scroll.vertical_scroll_offset(hours.opening(s));
        st.cal_scrolled[view] = Some(hours);
    }
    let room = vec2(full.width(), (ui.available_height() - below).max(HOUR));
    ui.allocate_ui_with_layout(room, egui::Layout::top_down(egui::Align::Min), |ui| {
        scroll.show(ui, |ui| {
            let (grid, _) = ui.allocate_exact_size(vec2(ui.available_width(), hours.height()), Sense::hover());
            // Each calendar's pane faintly in its colour.
            for j in 0..k {
                if let Some(c) = tint(j).filter(|_| k > 1) {
                    let r = Rect::from_min_size(pos2(grid.min.x + pane_x(j), grid.min.y), vec2(pane, grid.height()));
                    ui.painter().rect_filled(r, 0.0, c.gamma_multiply(if t.dark { 0.1 } else { 0.07 }));
                }
            }
            // The hours off work shaded, in each day's column: the user's own (in the zone they're
            // kept in), or in a colleague's pane, theirs as their server gave them with their
            // free/busy time (in their zone): asked of the account's server for the days shown,
            // once, while they aren't known.
            let first_day = days.first().copied().unwrap_or_else(|| s.cal_day());
            let last_day = days.last().copied().unwrap_or(first_day);
            let (start, end) = (s.local_midnight(first_day), s.local_midnight(last_day.saturating_add(1)));
            let shade = off_color(&t);
            let mut asking: std::collections::BTreeMap<&str, Vec<&str>> = std::collections::BTreeMap::new();
            for j in 0..k {
                let owner = pane_cal(j).and_then(|(account, id, _, _)| Some((account, id, shared_calendar_owner(id)?)));
                let work = match owner {
                    Some((account, id, email)) => {
                        // Asked as the Schedule view asks for the owner of a shared calendar's
                        // row: an address free/busy can be asked about (else refused, and asked
                        // again at every frame), whose hours aren't known nor asked yet.
                        let row = ScheduleRow {
                            account: account.clone(),
                            calendar: id.clone(),
                            name: String::new(),
                            color: 0,
                            email: email.to_string(),
                            own: false,
                            room: false,
                            source: RowSource::Events,
                        };
                        if s.owner_unasked(&row, start, end) {
                            asking.entry(account.as_str()).or_default().push(email);
                        }
                        s.row_work_spans(&row, start, end)
                    }
                    None => s.work_spans(start, end),
                };
                for (i, &day) in (0..).zip(days) {
                    let col = Rect::from_min_size(pos2(grid.min.x + day_x(i, j), grid.min.y), vec2(cw, grid.height()));
                    let work: Vec<(i64, i64)> = work.iter().map(|(a, b)| (hours::clock_secs(s, day, *a), hours::clock_secs(s, day, *b))).collect();
                    for r in shading::off_rects(&hours, grid.min.y, col, 0, &work) {
                        ui.painter().rect_filled(r, 0.0, shade);
                    }
                }
            }
            for (account, emails) in asking {
                acts.push(Action::Run("calendar.availability", json!({"account": account, "emails": emails, "from": start, "to": end})));
            }
            // A line each hour, its time beside it; a fainter one at each step of the scale between.
            let (first, last) = hours.lines();
            let per_hour = 3600 / hours.line_secs().max(1);
            for l in first..=last + 1 {
                let y = hours.line_y(grid.min.y, l);
                let whole = l % per_hour.max(1) == 0;
                let stroke = egui::Stroke::new(1.0, if whole { t.border } else { t.border.gamma_multiply(0.45) });
                for j in 0..k {
                    let x0 = grid.min.x + pane_x(j);
                    ui.painter().line_segment([pos2(x0, y), pos2(x0 + pane, y)], stroke);
                }
                let h = l / per_hour.max(1);
                if whole && l > first && h < 24 {
                    ui.painter().text(pos2(grid.min.x + gutter - 6.0, y), Align2::RIGHT_CENTER, format!("{h:02}:00"), theme::regular(11.0), t.faint);
                    if let Some(there) = other.as_ref().and_then(|o| o.hour(s, h * 3600)) {
                        let x = grid.min.x + second_zone::WIDTH - 4.0;
                        ui.painter().text(pos2(x, y), Align2::RIGHT_CENTER, there, theme::regular(11.0), t.faint);
                    }
                }
            }
            for j in 0..k {
                for i in 0..=n {
                    let x = grid.min.x + day_x(i, j);
                    ui.painter().line_segment([pos2(x, grid.min.y), pos2(x, grid.max.y)], egui::Stroke::new(1.0, t.border));
                }
            }
            // A click on an empty line selects it, a drag selects every line from the one pressed
            // to the one under the pointer, a double click adds an event over the stretch selected
            // (or over the line clicked) in that pane's calendar, as Outlook's. A line is a half
            // hour at first, as long as the time scale says.
            let half_at = |y: f32| hours.line_at(grid.min.y, y);
            let step = hours.line_secs();
            // Whether the stretch selected covers half hour `half` of `day` in pane `j`.
            let inside = |st: &UiState, day: i64, j: usize, half: i64| {
                matches!(&st.cal_pick, Some(Pick::Slot { day: d, half: f, last: l, pane: p })
                if *d == day && *p == j && half >= (*f).min(*l) && half <= (*f).max(*l))
            };
            for j in 0..k {
                for (i, &day) in (0..).zip(days) {
                    let col = Rect::from_min_size(pos2(grid.min.x + day_x(i, j), grid.min.y), vec2(cw, grid.height()));
                    let slot = |half: i64| Rect::from_min_size(pos2(col.min.x, hours.line_y(grid.min.y, half)), vec2(cw, LINE)).shrink(1.0);
                    let r = ui.interact(col, ui.scope_id().with(("hours", day, j)), Sense::click_and_drag());
                    let picked = matches!(&st.cal_pick, Some(Pick::Slot { day: d, pane, .. }) if *d == day && *pane == j);
                    part_said(&r, day, tl!("Hours"), picked);
                    // The half hour under the pointer lights up (not while something is being dragged
                    // over it); the stretch selected stays lit, in the selection's colour.
                    if let Some(p) = r.hover_pos().filter(|_| st.cal_drag.is_none() && st.cal_slot_drag.is_none()) {
                        ui.painter().rect_filled(slot(half_at(p.y)), 2.0, t.hover_row);
                    }
                    if let Some(Pick::Slot { day: d, half, last, pane }) = &st.cal_pick
                        && *d == day
                        && *pane == j
                    {
                        let (first, last) = ((*half).min(*last), (*half).max(*last));
                        let block = Rect::from_min_size(pos2(col.min.x, hours.line_y(grid.min.y, first)), vec2(cw, (last - first + 1) as f32 * LINE))
                            .shrink(1.0);
                        ui.painter().rect_filled(block, 2.0, t.accent_soft);
                    }
                    // Taken hold of on an empty half hour: the stretch begins there and stays in this
                    // day and pane, the pointer's height setting its other end.
                    if r.drag_started_by(egui::PointerButton::Primary) && st.cal_drag.is_none() && st.cal_slot_drag.is_none() {
                        let at = ui.input(|i| i.pointer.press_origin()).or_else(|| r.interact_pointer_pos());
                        if let Some(p) = at {
                            let anchor = half_at(p.y);
                            st.cal_slot_drag = Some(SlotDrag { day, pane: j, anchor });
                            st.cal_pick = Some(Pick::Slot { day, half: anchor, last: anchor, pane: j });
                        }
                    }
                    // A double click inside the stretch opens an appointment over all of it, outside
                    // it over the half hour clicked; a click outside it selects just that half hour
                    // (a click inside leaves the stretch as it is).
                    if r.double_clicked() {
                        if let Some(p) = r.interact_pointer_pos() {
                            let half = half_at(p.y);
                            let (first, last) = match &st.cal_pick {
                                Some(Pick::Slot { day: d, half: f, last: l, pane: pa })
                                    if *d == day && *pa == j && (*f).min(*l) < (*f).max(*l) && half >= (*f).min(*l) && half <= (*f).max(*l) =>
                                {
                                    ((*f).min(*l), (*f).max(*l))
                                }
                                _ => (half, half),
                            };
                            st.cal_pick = Some(Pick::Slot { day, half: first, last, pane: j });
                            let at = |line: i64| hours::instant(s, day, line * step);
                            acts.push(new_event_in(s, at(first), at(last + 1), false, pane_cal(j)));
                        }
                    } else if r.clicked()
                        && let Some(p) = r.interact_pointer_pos()
                    {
                        let half = half_at(p.y);
                        if !inside(st, day, j, half) {
                            st.cal_pick = Some(Pick::Slot { day, half, last: half, pane: j });
                        }
                    }
                    // A right click on empty time selects the half hour under it when it isn't in
                    // the stretch selected, then opens the small menu: New event, New meeting.
                    if r.secondary_clicked()
                        && let Some(p) = r.interact_pointer_pos()
                    {
                        let half = half_at(p.y);
                        if !inside(st, day, j, half) {
                            st.cal_pick = Some(Pick::Slot { day, half, last: half, pane: j });
                        }
                    }
                    let pick = st.cal_pick.clone();
                    r.context_menu(|ui| menu::selection_menu(ui, s, pick.as_ref(), acts));
                }
            }
            // The stretch dragged out: its other end follows the pointer's height, past the day's
            // ends stopping at its first or last half hour; let go of, it stays selected.
            if st.cal_slot_drag.is_some() {
                if !ui.input(|i| i.pointer.primary_down()) || ui.input(|i| i.key_pressed(Key::Escape)) {
                    st.cal_slot_drag = None;
                } else if let Some(p) = ui.input(|i| i.pointer.latest_pos())
                    && let Some(d) = st.cal_slot_drag
                {
                    let half = half_at(p.y);
                    st.cal_pick = Some(Pick::Slot { day: d.day, half: d.anchor.min(half), last: d.anchor.max(half), pane: d.pane });
                }
            }
            // Events, side by side when they overlap (each calendar in its own pane, side by side).
            for (i, &d, j) in (0..).zip(days).flat_map(|(i, d)| (0..k).map(move |j| (i, d, j))) {
                let (day0, day1) = (s.local_midnight(d), s.local_midnight(d + 1));
                let mut todays: Vec<&AgendaItem> = items
                    .iter()
                    .filter(|it| !it.all_day && it.end - it.start < 86_400 && it.start < day1 && it.end.max(it.start + 1) > day0 && col_of(it) == j)
                    .collect();
                // Where each is drawn: within the hours shown (one before or after the working hours,
                // a short box at their top or bottom edge), at least a chip's height.
                let clock = |at: i64| hours::clock_secs(s, d, at);
                let shown = |it: &AgendaItem| drawn_span(&hours, 0, clock(it.start), clock(it.end));
                todays.sort_by_key(|it| (shown(it).0, -(shown(it).1 - shown(it).0)));
                let mut lane_end: Vec<i64> = Vec::new();
                let mut lanes: Vec<usize> = Vec::new();
                for it in &todays {
                    let (a, b) = shown(it);
                    let lane = lane_end.iter().position(|e| *e <= a).unwrap_or(lane_end.len());
                    if lane == lane_end.len() {
                        lane_end.push(b);
                    } else if let Some(e) = lane_end.get_mut(lane) {
                        *e = b;
                    }
                    lanes.push(lane);
                }
                let width = (cw - 6.0) / lane_end.len().max(1) as f32;
                for (it, lane) in todays.iter().zip(lanes) {
                    let (a, b) = shown(it);
                    let top = hours.y(grid.min.y, a);
                    let bottom = hours.y(grid.min.y, b);
                    let r = Rect::from_min_size(
                        pos2(grid.min.x + day_x(i, j) + 3.0 + width * lane as f32, top + 1.0),
                        vec2(width - 2.0, (bottom - top - 2.0).max(CHIP_MIN - 2.0)),
                    );
                    // The place beside the time when both fit on one line (a short event still shows it),
                    // else on a line of its own.
                    let mut text = format!("{}\n{} – {}", title(it), hm(it.start, s), hm(it.end, s));
                    if !it.location.is_empty() {
                        let both = format!("{} – {} · {}", hm(it.start, s), hm(it.end, s), it.location);
                        let w = ui.fonts_mut(|f| f.layout_no_wrap(both, theme::regular(12.0), t.text).size().x);
                        text.push_str(if w <= r.width() - 8.0 { " · " } else { "\n" });
                        text.push_str(&it.location);
                    }
                    let resp = chip(ui, s, st, r, it, &text, d, acts);
                    // Dragged by its body to another hour or day; by its bottom edge, made to end
                    // at another time.
                    let area = Area::Hours { grid, pane_x: pane_x(j), cw, days, hours };
                    drag::chip(ui, st, s, &resp, r, it, &area, acts);
                }
            }
            // Where what's dragged would land, over everything else.
            for j in 0..k {
                drag::paint(ui, st, s, &t, &Area::Hours { grid, pane_x: pane_x(j), cw, days, hours }, j, &col_of);
            }
            // Now, in every pane, when it's among the hours shown.
            let n_day = today(s);
            let since = hours::clock_secs(s, n_day, s.clock.now);
            if let Some(i) = days.iter().position(|d| *d == n_day).and_then(|i| i64::try_from(i).ok())
                && hours.shows(since)
            {
                let y = hours.y(grid.min.y, since);
                for j in 0..k {
                    let x0 = grid.min.x + day_x(i, j);
                    ui.painter().line_segment([pos2(x0, y), pos2(x0 + cw, y)], egui::Stroke::new(2.0, t.danger));
                    ui.painter().circle_filled(pos2(x0, y), 4.0, t.danger);
                }
            }
        });
    });
    if let Some(by_day) = &tasks {
        daily_tasks::strip(ui, s, st, by_day, gutter, cw, acts);
    }
}

/// To a screen reader a day's column of hours, and its strip over them, are cells of the grid.
fn part_said(resp: &egui::Response, day: i64, part: &str, picked: bool) {
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::GridCell, true, picked, format!("{}, {part}", super::long_date(day))));
}

/// The least height an appointment's box has in the hours.
const CHIP_MIN: f32 = 20.0;

/// Where an appointment of the day starting at `day0` is drawn in the hours: its times, within
/// those shown, and at least [`CHIP_MIN`] tall (one before or after them at their edge).
fn drawn_span(hours: &Hours, day0: i64, start: i64, end: i64) -> (i64, i64) {
    let (from, to) = (day0 + hours.from, day0 + hours.to);
    let least = (f64::from(CHIP_MIN) / f64::from(hours.hour()) * 3600.0).ceil() as i64;
    let (a, b) = (start.clamp(from, to), end.max(start.saturating_add(1)).clamp(from, to));
    if b - a >= least {
        (a, b)
    } else if a + least <= to {
        (a, a + least)
    } else {
        (to - least, to)
    }
}
