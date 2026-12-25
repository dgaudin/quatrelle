// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The Tri-fold style, a page to a day as Outlook's: the day's hours at the left, the tasks to do
//! in the middle, the day's week at the right, a box to each of its days.

use super::*;

/// Most tasks in the middle column (the rest are counted).
const MAX_TASKS: usize = 60;
/// What's over the columns: the title, and the line under it.
const TITLE_ROOM: f32 = 48.0;

impl Session {
    pub(super) fn trifolds<'a>(&self, from: i64, to: i64, on: &dyn Fn(i64) -> (Vec<&'a AgendaItem>, usize)) -> Vec<print::Block> {
        let setup = self.print_setup(CalStyle::TriFold.code(), "");
        // The week's seven boxes down the page, their heading over them.
        let tall = setup.size().1 - setup.margins[0] - setup.margins[2] - TITLE_ROOM - 24.0;
        let each = (tall / 7.0).clamp(24.0, 200.0);
        let tasks = self.tasks_down();
        let mut blocks = Vec::new();
        for day in from..to {
            if day > from {
                blocks.push(print::Block::PageBreak);
            }
            let heading = print::Run { size: Some(11.0), ..bold(self.print_long_day(day)) };
            let left = vec![self.days_with_hours(vec![(day, vec![vec![heading]])], on)];
            let week = self.clock.week_of(day);
            let days = (week..week + 7)
                .map(|d| {
                    let heading = print::Run { size: Some(SMALL), ..bold(self.print_day(d)) };
                    let shade = (d == day).then_some(SHADE);
                    vec![print::Cell { background: shade, ..self.day_box(vec![vec![heading]], on(d), 100.0, each) }]
                })
                .collect();
            let columns = vec![(1.15, left), (0.9, tasks.clone()), (1.0, vec![table(days, false)])];
            blocks.push(print::Block::Columns(print::Columns { columns, gap: 14.0 }));
        }
        blocks
    }

    /// The tasks to do, one to a line under their heading: a box to tick, the subject, its day.
    fn tasks_down(&self) -> Vec<print::Block> {
        let (view, arrange) = self.task_view("todo");
        let todo: Vec<TodoRef> = self.todo_view("todo", "", false, view, arrange).into_iter().filter(|r| !r.is_complete()).collect();
        let mut rows = vec![vec![print::Cell { background: Some(SHADE), ..cell(vec![vec![bold(self.word("Tasks"))]]) }]];
        rows.extend(todo.iter().take(MAX_TASKS).map(|r| {
            let subject = if r.subject().trim().is_empty() { self.word("(no title)") } else { short(r.subject()) };
            let mut lines = vec![vec![print::Run { size: Some(SMALL), ..run(format!("☐ {subject}")) }]];
            if r.due().is_some() {
                lines.push(vec![print::Run { size: Some(SMALL - 1.0), color: Some(DIM), ..run(self.task_day(r.due())) }]);
            }
            vec![cell(lines)]
        }));
        if todo.len() > MAX_TASKS {
            let more = MailWords::fill(&self.word("{n} more"), &[("n", &(todo.len() - MAX_TASKS).to_string())]);
            rows.push(vec![cell(vec![vec![print::Run { size: Some(SMALL), color: Some(DIM), ..run(more) }]])]);
        }
        vec![table(rows, false)]
    }
}
