// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The Daily Task List under the Day and Week views (Calendar › View › Daily task list): the
//! tasks and flagged mail due on each day in its column, what's late under today, as the engine
//! lists them (`due_by_day`). A tick marks one done, a double click opens it; a day with more
//! than the strip holds says how many.

use quatrelle_engine::TodoRef;

use super::*;

/// A row's height, and the heading's.
const ROW: f32 = 20.0;
const HEAD: f32 = 18.0;
/// The most rows drawn under a day; one more says how many are left.
const ROWS_SHOWN: usize = 3;

/// The rows due on each of the local `days` shown (in order; a work week's may skip some), each
/// day with how many it leaves out: from the To-Do bar's list, worked out again only when the mail
/// or the tasks change.
pub(super) fn due(s: &Session, st: &mut UiState, days: &[i64]) -> Vec<(Vec<TodoRef>, usize)> {
    let today = dates::today(&s.clock);
    let (Some(&first), Some(&last)) = (days.first(), days.last()) else { return Vec::new() };
    let all = quatrelle_engine::due_by_day(st.todo_memo.bar_list(s, today), first, last.saturating_sub(first).saturating_add(1), today);
    let of = |day: i64| day.checked_sub(first).and_then(|i| usize::try_from(i).ok()).and_then(|i| all.get(i));
    days.iter().map(|d| of(*d).map_or_else(|| (Vec::new(), 0), |(rows, left)| (rows.iter().map(|r| (*r).clone()).collect(), *left))).collect()
}

/// The strip's height: as many rows as the fullest day has ([`ROWS_SHOWN`] at most, and a line
/// saying how many more), or its heading alone when nothing is due.
pub(super) fn height(by_day: &[(Vec<TodoRef>, usize)]) -> f32 {
    let most = by_day.iter().map(|(rows, left)| rows.len() + left).max().unwrap_or(0);
    let rows = if most > ROWS_SHOWN { ROWS_SHOWN + 1 } else { most };
    HEAD + ROW * rows as f32 + 6.0
}

/// The strip: "Tasks" in the gutter, each day's rows in its column (the first pane's, when
/// calendars are side by side: the tasks are the user's, not a calendar's).
pub(super) fn strip(ui: &mut Ui, s: &Session, st: &UiState, by_day: &[(Vec<TodoRef>, usize)], gutter: f32, cw: f32, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height(by_day)), Sense::hover());
    ui.painter().line_segment([rect.left_top(), rect.right_top()], egui::Stroke::new(1.0, t.border));
    ui.painter().text(
        pos2(rect.min.x + gutter - 6.0, rect.min.y + HEAD / 2.0 + 2.0),
        Align2::RIGHT_CENTER,
        tl!("Tasks"),
        theme::regular(11.0),
        t.faint,
    );
    let today = dates::today(&s.clock);
    for (i, (rows, left)) in by_day.iter().enumerate() {
        let x = rect.min.x + gutter + cw * i as f32;
        if i > 0 {
            ui.painter().line_segment([pos2(x, rect.min.y + 4.0), pos2(x, rect.max.y)], egui::Stroke::new(1.0, t.border));
        }
        let more = rows.len() + left;
        let drawn = if more > ROWS_SHOWN { ROWS_SHOWN } else { rows.len() };
        for (k, row) in rows.iter().take(drawn).enumerate() {
            let r = Rect::from_min_size(pos2(x + 2.0, rect.min.y + HEAD + ROW * k as f32), vec2(cw - 4.0, ROW - 2.0));
            task_row(ui, &t, r, row, today, acts);
        }
        if more > drawn {
            let at = pos2(x + 8.0, rect.min.y + HEAD + ROW * drawn as f32 + ROW / 2.0);
            let clip = ui.painter().with_clip_rect(Rect::from_min_size(pos2(x, rect.min.y), vec2(cw - 2.0, rect.height())));
            clip.text(at, Align2::LEFT_CENTER, tf!("{n} more", n = more - drawn), theme::regular(11.5), t.dim);
        }
    }
}

/// One task or flagged message under its day: a tick that marks it done, its subject (red when
/// it's late), its whole subject when pointed at, a double click opening it.
fn task_row(ui: &mut Ui, t: &Tokens, r: Rect, row: &TodoRef, today: i64, acts: &mut Vec<Action>) {
    let id = row.uid();
    let resp = ui.interact(r, egui::Id::unique(("daily-task", &id)), Sense::click());
    widgets::listed_as(&resp, false, &[row.subject()]);
    if resp.hovered() {
        ui.painter().rect_filled(r, 3.0, t.hover);
    }
    let late = row.due().is_some_and(|d| d < today);
    let tick = Rect::from_center_size(pos2(r.min.x + 9.0, r.center().y), vec2(11.0, 11.0));
    let tick_resp = ui.interact(tick.expand(3.0), egui::Id::unique(("daily-task-tick", &id)), Sense::click());
    ui.painter().circle_stroke(tick.center(), 5.0, egui::Stroke::new(1.2, if late { t.danger } else { t.dim }));
    if tick_resp.hovered() {
        icons::paint(ui.painter(), tick.shrink(2.0), Icon::Done, t.dim);
    }
    tick_resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, false, tl!("Mark Complete")));
    if tick_resp.on_hover_text(tl!("Mark Complete")).clicked() {
        match row {
            TodoRef::Task(task) => acts.push(Action::Run("task.complete", json!({"uid": task.task.uid, "done": true}))),
            TodoRef::Mail(mail) => acts.push(Action::Run("mail.flag", json!({"key": mail.key.to_id(), "complete": true}))),
        }
    }
    let room = (r.width() - 22.0).max(8.0);
    let color = if late { t.danger } else { t.text };
    let g = widgets::one_line(ui, row.subject(), theme::regular(12.0), color, room);
    ui.painter().galley(pos2(r.min.x + 18.0, r.center().y - g.size().y / 2.0), g, color);
    if resp.double_clicked() {
        match row {
            TodoRef::Task(task) => acts.push(Action::OpenTask(task.task.uid.clone())),
            TodoRef::Mail(mail) => acts.push(Action::OpenAlone(mail.key.clone())),
        }
    }
    resp.on_hover_text(row.subject());
}
