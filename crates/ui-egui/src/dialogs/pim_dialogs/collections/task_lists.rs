// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tasks' Folder tab and Delete: a new task list's name, another name for one, whether to delete
//! one with its tasks, and whether to delete a task (each always asked).

use quatrelle_engine::model::pim::{TASK_LIST_NAME_CHARS, plain_name};

use super::*;
use crate::dialogs::{buttons, danger_buttons, title};

/// What's asked of a task list (`list`: its My Tasks id).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskListAsk {
    New,
    Rename { list: String },
    Delete { list: String, tasks: usize },
}

/// A task list made, renamed or deleted: the account, what's asked, the name typed (the list's
/// own when it's deleted) and what the engine said against it.
#[derive(Clone, Debug)]
pub struct TaskListForm {
    pub account: String,
    pub ask: TaskListAsk,
    pub name: String,
    pub error: Option<String>,
}

impl TaskListForm {
    /// A question to answer before going on (read as an alert).
    pub fn deleting(&self) -> bool {
        matches!(self.ask, TaskListAsk::Delete { .. })
    }
}

impl Dialog {
    pub fn new_task_list(account: &str) -> Dialog {
        Dialog::TaskListChange(Box::new(TaskListForm { account: account.to_string(), ask: TaskListAsk::New, name: String::new(), error: None }))
    }

    /// Rename `list`, its name made plain to start from.
    pub fn rename_task_list(list: &quatrelle_engine::TaskList) -> Dialog {
        let name: String = plain_name(&list.name).chars().take(TASK_LIST_NAME_CHARS).collect();
        let ask = TaskListAsk::Rename { list: list.id.clone() };
        Dialog::TaskListChange(Box::new(TaskListForm { account: list.account.clone().unwrap_or_default(), ask, name, error: None }))
    }

    /// Whether to delete `list` and the tasks this computer has of it.
    pub fn delete_task_list(s: &Session, list: &quatrelle_engine::TaskList) -> Dialog {
        let tasks = s.todo_for(&list.id, "", true).len();
        let ask = TaskListAsk::Delete { list: list.id.clone(), tasks };
        Dialog::TaskListChange(Box::new(TaskListForm {
            account: list.account.clone().unwrap_or_default(),
            ask,
            name: plain_name(&list.name),
            error: None,
        }))
    }
}

/// New task list or Rename task list (its name, one line), or Delete task list (a question that
/// says what goes with it).
pub(crate) fn draw_task_list_change(ui: &mut Ui, f: &mut TaskListForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    let server = s.task_list_server(&f.account);
    let on_server = server.is_some_and(|x| x != quatrelle_engine::TaskListServer::Here);
    if let TaskListAsk::Delete { list, tasks } = &f.ask {
        ui.set_width(400.0);
        title(ui, t, "Delete task list");
        let text = tf!("Delete the task list {name} and the {count} tasks in it?", name = f.name, count = tasks);
        ui.add(egui::Label::new(RichText::new(text).color(t.dim)).wrap());
        let after = match server {
            Some(quatrelle_engine::TaskListServer::Exchange) => tl!("On Exchange they go to Deleted Items."),
            Some(quatrelle_engine::TaskListServer::Graph) => tl!("On Microsoft To Do the list is deleted at the next sync, with its tasks."),
            Some(quatrelle_engine::TaskListServer::Dav) => {
                tl!("The list is deleted on its server at the next sync, with its tasks.")
            }
            _ => tl!("They can't be brought back from Quatrelle."),
        };
        ui.add(egui::Label::new(RichText::new(after).color(t.dim).small()).wrap());
        if let Some(e) = &f.error {
            ui.label(RichText::new(e.as_str()).color(t.danger).small());
        }
        let (ok, cancel) = danger_buttons(ui, t, "Delete", true);
        if ok {
            f.error = None;
            acts.push(Action::Submit("taskList.delete", json!({"list": list})));
        }
        return !cancel;
    }
    let renaming = matches!(f.ask, TaskListAsk::Rename { .. });
    ui.set_width(360.0);
    title(ui, t, if renaming { "Rename task list" } else { "New task list" });
    if !renaming {
        let who = s.account(&f.account).map(|a| a.config.email.clone()).unwrap_or_default();
        ui.label(RichText::new(tf!("Made in {account}", account = who)).color(t.dim).small());
        if on_server {
            ui.label(RichText::new(tl!("It shows once the server has made it, at the next sync.")).color(t.faint).small());
        }
        ui.add_space(4.0);
    }
    let edit = egui::TextEdit::singleline(&mut f.name).hint_text(tl!("Task list name")).char_limit(TASK_LIST_NAME_CHARS).desired_width(f32::INFINITY);
    let r = ui.add(edit);
    if ui.memory(|m| m.focused().is_none()) {
        r.request_focus();
    }
    if let Some(e) = &f.error {
        ui.label(RichText::new(e.as_str()).color(t.danger).small());
    }
    let ready = !f.name.trim().is_empty();
    let (ok, cancel) = buttons(ui, t, if renaming { "Rename" } else { "Create" }, ready);
    if ok {
        f.error = None;
        let name = f.name.trim();
        match &f.ask {
            TaskListAsk::Rename { list } => acts.push(Action::Submit("taskList.rename", json!({"list": list, "name": name}))),
            _ => acts.push(Action::Submit("taskList.create", json!({"account": f.account, "name": name}))),
        }
    }
    !cancel
}

/// Delete pressed on a task, or Remove from List: whether to delete it (and, kept on Exchange,
/// there too), which can't be undone here.
pub(crate) fn draw_delete_task(ui: &mut Ui, uid: &str, subject: &str, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(380.0);
    if subject.trim().is_empty() {
        title(ui, t, "Delete this task?");
    } else {
        title(ui, t, &tf!("Delete “{name}”?", name = subject));
    }
    // A CalDAV server's own lists alone: those kept on this computer stay off it.
    let dav = quatrelle_engine::TaskListServer::Dav;
    let server =
        s.task_ref(uid).and_then(|r| s.task_list_server(r.account).filter(|x| *x != dav || quatrelle_engine::model::pim::is_dav_task_list(r.list)));
    let text = match server {
        Some(quatrelle_engine::TaskListServer::Exchange) => {
            tl!("This task will be deleted here and on the Exchange server, where it goes to Deleted Items.")
        }
        Some(quatrelle_engine::TaskListServer::Graph) => tl!("This task will be deleted here and on Microsoft To Do."),
        Some(quatrelle_engine::TaskListServer::Dav) => tl!("This task will be deleted here and on its server."),
        _ => tl!("This task will be deleted. This can't be undone."),
    };
    ui.add(egui::Label::new(RichText::new(text).color(t.dim)).wrap());
    let (ok, cancel) = danger_buttons(ui, t, "Delete", true);
    if ok {
        acts.push(Action::Run("task.delete", json!({"uid": uid})));
        return false;
    }
    !cancel
}
