// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The picked task, written on in place as Outlook's task form has it: its subject, the day it
//! starts and the day it's due (and by what time), how it repeats, its status, priority and % complete, its reminder, Private, the task
//! it's a step of, and its notes. A choice is saved as it's made; text once it's left.

use quatrelle_engine::TaskKeeps;
use quatrelle_engine::model::pim::{Task, TaskStatus};
use serde_json::Value;

use super::*;
use crate::pim_dialogs::{pickers, recurrence};

/// The form as typed.
#[derive(Clone, Debug, Default)]
pub(crate) struct Form {
    uid: String,
    /// When the task was last changed, as the form was filled in from it.
    modified: i64,
    pub(crate) subject: String,
    pub(crate) notes: String,
    /// The subject and the notes as the form was filled in (or last saved): what's typed here is
    /// what differs from them, and only that is ever written.
    was_subject: String,
    was_notes: String,
    /// Said at the top of the form: the task changed elsewhere in what was typed here too.
    said: Option<String>,
    start: String,
    due: String,
    /// The time it's due by, where one is kept.
    due_time: String,
    /// The dialog that says how it repeats, while it's open.
    repeat: Option<recurrence::RecurrenceUi>,
    /// A step being typed.
    new_step: String,
    /// Its reminder: on, and the day and time.
    remind: bool,
    remind_day: String,
    remind_time: String,
}

impl Form {
    fn of(t: &Task, s: &Session) -> Form {
        let today = dates::today(&s.clock);
        let (remind_day, remind_time) = match t.reminder {
            Some(at) => {
                let c = dates::civil(at, &s.clock);
                (format!("{:04}-{:02}-{:02}", c.year, c.month, c.day), format!("{:02}:{:02}", c.hour, c.minute))
            }
            // Outlook offers the due day at 8:00.
            None => (pickers::text_of(t.due.unwrap_or(today)), "08:00".to_string()),
        };
        Form {
            uid: t.uid.clone(),
            modified: t.modified,
            subject: t.subject.clone(),
            notes: t.notes.clone(),
            was_subject: t.subject.clone(),
            was_notes: t.notes.clone(),
            said: None,
            start: t.start.map(pickers::text_of).unwrap_or_default(),
            due: t.due.map(pickers::text_of).unwrap_or_default(),
            due_time: t.due_time.map(clock_time).unwrap_or_default(),
            repeat: None,
            new_step: String::new(),
            remind: t.reminder.is_some(),
            remind_day,
            remind_time,
        }
    }

    /// The subject typed here and not saved yet: `None` when it's the one the form has from the
    /// task, or empty.
    fn typed_subject(&self) -> Option<&str> {
        let subject = self.subject.trim();
        (!subject.is_empty() && subject != self.was_subject.trim()).then_some(subject)
    }

    /// Whether notes are typed here and not saved yet.
    fn typed_notes(&self) -> bool {
        self.notes != self.was_notes
    }

    /// Whether `task` changed elsewhere since the form was filled in (a sync, Outlook, the Tasks
    /// pane), in a text typed here too, to another: writing it would put back, unseen, what that
    /// change replaced. Said instead ([`Form::refresh`]), as a contact's or an appointment's form
    /// says it on Save.
    pub(crate) fn changed_under(&self, task: &Task) -> bool {
        let subject = self.typed_subject().is_some_and(|s| task.subject != self.was_subject && task.subject.trim() != s);
        subject || (self.typed_notes() && task.notes != self.was_notes && task.notes != self.notes)
    }

    /// What's typed and not saved yet (the subject and the notes are saved once left), as
    /// `task.update`'s params: `None` when there's nothing. Only what was typed here: the rest of
    /// the form may be older than the task.
    pub(crate) fn unsaved(&self, task: &Task) -> Option<Value> {
        let mut v = json!({ "uid": task.uid });
        if let Some(subject) = self.typed_subject().filter(|s| *s != task.subject.trim()) {
            v["subject"] = json!(subject);
        }
        if self.typed_notes() && self.notes != task.notes {
            v["notes"] = json!(self.notes);
        }
        (v.as_object().map_or(0, |o| o.len()) > 1).then_some(v)
    }

    /// Filled in again from `task`, changed elsewhere: what's typed here and not saved yet stays,
    /// to be saved the next time (`said` says how, when that change was to it too); the rest is
    /// the task's now.
    pub(crate) fn refresh(&mut self, task: &Task, s: &Session, said: &str) {
        let under = self.changed_under(task);
        let subject = self.typed_subject().map(str::to_string);
        let notes = self.typed_notes().then(|| self.notes.clone());
        let before = self.said.take();
        let (repeat, new_step) = (self.repeat.take(), std::mem::take(&mut self.new_step));
        *self = Form::of(task, s);
        (self.repeat, self.new_step) = (repeat, new_step);
        if let Some(subject) = subject {
            self.subject = subject;
        }
        if let Some(notes) = notes {
            self.notes = notes;
        }
        let kept = self.subject != task.subject || self.notes != task.notes;
        self.said = if under { Some(said.to_string()) } else { before.filter(|_| kept) };
    }

    /// The dialog that says how `task` repeats, opened.
    pub(crate) fn open_repeat(&mut self, task: &Task, keeps: TaskKeeps, today: i64, ctx: &egui::Context) {
        let day = task.first_day().unwrap_or(today);
        let mut st = recurrence::RecurrenceUi::open(task.rrule.as_deref().unwrap_or("weekly"), day, pickers::first_day(ctx) as usize);
        let refused = (!keeps.after_done).then_some(quatrelle_engine::TODO_COUNTS_FROM_DUE);
        st.task = Some(recurrence::TaskRepeat { after_done: task.after_done, refused });
        self.repeat = Some(st);
    }

    /// The day it's due as typed, with its time, for `task.update`; `None` while they don't read.
    fn due(&self) -> Option<Value> {
        let day = pickers::text_of(pickers::day_of(&self.due)?);
        if self.due_time.trim().is_empty() {
            return Some(json!(day));
        }
        Some(json!(format!("{day}T{}", typed_time(&self.due_time)?)))
    }

    /// The reminder as typed, for `task.update`: `None` while it doesn't read.
    fn reminder(&self) -> Option<Value> {
        if !self.remind {
            return Some(Value::Null);
        }
        let day = pickers::day_of(&self.remind_day)?;
        Some(json!(format!("{}T{}", pickers::text_of(day), typed_time(&self.remind_time)?)))
    }
}

/// A time of day typed (`9:05`), as `HH:MM`; `None` while it doesn't read.
fn typed_time(text: &str) -> Option<String> {
    let (h, m) = text.trim().split_once(':')?;
    let (h, m) = (h.parse::<u32>().ok().filter(|h| *h < 24)?, m.parse::<u32>().ok().filter(|m| *m < 60)?);
    Some(format!("{h:02}:{m:02}"))
}

/// What a task's form says when the task changed elsewhere in what was typed in a box left.
fn leave_again() -> &'static str {
    tl!("It was changed since you opened it. Leave the box again to keep what's here instead.")
}

/// A box of `f` left: what's typed in it saved (`update`), unless the task changed elsewhere in it
/// meanwhile, which is said instead (the next time keeps what's here).
fn save_typed(f: &mut Form, task: &Task, s: &Session, update: impl FnOnce(Value)) {
    if f.changed_under(task) {
        f.refresh(task, s, leave_again());
        return;
    }
    if let Some(v) = f.unsaved(task) {
        f.was_subject = f.subject.trim().to_string();
        f.was_notes = f.notes.clone();
        f.said = None;
        update(v);
    }
}

/// Another form takes this one's place: what's typed in it and not saved yet is saved, as when its
/// box is left. False when the task changed elsewhere in it, which is said instead: the form stays.
pub(super) fn leave(f: &mut Form, s: &Session, acts: &mut Vec<Action>) -> bool {
    let Some(r) = s.task_ref(&f.uid) else { return true };
    if f.changed_under(r.task) {
        f.refresh(r.task, s, leave_again());
        return false;
    }
    acts.extend(f.unsaved(r.task).map(|v| Action::Run("task.update", v)));
    true
}

/// What % Complete offers, as Outlook's arrows step it.
const PERCENTS: [u8; 5] = [0, 25, 50, 75, 100];

/// New Task's form (Outlook's opens one): the subject, the cursor in it. Enter, or the box left
/// with a subject, makes the task in `list` and its full form follows; Escape, or nothing typed,
/// makes nothing.
pub(super) fn new_task(tu: &mut TasksUi, t: &Tokens, ui: &mut Ui, list: Option<&quatrelle_engine::TaskList>, acts: &mut Vec<Action>) {
    ui.label(RichText::new(tl!("New task")).font(theme::bold(13.0)).color(t.faint));
    ui.add_space(6.0);
    let focus = std::mem::take(&mut tu.draft_focus);
    let Some(subject) = tu.draft.as_mut() else { return };
    let field = ui.add(egui::TextEdit::singleline(subject).font(theme::bold(17.0)).hint_text(tl!("Subject")).desired_width(f32::INFINITY));
    if focus {
        field.request_focus();
    }
    ui.add_space(6.0);
    ui.label(RichText::new(tl!("Type the task's subject, then Enter: its dates, reminder and notes follow")).color(t.faint).small());
    if field.lost_focus() {
        let text = subject.trim().to_string();
        let escaped = ui.input(|i| i.key_pressed(egui::Key::Escape));
        tu.draft = None;
        if !text.is_empty() && !escaped {
            acts.push(Action::NewTask { subject: text, list: list.map(|l| l.id.clone()) });
        }
    }
}

/// Task `r`'s form, as typed in `kept`: beside the Tasks list, or in the task's window of its own.
pub(crate) fn show(s: &Session, kept: &mut Option<Form>, t: &Tokens, ui: &mut Ui, r: TaskAt<'_>, today: i64, acts: &mut Vec<Action>) {
    let task = r.task;
    // Filled in again when another task is picked, or this one changed (here, or in Outlook)
    // while nothing is being typed.
    let typing = ui.ctx().memory(|m| m.focused().is_some());
    match kept.as_mut() {
        Some(f) if f.uid == task.uid => {
            if f.modified != task.modified && !typing {
                f.refresh(task, s, leave_again());
            }
        }
        _ => {
            // Typed in while its pane went out of sight (a key to another module), then another
            // task shown.
            if let Some(f) = kept.as_mut() {
                leave(f, s, acts);
            }
            *kept = Some(Form::of(task, s));
        }
    }
    let Some(f) = kept.as_mut() else { return };
    let uid = task.uid.clone();
    let update = |acts: &mut Vec<Action>, mut v: Value| {
        v["uid"] = json!(uid);
        acts.push(Action::Run("task.update", v));
    };
    egui::ScrollArea::vertical().auto_shrink(false).id_salt(("task-form", &task.uid)).show(ui, |ui| {
        if let Some(said) = &f.said {
            ui.label(RichText::new(said.as_str()).color(t.danger));
            ui.add_space(6.0);
        }
        let field = ui.add(egui::TextEdit::singleline(&mut f.subject).font(theme::bold(17.0)).hint_text(tl!("Subject")).desired_width(f32::INFINITY));
        if field.lost_focus() {
            if f.subject.trim().is_empty() {
                f.subject = task.subject.clone();
            } else {
                save_typed(f, task, s, |v| update(acts, v));
            }
        }
        // Where it stands, in a line: late, due when, or done when.
        let long_date = |d: i64| match task.due_time.filter(|_| !task.is_complete()) {
            Some(at) => format!("{} {}", crate::calendar::long_date(d), clock_time(at)),
            None => crate::calendar::long_date(d),
        };
        let said = match (task.completed, task.due) {
            (Some(d), _) if task.is_complete() => tf!("Completed on {date}", date = long_date(d)),
            (_, Some(d)) if task.is_overdue(today) => tf!("Overdue: due {date}", date = long_date(d)),
            (_, Some(d)) if d == today => tl!("Due today").to_string(),
            (_, Some(d)) => tf!("Due {date}", date = long_date(d)),
            _ => tl!("No due date").to_string(),
        };
        ui.add_space(2.0);
        ui.label(RichText::new(said).color(if task.is_overdue(today) { t.danger } else { t.dim }).small());
        ui.add_space(12.0);
        egui::Grid::new(("task-fields", &task.uid)).num_columns(2).spacing([14.0, 10.0]).show(ui, |ui| {
            // Its own pickers, each task's (two can be open, each in its window).
            let (start_id, due_id) = (format!("task-start-{}", task.uid), format!("task-due-{}", task.uid));
            let keeps = s.task_keeps(&task.uid);
            ui.label(RichText::new(tl!("Start date")).color(t.dim));
            ui.horizontal(|ui| {
                if pickers::date(ui, t, &start_id, &mut f.start, today)
                    && let Some(d) = pickers::day_of(&f.start)
                {
                    update(acts, json!({"start": pickers::text_of(d)}));
                }
                if !f.start.is_empty() && widgets::tiny_icon_button(ui, Icon::Close, "None", t).clicked() {
                    f.start.clear();
                    update(acts, json!({"start": null}));
                }
            });
            ui.end_row();
            ui.label(RichText::new(tl!("Due date")).color(t.dim));
            ui.vertical(|ui| {
                let mut changed = false;
                ui.horizontal(|ui| {
                    changed |= pickers::date(ui, t, &due_id, &mut f.due, today);
                    if !f.due.is_empty() && widgets::tiny_icon_button(ui, Icon::Close, "None", t).clicked() {
                        f.due.clear();
                        f.due_time.clear();
                        update(acts, json!({"due": null}));
                    }
                });
                if keeps.time && task.due.is_some() {
                    changed |= pickers::time(ui, t, &mut f.due_time);
                }
                if changed && let Some(due) = f.due() {
                    update(acts, json!({"due": due}));
                }
            });
            ui.end_row();
            ui.label(RichText::new(tl!("Repeat")).color(t.dim));
            ui.vertical(|ui| repeat_row(s, f, t, ui, task, (today, keeps), acts));
            ui.end_row();
            ui.label(RichText::new(tl!("Status")).color(t.dim));
            egui::ComboBox::from_id_salt(("task-status", &task.uid)).width(190.0).selected_text(tl!(task.status.label())).show_ui(ui, |ui| {
                for st in TaskStatus::ALL {
                    if ui.selectable_label(task.status == st, tl!(st.label())).clicked() && task.status != st {
                        update(acts, json!({"status": st.name()}));
                    }
                }
            });
            ui.end_row();
            ui.label(RichText::new(tl!("Priority")).color(t.dim));
            let name = |i: i8| match i {
                1.. => tl!("High"),
                ..0 => tl!("Low"),
                0 => tl!("Normal"),
            };
            egui::ComboBox::from_id_salt(("task-priority", &task.uid)).width(190.0).selected_text(name(task.importance)).show_ui(ui, |ui| {
                for i in [-1, 0, 1] {
                    if ui.selectable_label(task.importance == i, name(i)).clicked() && task.importance != i {
                        update(acts, json!({"importance": i}));
                    }
                }
            });
            ui.end_row();
            // Microsoft To Do keeps neither Private nor how far along a task is, but done or not:
            // only 0 and 100 % are offered there.
            let to_do = s.task_on_to_do(&task.uid);
            ui.label(RichText::new(tl!("% Complete")).color(t.dim));
            egui::ComboBox::from_id_salt(("task-percent", &task.uid)).width(190.0).selected_text(format!("{} %", task.percent)).show_ui(ui, |ui| {
                for p in PERCENTS.into_iter().filter(|p| !to_do || matches!(p, 0 | 100)) {
                    if ui.selectable_label(task.percent == p, format!("{p} %")).clicked() && task.percent != p {
                        update(acts, json!({"percent": p}));
                    }
                }
            });
            ui.end_row();
            ui.label(RichText::new(tl!("Reminder")).color(t.dim));
            ui.horizontal(|ui| {
                let r = ui.checkbox(&mut f.remind, "");
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, f.remind, tl!("Reminder")));
                let mut changed = r.changed();
                if f.remind {
                    changed |= pickers::date(ui, t, &format!("task-remind-{}", task.uid), &mut f.remind_day, today);
                    changed |= pickers::time(ui, t, &mut f.remind_time);
                }
                if changed && let Some(v) = f.reminder() {
                    update(acts, json!({"reminder": v}));
                }
            });
            ui.end_row();
            ui.label(RichText::new(tl!("Private")).color(t.dim));
            let mut private = task.private;
            let r = ui.add_enabled(!to_do, egui::Checkbox::new(&mut private, "")).on_disabled_hover_text(tl!(quatrelle_engine::TODO_DOESNT_KEEP));
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, !to_do, private, tl!("Private")));
            if r.changed() {
                update(acts, json!({"private": private}));
            }
            ui.end_row();
            if !task.categories.is_empty() {
                ui.label(RichText::new(tl!("Categories")).color(t.dim));
                ui.horizontal_wrapped(|ui| {
                    for c in &task.categories {
                        let (dot, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                        ui.painter().circle_filled(dot.center(), 5.0, theme::category_color(s.category_color_of(c), t.dark));
                        ui.label(c);
                    }
                });
                ui.end_row();
            }
            if keeps.steps {
                ui.label(RichText::new(tl!("Step of")).color(t.dim));
                let up = Some(task.parent.as_str()).filter(|p| !p.is_empty()).and_then(|p| s.task_ref(p)).map(|p| p.task.subject.clone());
                let shown = up.as_deref().unwrap_or(tl!("None"));
                egui::ComboBox::from_id_salt(("task-parent", &task.uid)).width(190.0).truncate().selected_text(shown).show_ui(ui, |ui| {
                    if ui.selectable_label(task.parent.is_empty(), tl!("None")).clicked() && !task.parent.is_empty() {
                        update(acts, json!({"parent": null}));
                    }
                    for (uid, subject) in s.task_can_be_under(&task.uid, MOST_PARENTS) {
                        if ui.selectable_label(task.parent == uid, subject).clicked() && task.parent != uid {
                            update(acts, json!({"parent": uid}));
                        }
                    }
                });
                ui.end_row();
            }
            // Made from a message: it opens from here, found on this computer.
            if task.message_id().is_some() {
                ui.label(RichText::new(tl!("Message")).color(t.dim));
                if ui.link(tl!("Open the message")).clicked() {
                    acts.push(Action::Run("task.openMessage", json!({"uid": task.uid})));
                }
                ui.end_row();
            }
        });
        // A step under it: typed, Enter makes it, and the box stays for the next.
        if s.task_keeps(&task.uid).steps && !task.is_complete() {
            ui.add_space(12.0);
            let r = ui.add(egui::TextEdit::singleline(&mut f.new_step).hint_text(tl!("Type a new step")).desired_width(f32::INFINITY));
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !f.new_step.trim().is_empty() {
                acts.push(Action::Run("task.create", json!({"subject": f.new_step.trim(), "parent": task.uid})));
                f.new_step.clear();
                r.request_focus();
            }
        }
        ui.add_space(12.0);
        let notes = ui.add(egui::TextEdit::multiline(&mut f.notes).hint_text(tl!("Notes")).desired_rows(10).desired_width(f32::INFINITY));
        if notes.lost_focus() {
            save_typed(f, task, s, |v| update(acts, v));
        }
        ui.add_space(8.0);
        ui.label(RichText::new(tf!("In {account}", account = r.account)).color(t.faint).small());
    });
}

/// The most tasks Step of offers.
const MOST_PARENTS: usize = 200;

/// How the task repeats: in words, a click opening the dialog that changes it; and Skip
/// occurrence, on to the next one with this one neither done nor kept.
fn repeat_row(s: &Session, f: &mut Form, t: &Tokens, ui: &mut Ui, task: &Task, (today, keeps): (i64, TaskKeeps), acts: &mut Vec<Action>) {
    let day = task.first_day().unwrap_or(today);
    let words = match task.rrule.as_deref() {
        _ if keeps.repeat_unread => tl!("Custom").to_string(),
        Some(rule) => recurrence::task_words(rule, task.after_done, day),
        None => tl!("Doesn't repeat").to_string(),
    };
    let change = ui.add_enabled(!keeps.repeat_unread, egui::Button::new(words).wrap());
    if change.on_disabled_hover_text(tl!("Its repeat couldn't be read here: change it on its server")).clicked() {
        f.open_repeat(task, keeps, today, ui.ctx());
    }
    if task.rrule.is_some() && !task.is_complete() && !keeps.skip {
        ui.add_enabled(false, egui::Button::new(tl!("Skip occurrence"))).on_disabled_hover_text(i18n::t(quatrelle_engine::EXCHANGE_SKIPS));
    } else if task.rrule.is_some() && s.task_can_skip(&task.uid) && ui.button(tl!("Skip occurrence")).clicked() {
        acts.push(Action::Run("task.skip", json!({"uid": task.uid})));
    }
    let Some(st) = f.repeat.as_mut() else { return };
    let window = egui::Id::unique(("task-repeat", &task.uid)).value();
    let v = match recurrence::dialog(ui.ctx(), st, t, window, today) {
        None => return,
        Some(recurrence::Closed::Cancelled) => None,
        Some(recurrence::Closed::Removed) => task.rrule.is_some().then(|| json!({"uid": task.uid, "repeat": null})),
        Some(recurrence::Closed::Rule(r)) if st.after_done() => Some(json!({"uid": task.uid, "repeat": r.rule_after(), "repeatFrom": "done"})),
        Some(recurrence::Closed::Rule(r)) => {
            let mut v = json!({"uid": task.uid, "repeat": r.rule(), "repeatFrom": "due"});
            // On to the first day it falls on, as an appointment's: its start as many days along.
            let along = r.first_from(day).saturating_sub(day);
            if along > 0 {
                let time = task.due_time.map(|at| format!("T{}", clock_time(at))).unwrap_or_default();
                if let Some(start) = task.start {
                    v["start"] = json!(pickers::text_of(start.saturating_add(along)));
                }
                if let Some(due) = task.due.or(task.start.is_none().then_some(day)) {
                    v["due"] = json!(format!("{}{time}", pickers::text_of(due.saturating_add(along))));
                }
            }
            Some(v)
        }
    };
    f.repeat = None;
    acts.extend(v.map(|v| Action::Run("task.update", v)));
}
