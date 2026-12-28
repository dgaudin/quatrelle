// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Tasks, as Outlook's Tasks module: the To-Do List grouped by due date (Overdue, Today,
//! Tomorrow, This Week…), a box at its top to type a new one in, a tick to mark one complete.
//! The one picked shows beside the list, written on in place ([`form`]). Exchange accounts keep
//! them in the mailbox's Tasks folder, others on this computer.

use egui::{Margin, RichText, Sense, Ui, pos2, vec2};
use quatrelle_engine::model::dates::{self, civil_from_days};
use quatrelle_engine::model::pim::Task;
use quatrelle_engine::model::pim::tasks::{TaskArrange, TaskView};
use quatrelle_engine::{Session, TaskAt, TaskHeading, TaskLine, TaskRef, TodoRef};
use serde_json::json;

use crate::icons::{self, Icon};
use crate::theme::{self, Tokens};
use crate::{Action, UiState, i18n, widgets};

mod form;
pub(crate) use form::{Form as TaskForm, show as task_form};
mod rows;
use rows::{detail_header, detail_row, row};

/// The To-Do lists computed for the frames that follow, each with the mail stamp and the day
/// it was computed at: rebuilt only when mail or tasks changed or the day turned, not at every
/// image (the work of walking every folder and sorting the list is bounded that way).
#[derive(Clone, Debug, Default)]
pub struct TodoMemo {
    /// The bar's list: `todo("", false)`.
    pub bar: Option<(u64, i64, Vec<TodoRef>)>,
    /// A list's rows: `todo_for(list, query, completed)`.
    pub for_list: Option<(u64, i64, String, String, bool, Vec<TodoRef>)>,
    /// A list as its view shows it: `todo_view(list, query, completed, view, arrange)`, with
    /// its lines under their headings (`task_lines`, computed with it, not again at every image).
    pub view: Option<(u64, i64, String, String, bool, TaskView, TaskArrange, Vec<TodoRef>, Vec<TaskLine>)>,
}

impl TodoMemo {
    /// The bar's list, computed again only when the mail stamp or the day changed.
    pub(crate) fn bar_list(&mut self, s: &Session, today: i64) -> &[TodoRef] {
        let stamp = s.todo_stamp();
        if self.bar.as_ref().is_none_or(|(st, d, _)| *st != stamp || *d != today) {
            self.bar = Some((stamp, today, s.todo("", false)));
        }
        match &self.bar {
            Some((_, _, list)) => list,
            None => &[],
        }
    }

    /// A list's rows (`todo_for`), same memoizing.
    fn for_list(&mut self, s: &Session, today: i64, list: &str, query: &str, completed: bool) -> &[TodoRef] {
        let stamp = s.todo_stamp();
        if self.for_list.as_ref().is_none_or(|(st, d, l, q, c, _)| *st != stamp || *d != today || l != list || q != query || *c != completed) {
            self.for_list = Some((stamp, today, list.to_string(), query.to_string(), completed, s.todo_for(list, query, completed)));
        }
        match &self.for_list {
            Some((_, _, _, _, _, rows)) => rows,
            None => &[],
        }
    }

    /// A list as its view shows it (`todo_view`) with its lines under their headings, same
    /// memoizing: computed together, once per change, not walked again at every image. (Reverse
    /// Sort is a `task.view` and folding a heading a `task.foldGroup`: both move the stamp.)
    fn view_rows(
        &mut self,
        s: &Session,
        today: i64,
        list: &str,
        query: &str,
        completed: bool,
        view: TaskView,
        arrange: TaskArrange,
    ) -> (&[TodoRef], &[TaskLine]) {
        let stamp = s.todo_stamp();
        if self.view.as_ref().is_none_or(|(st, d, l, q, c, v, a, _, _)| {
            *st != stamp || *d != today || l != list || q != query || *c != completed || *v != view || *a != arrange
        }) {
            let rows = s.todo_view(list, query, completed, view, arrange);
            let lines = s.task_lines(list, &rows);
            self.view = Some((stamp, today, list.to_string(), query.to_string(), completed, view, arrange, rows, lines));
        }
        match &self.view {
            Some((_, _, _, _, _, _, _, rows, lines)) => (rows, lines),
            None => (&[], &[]),
        }
    }
}

/// What Tasks keeps between frames.
#[derive(Clone, Debug, Default)]
pub struct TasksUi {
    /// The search (from the box at the top of the window).
    pub query: String,
    /// The My Tasks list shown (`todo`, an account's, its archive, a shared mailbox's): empty is
    /// the To-Do List.
    pub list: String,
    /// The task picked (its uid).
    pub selected: Option<String>,
    /// What's typed in the box at the top of the list, and whether it's to get the keyboard
    /// (New Task).
    pub new_text: String,
    pub focus_new: bool,
    /// New Task's form, open, with the subject typed so far (Outlook's opens a task's form); the
    /// task is made once a subject is there.
    pub draft: Option<String>,
    /// The form's subject is to get the keyboard.
    pub draft_focus: bool,
    /// The completed ones listed too.
    pub completed: bool,
    /// The picked one's form, as typed.
    form: Option<form::Form>,
}

impl TasksUi {
    /// New Task, as Outlook's: a new task's form opens beside the list, the cursor in its
    /// subject; nothing is made until a subject is typed. What was being typed beside the list is
    /// kept first (a key asks for it with the keyboard still in a box): a task's text saved, a
    /// new one made of its subject.
    pub(crate) fn new_task(&mut self, s: &Session, acts: &mut Vec<Action>) {
        if self.form.as_mut().is_some_and(|f| !form::leave(f, s, acts)) {
            return;
        }
        if let Some(subject) = self.draft.take().map(|d| d.trim().to_string()).filter(|d| !d.is_empty()) {
            acts.push(Action::NewTask { subject, list: s.task_list(self.list_shown()).map(|l| l.id) });
        }
        self.selected = None;
        self.form = None;
        self.draft = Some(String::new());
        self.draft_focus = true;
    }

    /// The picked task's Recurrence dialog, opened.
    #[cfg(test)]
    pub(crate) fn open_repeat(&mut self, s: &Session, ctx: &egui::Context) {
        if let (Some(f), Some(r)) = (self.form.as_mut(), self.selected.as_deref().and_then(|u| s.task_ref(u))) {
            f.open_repeat(r.task, s.task_keeps(&r.task.uid), dates::today(&s.clock), ctx);
        }
    }

    /// The My Tasks list shown (`todo`: the To-Do List).
    pub(crate) fn list_shown(&self) -> &str {
        list_of(self)
    }

    /// Show the My Tasks list `id`, nothing picked in it.
    pub(crate) fn show_list(&mut self, id: &str) {
        self.list = id.to_string();
        self.selected = None;
        self.form = None;
    }
}

/// The row picked in the list shown, as the list shows it (the ribbon acts on it).
pub(crate) fn picked(s: &Session, st: &mut UiState) -> Option<TodoRef> {
    let uid = st.tasks.selected.clone()?;
    shown(s, st).0.iter().find(|r| r.uid() == uid).cloned()
}

/// A heading of the list shown: its key (`task.foldGroup`) and whether it's folded away.
pub(crate) type ShownHeading = (String, bool);

/// The headings of the list shown, in order, and the first the row picked is under (a heading
/// folded away holds it too).
pub(crate) fn shown_headings(s: &Session, st: &mut UiState) -> (Vec<ShownHeading>, Option<ShownHeading>) {
    let uid = st.tasks.selected.clone();
    let list = list_of(&st.tasks).to_string();
    let (rows, lines) = shown(s, st);
    let at = uid.and_then(|u| rows.iter().position(|r| r.uid() == u));
    let mut out: Vec<ShownHeading> = Vec::new();
    let mut picked: Option<ShownHeading> = None;
    for l in lines {
        match l {
            TaskLine::Heading { key, folded, .. } => out.push((key.clone(), *folded)),
            TaskLine::Row(i, _) if picked.is_none() && Some(*i) == at => picked = out.last().cloned(),
            TaskLine::Row(..) => {}
        }
    }
    // Folded away, its row isn't listed: the heading it's under is found again.
    if picked.is_none()
        && let Some(r) = at.and_then(|at| rows.get(at))
    {
        let one = [r.clone()];
        picked = s.task_lines(&list, &one).into_iter().find_map(|l| match l {
            TaskLine::Heading { key, folded, .. } => Some((key, folded)),
            TaskLine::Row(..) => None,
        });
    }
    (out, picked)
}

/// The rows of the list shown and its lines, as the list draws them (memoized).
fn shown<'a>(s: &Session, st: &'a mut UiState) -> (&'a [TodoRef], &'a [TaskLine]) {
    let today = dates::today(&s.clock);
    let list = list_of(&st.tasks).to_string();
    let (view, arrange) = s.task_view(&list);
    let query = st.tasks.query.clone();
    st.todo_memo.view_rows(s, today, &list, &query, st.tasks.completed, view, arrange)
}

/// A My Tasks list's name: the two fixed ones through the catalogs, an account's or a mailbox's
/// as it is.
pub(crate) fn list_name(list: &quatrelle_engine::TaskList) -> String {
    if list.id == "todo" {
        tl!("To-Do List").to_string()
    } else if list.archive {
        i18n::tc("folder", "Online Archive").to_string()
    } else if list.here {
        tf!("{account}, on this computer", account = list.name)
    } else {
        list.name.clone()
    }
}

/// A My Tasks list as a menu names it: its name, and its account's address after one of an
/// account's other lists when there are several accounts.
pub(crate) fn list_label(s: &Session, list: &quatrelle_engine::TaskList) -> String {
    let name = list_name(list);
    match (&list.list, &list.account) {
        (Some(_), Some(a)) if s.accounts.len() > 1 => {
            let email = s.account(a).map(|x| x.config.email.clone()).unwrap_or_default();
            format!("{name} ({email})")
        }
        _ => name,
    }
}

/// A list's color, as its server says it (`0xRRGGBB`).
fn list_color(rgb: u32) -> egui::Color32 {
    let [_, r, g, b] = rgb.to_be_bytes();
    egui::Color32::from_rgb(r, g, b)
}

/// The id of the My Tasks list shown (`todo`: the To-Do List).
pub(crate) fn list_id_shown(st: &UiState) -> String {
    list_of(&st.tasks).to_string()
}

/// The My Tasks list Tasks shows (empty: the To-Do List).
fn list_of(tu: &TasksUi) -> &str {
    if tu.list.is_empty() { "todo" } else { &tu.list }
}

/// The side pane: My Tasks (the To-Do List, each account's, its archive and shared mailboxes),
/// New Task, how many are left to do (and late), Show completed tasks.
pub fn nav(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    ui.label(RichText::new(tl!("My Tasks")).font(theme::bold(12.0)).color(t.dim));
    ui.add_space(2.0);
    let lists = s.task_lists();
    let chosen = list_of(&st.tasks).to_string();
    let mut above: Option<&str> = None;
    for list in &lists {
        let picked = list.id == chosen;
        // Every list of its server's, none of its own here: its address over them.
        if list.list.is_some() && list.account.as_deref() != above {
            let email = list.account.as_deref().and_then(|a| s.account(a)).map(|x| x.config.email.clone()).unwrap_or_default();
            ui.add(egui::Label::new(RichText::new(email).color(t.dim)).truncate());
        }
        above = list.account.as_deref();
        // An account's other lists, under its own.
        let resp = ui
            .horizontal(|ui| {
                if list.list.is_some() {
                    ui.add_space(14.0);
                }
                // Its color on its server.
                if let Some(color) = list.color {
                    let (dot, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                    ui.painter().circle_filled(dot.center(), 5.0, list_color(color));
                    ui.painter().circle_stroke(dot.center(), 5.0, egui::Stroke::new(1.0, t.border));
                }
                ui.selectable_label(picked, RichText::new(list_name(list)).color(t.text))
            })
            .inner;
        if resp.clicked() {
            st.tasks.show_list(&list.id);
        }
        let resp = if list.read_only { resp.on_hover_text(tl!("Read-only: this list is read on the server")) } else { resp };
        // Someone else's Tasks opened here: closed from its menu.
        if let Some(email) = &list.colleague {
            resp.context_menu(|ui| {
                if ui.button(tl!("Close these tasks")).clicked() {
                    acts.push(Action::Run("tasks.closeShared", json!({"account": list.account, "email": email})));
                    ui.close();
                }
            });
        }
    }
    ui.add_space(8.0);
    if widgets::accent_button(ui, Icon::Plus, "New task", &t, !s.accounts.is_empty() && !s.task_list(&chosen).is_some_and(|l| l.read_only)).clicked()
    {
        st.tasks.new_task(s, acts);
    }
    ui.add_space(8.0);
    let today = dates::today(&s.clock);
    let open = st.todo_memo.for_list(s, today, &chosen, "", false);
    let late = open.iter().filter(|r| !r.is_complete() && r.due().is_some_and(|d| d < today)).count();
    ui.label(RichText::new(tf!("{n} tasks to do", n = open.len())).color(t.faint).small());
    if late > 0 {
        ui.label(RichText::new(tf!("{n} overdue", n = late)).color(t.danger).small());
    }
    ui.add_space(8.0);
    ui.checkbox(&mut st.tasks.completed, tl!("Show completed tasks"));
}

/// The main pane: the list, and the one picked beside it.
pub fn show(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    // Folders still being read from disk in the background: repaint as they come in.
    if s.disk_scan_running() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
    }
    let t = st.tokens;
    let today = dates::today(&s.clock);
    let list_id = list_of(&st.tasks).to_string();
    let list_ref = s.task_list(&list_id);
    let (view, arrange) = s.task_view(&list_id);
    let query = st.tasks.query.clone();
    let (list, lines) = st.todo_memo.view_rows(s, today, &list_id, &query, st.tasks.completed, view, arrange);
    // The one picked went (deleted, or done with the completed ones hidden): none is.
    let picked = st.tasks.selected.as_deref().and_then(|u| list.iter().find(|r| r.uid() == u)).cloned();
    if picked.is_none() {
        st.tasks.selected = None;
        if let Some(mut f) = st.tasks.form.take() {
            form::leave(&mut f, s, acts);
        }
    }
    // New Task's form, beside the list, until its subject makes the task.
    if st.tasks.draft.is_some() {
        let end = if i18n::current().rtl() { egui::Panel::left("task-form") } else { egui::Panel::right("task-form") };
        end.resizable(true)
            .default_size(380.0)
            .size_range(300.0..=560.0)
            .frame(egui::Frame::new().fill(t.surface).inner_margin(Margin::same(16)).stroke(egui::Stroke::new(1.0, t.border)))
            .show(ui, |ui| form::new_task(&mut st.tasks, &t, ui, list_ref.as_ref(), acts));
    } else if let Some(TodoRef::Task(p)) = picked.as_ref().filter(|_| !list_ref.as_ref().is_some_and(|l| l.read_only)) {
        // A task is written on beside the list; a flagged message opens in its own (a double
        // click).
        let end = if i18n::current().rtl() { egui::Panel::left("task-form") } else { egui::Panel::right("task-form") };
        end.resizable(true)
            .default_size(380.0)
            .size_range(300.0..=560.0)
            .frame(egui::Frame::new().fill(t.surface).inner_margin(Margin::same(16)).stroke(egui::Stroke::new(1.0, t.border)))
            .show(ui, |ui| form::show(s, &mut st.tasks.form, &t, ui, p.view(), today, acts));
    }
    egui::CentralPanel::default().frame(egui::Frame::new().fill(t.surface)).show(ui, |ui| {
        list_pane(s, &mut st.tasks, &t, ui, (list, lines), (&list_id, list_ref.as_ref()), view, today, acts);
    });
}

/// The box to type a new task in, then the tasks under their groups' headings.
fn list_pane(
    s: &Session,
    tu: &mut TasksUi,
    t: &Tokens,
    ui: &mut Ui,
    (list, lines): (&[TodoRef], &[TaskLine]),
    (list_id, list_ref): (&str, Option<&quatrelle_engine::TaskList>),
    view: TaskView,
    today: i64,
    acts: &mut Vec<Action>,
) {
    let read_only = list_ref.is_some_and(|l| l.read_only);
    egui::Frame::new().inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
        if read_only {
            ui.label(RichText::new(tl!("Read-only: this list is read on the server")).color(t.faint).small());
            return;
        }
        let r = ui.add_enabled(
            !s.accounts.is_empty(),
            egui::TextEdit::singleline(&mut tu.new_text).hint_text(tl!("Type a new task")).desired_width(f32::INFINITY),
        );
        if std::mem::take(&mut tu.focus_new) {
            r.request_focus();
        }
        // Enter adds it, and the box stays to type the next one.
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            let subject = tu.new_text.trim().to_string();
            if !subject.is_empty() {
                let mut p = json!({"subject": subject});
                if let Some(l) = list_ref {
                    p["list"] = json!(l.id);
                }
                acts.push(Action::Run("task.create", p));
                tu.new_text.clear();
                r.request_focus();
            }
        }
    });
    let line = ui.available_rect_before_wrap();
    ui.painter().line_segment([line.left_top(), line.right_top()], egui::Stroke::new(1.0, t.border));
    if list.is_empty() {
        ui.centered_and_justified(|ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.3);
                let (r, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
                icons::paint(ui.painter(), r, Icon::Tasks, t.border);
                ui.add_space(8.0);
                let empty = tu.query.trim().is_empty();
                let text = if read_only {
                    "Nothing is kept here: this list is read on the server."
                } else if empty {
                    "Nothing to do: type a new task above."
                } else {
                    "No task matches."
                };
                ui.label(RichText::new(tl!(text)).color(t.faint));
            });
        });
        return;
    }
    crate::widgets::solid_scroll_bars(ui);
    egui::ScrollArea::vertical().auto_shrink(false).id_salt("tasks").show(ui, |ui| {
        if view == TaskView::Detailed {
            detail_header(ui, t);
        }
        // The rows under their headings, as the list is arranged (none by start date but
        // Completed: the order says it); a click folds a heading away or brings its rows back,
        // kept for the arrangement. A row under two headings (two categories) is drawn twice:
        // each line has an id of its own.
        for (n, l) in lines.iter().enumerate() {
            match l {
                TaskLine::Heading { heading, key, count, folded } => heading_line(t, ui, list_id, (heading, key, *count, *folded), acts),
                TaskLine::Row(i, depth) => {
                    let Some(r) = list.get(*i) else { continue };
                    ui.push_id(("task-line", n), |ui| {
                        if view == TaskView::Detailed {
                            detail_row(s, tu, t, ui, (r, *depth), today, acts);
                        } else {
                            row(s, tu, t, ui, (r, *depth), today, acts);
                        }
                    });
                }
            }
        }
        ui.add_space(12.0);
    });
}

/// A due day as a list shows it: `Tue 27/10`.
pub(crate) fn short_day(day: i64) -> String {
    let (_, m, d) = civil_from_days(day);
    let wd = usize::try_from((day + 3).rem_euclid(7)).unwrap_or(0);
    let name = crate::calendar::DAYS.get(wd).copied().unwrap_or("");
    tf!("{weekday} {day}/{month}", weekday = tl!(name), day = d, month = format!("{m:02}"))
}

/// A time of day (minutes from midnight) as the boxes write it: `09:05`.
pub(crate) fn clock_time(at: u16) -> String {
    format!("{:02}:{:02}", at / 60, at % 60)
}

/// When a row is due, as the lists show it: its day, and the time a task has.
pub(crate) fn due_words(r: &TodoRef) -> Option<String> {
    let day = short_day(r.due()?);
    Some(match r.task().and_then(|t| t.task.due_time) {
        Some(at) => format!("{day} {}", clock_time(at)),
        None => day,
    })
}

/// How a task repeats, in words; `None` when it doesn't.
pub(crate) fn repeat_words(t: &Task) -> Option<String> {
    let day = t.first_day().or(t.completed).unwrap_or(0);
    Some(crate::pim_dialogs::recurrence::task_words(t.rrule.as_deref()?, t.after_done, day))
}

/// A row as a screen reader says it: its subject, that it's done or late, when it's due, how it
/// repeats and the task it's a step of.
pub(crate) fn spoken(s: &Session, r: &TodoRef, today: i64) -> String {
    let mut out = vec![r.subject().to_string()];
    if r.is_complete() {
        out.push(tl!("Completed").to_string());
    } else if let Some(due) = due_words(r) {
        let late = r.due().is_some_and(|d| d < today);
        out.push(if late { tf!("Overdue: due {date}", date = due) } else { tf!("Due {date}", date = due) });
    }
    if let Some(t) = r.task().map(|t| &t.task) {
        out.extend(repeat_words(t));
        let up = Some(t.parent.as_str()).filter(|p| !p.is_empty()).and_then(|p| s.task_ref(p));
        out.extend(up.map(|p| tf!("Step of {name}", name = p.task.subject)));
    }
    out.join(", ")
}

/// What a heading says: the window's own words translated, a category's name as the category
/// list says it, a list's or a folder's as it is.
fn heading_text(heading: &TaskHeading) -> String {
    match heading {
        TaskHeading::Fixed(w) => tl!(w).to_string(),
        TaskHeading::Category(c) => crate::i18n::category(c).to_string(),
        TaskHeading::Name(n) => n.clone(),
    }
}

/// A heading of the list: a chevron, what it says and how many rows it holds (Overdue in red).
/// A click folds it away or brings its rows back; right-click does this one or every one, as
/// Outlook's group headings do.
fn heading_line(t: &Tokens, ui: &mut Ui, list: &str, (heading, key, count, folded): (&TaskHeading, &str, usize, bool), acts: &mut Vec<Action>) {
    ui.add_space(8.0);
    let row = ui.horizontal(|ui| {
        ui.add_space(8.0);
        let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
        icons::paint(ui.painter(), r, if folded { Icon::ChevronRight } else { Icon::ChevronDown }, t.dim);
        let color = if key == "overdue" { t.danger } else { t.dim };
        ui.label(RichText::new(format!("{}  {count}", heading_text(heading))).font(theme::bold(12.5)).color(color));
    });
    let fold = |on: bool| Action::Run("task.foldGroup", json!({"list": list, "group": key, "folded": on}));
    let tip = if folded { "Expand this group" } else { "Collapse this group" };
    let resp = ui.interact(row.response.rect, ui.scope_id().with(("task-heading", key)), Sense::click()).on_hover_text(tl!(tip));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{} {count}: {}", heading_text(heading), tl!(tip))));
    if resp.clicked() {
        acts.push(fold(!folded));
    }
    resp.context_menu(|ui| {
        if ui.add_enabled(!folded, egui::Button::new(tl!("Collapse this group"))).clicked() {
            acts.push(fold(true));
            ui.close();
        }
        if ui.add_enabled(folded, egui::Button::new(tl!("Expand this group"))).clicked() {
            acts.push(fold(false));
            ui.close();
        }
        ui.separator();
        for (label, on) in [("Collapse every group", true), ("Expand every group", false)] {
            if ui.button(tl!(label)).clicked() {
                acts.push(Action::Run("task.foldAll", json!({"list": list, "folded": on})));
                ui.close();
            }
        }
    });
    ui.add_space(2.0);
}
