// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tasks' ribbon: Home (a new task or message; the row picked deleted, answered when it's a
//! flagged message, marked complete or taken off the list, followed up, moved, categorized,
//! marked private or important; how the list is shown; someone found), Folder (`tasks/folder.rs`:
//! task lists made, renamed, deleted and chosen) and View (`tasks/view.rs`: the list arranged,
//! the other way round, its groups folded; the layout and the windows).
//!
//! A row of the list is a task or a flagged message: what applies to one alone is greyed for the
//! other, with why.

use quatrelle_engine::TodoRef;
use quatrelle_engine::model::dates::{self, FollowUp};
use quatrelle_engine::model::pim::tasks::TaskView;

use super::*;

mod folder;
mod view;
pub(super) use folder::folder;
pub(super) use view::view;

/// Why a button for flagged messages alone is greyed on a task.
const FOR_MESSAGES: &str = "For a flagged message, not a task";
/// Why a button for tasks alone is greyed on a flagged message.
const FOR_TASKS: &str = "For a task, not a flagged message";

/// Home: New, Actions (Delete, Move), Respond, Manage Task (with Follow Up), Current View, Tags
/// and Find. (Outlook's Delete, Follow Up and Actions groups of one button each share groups
/// here: a narrow window then folds them three to a column, where one alone took a column.)
pub(super) fn home(s: &Session, st: &mut UiState, ui: &mut Ui, groups: &mut widgets::Groups, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let picked = crate::tasks::picked(s, st);
    new_group(s, st, ui, acts);
    groups.end(ui, &t, "New");
    // Too narrow a window draws the last groups compact, then folds them, from the right, as
    // Outlook's (New stays as it is).
    groups.fold(ui, &t, "Actions", Icon::Delete, |ui| {
        let task = picked.as_ref().and_then(TodoRef::task).cloned();
        let r = widgets::big_button(ui, Icon::Delete, "Delete", &t, task.is_some());
        let r = if matches!(picked, Some(TodoRef::Mail(_))) { r.on_disabled_hover_text(tl!(FOR_TASKS)) } else { r };
        if r.clicked()
            && let Some(p) = &task
        {
            acts.push(Action::Dialog(Dialog::ConfirmDeleteTask { uid: p.task.uid.clone(), subject: p.task.subject.clone() }));
        }
        move_button(s, &t, ui, picked.as_ref(), acts);
    });
    groups.end(ui, &t, "Actions");
    groups.fold(ui, &t, "Respond", Icon::Reply, |ui| {
        respond(s, &t, ui, picked.as_ref(), acts);
    });
    groups.end(ui, &t, "Respond");
    groups.fold(ui, &t, "Manage Task", Icon::Complete, |ui| {
        manage(&t, ui, picked.as_ref(), acts);
        follow_up(s, &t, ui, picked.as_ref(), acts);
    });
    groups.end(ui, &t, "Manage Task");
    groups.fold(ui, &t, "Current View", Icon::Bcc, |ui| {
        current_view(s, st, ui, acts);
    });
    groups.end(ui, &t, "Current View");
    groups.fold(ui, &t, "Tags", Icon::Tag, |ui| {
        tags(s, &t, ui, picked.as_ref(), acts);
    });
    groups.end(ui, &t, "Tags");
    groups.fold(ui, &t, "Find", Icon::Search, |ui| {
        widgets::small_stack(ui, |ui| shared::find_people(s, st, ui, acts));
    });
    groups.last(ui, &t, "Find");
}

/// New: New Task, New Email, and New Items (a task, a message, a meeting, an event, a contact).
fn new_group(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let any = !s.accounts.is_empty();
    if widgets::big_accent(ui, Icon::Tasks, "New task", &t, any).clicked() {
        st.tasks.new_task(s, acts);
    }
    let mail = || {
        let mut out = vec![Action::Run("mail.new", json!({}))];
        // Written in the reading pane: Mail shows it.
        if !s.prefs.new_mail_window {
            out.push(Action::Run("view.module", json!({"name": "mail"})));
        }
        out
    };
    if widgets::big_button(ui, Icon::NewMail, "New email", &t, any).clicked() {
        acts.extend(mail());
    }
    let r = widgets::big_more(ui, "New items", &t);
    egui::Popup::menu(&r).show(|ui| {
        ui.add_enabled_ui(any, |ui| {
            if ui.button(tl!("Task")).clicked() {
                st.tasks.new_task(s, acts);
                ui.close();
            }
            if ui.button(tl!("Email message")).clicked() {
                acts.extend(mail());
                ui.close();
            }
            if ui.button(tl!("Meeting")).clicked() {
                let mut d = Dialog::new_event(s, None);
                if let Dialog::Event(f) = &mut d {
                    f.inviting = true;
                }
                acts.push(Action::Dialog(d));
                ui.close();
            }
            if ui.button(tl!("Event")).clicked() {
                acts.push(Action::Dialog(Dialog::new_event(s, None)));
                ui.close();
            }
            if ui.button(tl!("Contact")).clicked() {
                acts.push(Action::Dialog(Dialog::new_contact()));
                ui.close();
            }
        });
    });
}

/// Respond: Reply, Reply All, Forward and Meeting, for a flagged message (opened in Mail and
/// answered there, as Mail answers it); greyed on a task.
fn respond(s: &Session, t: &theme::Tokens, ui: &mut Ui, picked: Option<&TodoRef>, acts: &mut Vec<Action>) {
    let mail = picked.and_then(TodoRef::mail);
    let on_task = picked.is_some() && mail.is_none();
    // Opened in Mail, then answered there by Mail's own command.
    let answer = |r: egui::Response, id: &'static str, acts: &mut Vec<Action>| {
        let r = if on_task { r.on_disabled_hover_text(tl!(FOR_MESSAGES)) } else { r };
        if r.clicked()
            && let Some(m) = mail
        {
            acts.push(Action::OpenAlone(m.key.clone()));
            acts.push(Action::Run(id, json!({})));
        }
    };
    answer(widgets::big_button(ui, Icon::Reply, "Reply", t, mail.is_some()), "mail.reply", acts);
    answer(widgets::big_button(ui, Icon::ReplyAll, "Reply all", t, mail.is_some()), "mail.replyAll", acts);
    widgets::small_stack(ui, |ui| {
        answer(widgets::small_button(ui, Icon::Forward, "Forward", t, mail.is_some()), "mail.forward", acts);
        let r = widgets::small_button(ui, Icon::People, "Meeting", t, mail.is_some() && !s.accounts.is_empty());
        let r =
            if on_task { r.on_disabled_hover_text(tl!(FOR_MESSAGES)) } else { r.on_hover_text(tl!("A meeting about it, those it went to invited")) };
        if r.clicked()
            && let Some(m) = mail
            && let Some(d) = shared::meeting_about(s, &m.key)
        {
            acts.push(Action::Dialog(d));
        }
    });
}

/// Manage Task: Mark Complete (or not complete again), and Remove from List: a flagged message's
/// flag taken off (the message stays where it is), a task deleted (asked first).
fn manage(t: &theme::Tokens, ui: &mut Ui, picked: Option<&TodoRef>, acts: &mut Vec<Action>) {
    let done = picked.is_some_and(TodoRef::is_complete);
    let r = ui.add_enabled_ui(picked.is_some(), |ui| widgets::big_toggle(ui, Icon::Complete, "Mark Complete", t, done)).inner;
    if r.clicked()
        && let Some(p) = picked
    {
        match p {
            TodoRef::Task(x) => acts.push(Action::Run("task.complete", json!({"uid": x.task.uid, "done": !done}))),
            TodoRef::Mail(m) => acts.push(Action::Run("mail.flag", json!({"key": m.key.to_id(), "complete": !done, "on": done}))),
        }
    }
    let r = widgets::big_button(ui, Icon::Close, "Remove from List", t, picked.is_some());
    let tip = match picked {
        Some(TodoRef::Mail(_)) => tl!("Its flag is taken off: the message stays where it is"),
        _ => tl!("The task is deleted (asked first)"),
    };
    if r.on_hover_text(tip).clicked()
        && let Some(p) = picked
    {
        match p {
            TodoRef::Task(x) => acts.push(Action::Dialog(Dialog::ConfirmDeleteTask { uid: x.task.uid.clone(), subject: x.task.subject.clone() })),
            TodoRef::Mail(m) => acts.push(Action::Run("mail.flag", json!({"key": m.key.to_id(), "on": false}))),
        }
    }
}

/// Follow Up, as a message's flag (Mail's and People's are a menu too): Today, Tomorrow, This
/// Week, Next Week (each with its day), No Date and Custom…; on a task its due day and its start
/// (the same day), on a flagged message its flag. Lit while the row has a due day.
fn follow_up(s: &Session, t: &theme::Tokens, ui: &mut Ui, picked: Option<&TodoRef>, acts: &mut Vec<Action>) {
    // What a preset (`none`: no date) sets on the row picked.
    let run = |code: &str| -> Option<Action> {
        match picked? {
            TodoRef::Task(x) => Some(Action::Run("task.update", json!({"uid": x.task.uid, "due": code, "start": code}))),
            TodoRef::Mail(m) => Some(Action::Run("mail.flag", json!({"key": m.key.to_id(), "due": code, "start": code}))),
        }
    };
    let icon = |f: FollowUp| match f {
        FollowUp::Today => Icon::CalendarToday,
        FollowUp::Tomorrow => Icon::CalendarDay,
        FollowUp::ThisWeek => Icon::CalendarWorkWeek,
        FollowUp::NextWeek => Icon::CalendarWeek,
    };
    let due = picked.is_some_and(|p| p.due().is_some() && !p.is_complete());
    let r = ui.add_enabled_ui(picked.is_some(), |ui| widgets::big_toggle(ui, Icon::Flag, "Follow up", t, due)).inner;
    egui::Popup::menu(&r).show(|ui| {
        for f in FollowUp::ALL {
            let day = crate::i18n::date(&dates::day_label(f.due(&s.clock)));
            let clicked = ui
                .horizontal(|ui| {
                    let r = ui.add(egui::Button::selectable(false, (widgets::menu_icon(Some(icon(f))), tl!(f.label()))));
                    ui.label(RichText::new(day).color(t.faint).small());
                    r.clicked()
                })
                .inner;
            if clicked {
                acts.extend(run(f.code()));
                ui.close();
            }
        }
        if ui.add(egui::Button::selectable(false, (widgets::menu_icon(Some(Icon::Flag)), tl!("No date")))).clicked() {
            acts.extend(run("none"));
            ui.close();
        }
        ui.separator();
        let custom = ui.button((widgets::menu_icon(Some(Icon::CalendarAdd)), tl!("Custom…")));
        if custom.on_hover_text(tl!("A start date, a due date and a reminder of your choosing")).clicked()
            && let Some(p) = picked
        {
            let form = match p {
                TodoRef::Task(x) => crate::dialogs::FollowUpForm::of_task(s, &x.task.uid),
                TodoRef::Mail(m) => crate::dialogs::FollowUpForm::of(s, true, Some(&m.key.to_id())),
            };
            acts.push(Action::Dialog(Dialog::FollowUp(Box::new(form))));
            ui.close();
        }
    });
}

/// Current View: the list's views (Outlook's gallery, folded into its menu as Outlook folds it
/// in a narrow window: the button shows the view in place), and the completed ones shown too.
fn current_view(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let list = crate::tasks::list_id_shown(st);
    let (now, _) = s.task_view(&list);
    let icon = |v: TaskView| match v {
        TaskView::SimpleList => Icon::ListBullet,
        TaskView::Detailed => Icon::ListNumber,
        TaskView::Active => Icon::Tasks,
        TaskView::Completed => Icon::Complete,
        TaskView::NextSevenDays => Icon::CalendarWeek,
        TaskView::Overdue => Icon::Warning,
        TaskView::Prioritized => Icon::Important,
    };
    let r = widgets::big_button(ui, icon(now), now.label(), &t, true).on_hover_text(tl!("Current View"));
    egui::Popup::menu(&r).show(|ui| {
        for v in TaskView::ALL {
            if ui.add(egui::Button::selectable(now == v, (widgets::menu_icon(Some(icon(v))), tl!(v.label())))).clicked() {
                acts.push(Action::Run("task.view", json!({"list": list, "view": v.code()})));
                ui.close();
            }
        }
        ui.separator();
        ui.checkbox(&mut st.tasks.completed, tl!("Show completed"));
    });
}

/// Move: the task picked to another list, of this account or another (a menu of the lists that
/// take tasks); greyed for a flagged message.
fn move_button(s: &Session, t: &theme::Tokens, ui: &mut Ui, picked: Option<&TodoRef>, acts: &mut Vec<Action>) {
    let task = picked.and_then(TodoRef::task);
    let lists = s.task_lists();
    let targets: Vec<&quatrelle_engine::TaskList> = match task {
        Some(x) => lists.iter().filter(|l| s.task_move_refused(&x.task.uid, &l.id).is_none()).collect(),
        None => Vec::new(),
    };
    let r = widgets::big_button(ui, Icon::Move, "Move", t, !targets.is_empty());
    let r = if matches!(picked, Some(TodoRef::Mail(_))) { r.on_disabled_hover_text(tl!(FOR_TASKS)) } else { r };
    egui::Popup::menu(&r).show(|ui| {
        egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
            for l in &targets {
                if ui.button(crate::tasks::list_label(s, l)).clicked()
                    && let Some(x) = task
                {
                    acts.push(Action::Run("task.move", json!({"uid": x.task.uid, "list": l.id})));
                    ui.close();
                }
            }
        });
    });
}

/// Tags: Categorize (a task's categories, or a flagged message's), Private, High and Low
/// Importance (a task's alone).
fn tags(s: &Session, t: &theme::Tokens, ui: &mut Ui, picked: Option<&TodoRef>, acts: &mut Vec<Action>) {
    let r = widgets::big_button(ui, Icon::Tag, "Categorize", t, picked.is_some());
    egui::Popup::menu(&r).show(|ui| {
        let Some(p) = picked else { return };
        let has: Vec<String> = match p {
            TodoRef::Task(x) => x.task.categories.clone(),
            TodoRef::Mail(m) => m.categories.clone(),
        };
        let uid = p.uid();
        for c in &s.prefs.categories {
            let on = has.iter().any(|x| x.eq_ignore_ascii_case(&c.name));
            let clicked = ui
                .horizontal(|ui| {
                    crate::organize::dot(ui, c.color, t.dark);
                    ui.selectable_label(on, crate::i18n::category(&c.name)).clicked()
                })
                .inner;
            if clicked {
                acts.push(Action::Run("task.categorize", json!({"uid": uid, "category": c.name, "on": !on})));
                ui.close();
            }
        }
        // A category on the task the list doesn't have (put there elsewhere): it can go.
        if p.task().is_some() {
            for name in has.iter().filter(|n| !s.prefs.categories.iter().any(|c| c.name.eq_ignore_ascii_case(n))) {
                if ui.selectable_label(true, name.as_str()).clicked() {
                    acts.push(Action::Run("task.categorize", json!({"uid": uid, "category": name, "on": false})));
                    ui.close();
                }
            }
        }
        ui.separator();
        if ui.button(tl!("New category…")).clicked() {
            acts.push(Action::Dialog(Dialog::NewCategory {
                name: String::new(),
                color: u8::try_from(s.prefs.categories.len() % 8).unwrap_or(0),
                error: None,
            }));
            ui.close();
        }
    });
    // Private and the importance, small and stacked beside Categorize, as Outlook has them.
    let task = picked.and_then(TodoRef::task);
    let why = |r: egui::Response| if matches!(picked, Some(TodoRef::Mail(_))) { r.on_disabled_hover_text(tl!(FOR_TASKS)) } else { r };
    widgets::small_stack(ui, |ui| {
        let private = task.is_some_and(|x| x.task.private);
        // Microsoft To Do doesn't keep it.
        let to_do = task.is_some_and(|x| s.task_on_to_do(&x.task.uid));
        let r = ui.add_enabled_ui(task.is_some() && !to_do, |ui| widgets::small_toggle(ui, Icon::Lock, "Private", t, private)).inner;
        let r = if to_do { r.on_disabled_hover_text(tl!(quatrelle_engine::TODO_DOESNT_KEEP)) } else { why(r) };
        if r.clicked()
            && let Some(x) = task
        {
            acts.push(Action::Run("task.update", json!({"uid": x.task.uid, "private": !private})));
        }
        let importance = task.map_or(0, |x| x.task.importance);
        for (icon, label, level) in [(Icon::Important, "High Importance", 1), (Icon::LowImportance, "Low Importance", -1)] {
            let r = ui.add_enabled_ui(task.is_some(), |ui| widgets::small_toggle(ui, icon, label, t, importance == level && task.is_some())).inner;
            if why(r).clicked()
                && let Some(x) = task
            {
                let to = if importance == level { 0 } else { level };
                acts.push(Action::Run("task.update", json!({"uid": x.task.uid, "importance": to})));
            }
        }
    });
}
