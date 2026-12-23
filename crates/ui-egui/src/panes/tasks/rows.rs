// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The rows of the Tasks list: the Detailed view's columns, and the Simple List's rows (a task,
//! or a flagged message), each with its tick, its marks and its right-click menu.

use super::*;

/// The columns of the Detailed view (Outlook's): subject, status, due date, % complete,
/// categories and the folder it's in.
pub(super) fn detail_header(ui: &mut Ui, t: &Tokens) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_space(30.0);
        for (label, width) in
            [("Subject", 220.0), ("Status", 120.0), ("Due date", 90.0), ("% Complete", 76.0), ("Categories", 120.0), ("In folder", 130.0)]
        {
            ui.add_sized(vec2(width, 18.0), egui::Label::new(RichText::new(tl!(label)).font(theme::bold(12.0)).color(t.dim)).truncate());
        }
    });
    let line = ui.available_rect_before_wrap();
    ui.painter().line_segment([line.left_top(), line.right_top()], egui::Stroke::new(1.0, t.border));
}

/// A row of the Detailed view: its tick and the columns, a click picking it.
pub(super) fn detail_row(s: &Session, tu: &mut TasksUi, t: &Tokens, ui: &mut Ui, r: &TodoRef, today: i64, acts: &mut Vec<Action>) {
    let id = r.uid();
    let done = r.is_complete();
    let late = !done && r.due().is_some_and(|d| d < today);
    let sink = ui.push_id(("task-detail", &id), |ui| {
        ui.horizontal(|ui| {
            let tick = egui::Rect::from_min_size(ui.cursor().min, vec2(18.0, 18.0));
            let tick_resp = ui.interact(tick, ui.scope_id().with(("task-detail-tick", &id)), Sense::click());
            if done {
                ui.painter().circle_filled(tick.center(), 7.0, t.accent);
                icons::paint(ui.painter(), tick.shrink(2.0), Icon::Read, t.on_accent);
            } else {
                ui.painter().circle_stroke(tick.center(), 6.5, egui::Stroke::new(1.3, if late { t.danger } else { t.dim }));
            }
            if tick_resp.clicked() {
                match r {
                    TodoRef::Task(task) if s.task_ref(&task.task.uid).is_some() => {
                        acts.push(Action::Run("task.complete", json!({"uid": task.task.uid, "done": !done})));
                    }
                    TodoRef::Task(_) => {}
                    TodoRef::Mail(mail) => acts.push(Action::Run("mail.flag", json!({"key": mail.key.to_id(), "complete": !done, "on": done}))),
                }
            }
            ui.add_space(4.0);
            ui.add_sized(vec2(220.0, 18.0), egui::Label::new(RichText::new(r.subject()).color(if done { t.faint } else { t.text })).truncate());
            let status = match r {
                TodoRef::Task(task) => tl!(task.task.status.label()).to_string(),
                TodoRef::Mail(mail) => if mail.complete { tl!("Completed") } else { tl!("Flagged") }.to_string(),
            };
            ui.add_sized(vec2(120.0, 18.0), egui::Label::new(RichText::new(status).color(t.dim).small()).truncate());
            let due = r.due().map(short_day).unwrap_or_default();
            ui.add_sized(vec2(90.0, 18.0), egui::Label::new(RichText::new(due).color(if late { t.danger } else { t.dim }).small()).truncate());
            let percent = r.task().map(|task| format!("{} %", task.task.percent)).unwrap_or_default();
            ui.add_sized(vec2(76.0, 18.0), egui::Label::new(RichText::new(percent).color(t.dim).small()).truncate());
            let categories = match r {
                TodoRef::Task(t) => t.task.categories.join(", "),
                TodoRef::Mail(m) => m.categories.join(", "),
            };
            ui.add_sized(vec2(120.0, 18.0), egui::Label::new(RichText::new(categories).color(t.dim).small()).truncate());
            let folder = match r {
                TodoRef::Task(task) => s.task_folder_name(task),
                TodoRef::Mail(mail) => mail.key.folder.clone(),
            };
            ui.add_sized(vec2(130.0, 18.0), egui::Label::new(RichText::new(folder).color(t.dim).small()).truncate());
        })
        .response
        .interact(Sense::click())
    });
    let resp = sink.inner;
    if resp.clicked() {
        tu.selected = Some(id.clone());
    }
    if resp.double_clicked() {
        match r {
            TodoRef::Mail(mail) => acts.push(Action::OpenAlone(mail.key.clone())),
            // A task opens in a window of its own, as Outlook's.
            TodoRef::Task(task) => acts.push(Action::TaskWindow(task.task.uid.clone())),
        }
    }
    resp.context_menu(|ui| match r {
        // Someone else's, read-only: nothing to change.
        TodoRef::Task(task) if s.task_ref(&task.task.uid).is_none() => {
            ui.label(tl!("Read-only: someone else's task"));
        }
        TodoRef::Task(task) => {
            if ui.button(tl!(if done { "Mark as not complete" } else { "Mark Complete" })).clicked() {
                acts.push(Action::Run("task.complete", json!({"uid": task.task.uid, "done": !done})));
                ui.close();
            }
            if task.task.message_id().is_some() && ui.button(tl!("Open the message")).clicked() {
                acts.push(Action::Run("task.openMessage", json!({"uid": task.task.uid})));
                ui.close();
            }
            if ui.button(tl!("Delete")).clicked() {
                acts.push(Action::Dialog(crate::Dialog::ConfirmDeleteTask { uid: task.task.uid.clone(), subject: task.task.subject.clone() }));
                ui.close();
            }
        }
        TodoRef::Mail(mail) => {
            if ui.button(tl!("Open")).clicked() {
                acts.push(Action::OpenAlone(mail.key.clone()));
                ui.close();
            }
            ui.menu_button(tl!("Follow up"), |ui| crate::organize::follow_up_menu(ui, s, t, acts, Some(&mail.key.to_id())));
            if ui.button(tl!("Remove from List")).clicked() {
                acts.push(Action::Run("mail.flag", json!({"key": mail.key.to_id(), "on": false})));
                ui.close();
            }
        }
    });
}

/// One row of the To-Do List: a task, or a flagged message (an envelope, its follow-up).
pub(super) fn row(s: &Session, tu: &mut TasksUi, t: &Tokens, ui: &mut Ui, r: &TodoRef, today: i64, acts: &mut Vec<Action>) {
    match r {
        TodoRef::Task(task) => task_row(s, tu, t, ui, task, today, acts),
        TodoRef::Mail(mail) => mail_row(s, tu, t, ui, mail, today, acts),
    }
}

/// A flagged message: an envelope in place of the task's circle, a tick to mark its follow-up
/// complete, its subject (or the follow-up's title, struck through once done) and its due day
/// with the red flag. A click picks it, a double click opens it; right-click gives Follow Up,
/// Mark Complete, Remove from List and Open.
fn mail_row(s: &Session, tu: &mut TasksUi, t: &Tokens, ui: &mut Ui, mail: &quatrelle_engine::FlaggedMail, today: i64, acts: &mut Vec<Action>) {
    let rtl = i18n::current().rtl();
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    let id = mail.key.to_id();
    let picked = tu.selected.as_deref() == Some(id.as_str());
    if picked || resp.hovered() {
        ui.painter().rect_filled(rect.shrink2(vec2(6.0, 1.0)), 4.0, if picked { t.accent_soft } else { t.hover });
    }
    let at = |from: f32| if rtl { rect.right() - from } else { rect.left() + from };
    let done = mail.complete;
    let late = !done && mail.due.is_some_and(|d| d < today);
    // The envelope, where a task has its circle.
    let mail_icon = egui::Rect::from_center_size(pos2(at(26.0), rect.center().y), vec2(18.0, 18.0));
    icons::paint(ui.painter(), mail_icon, Icon::Unread, if done { t.faint } else { t.dim });
    // Its tick: a ring, filled once its follow-up is done.
    let tick = egui::Rect::from_center_size(pos2(at(50.0), rect.center().y), vec2(16.0, 16.0));
    let tick_resp = ui.interact(tick.expand(3.0), ui.scope_id().with(("mail-tick", &id)), Sense::click()).on_hover_text(tl!(if done {
        "Mark as not complete"
    } else {
        "Mark Complete"
    }));
    if done {
        ui.painter().circle_filled(tick.center(), 8.0, t.accent);
        icons::paint(ui.painter(), tick.shrink(3.0), Icon::Read, t.on_accent);
    } else {
        ui.painter().circle_stroke(tick.center(), 7.5, egui::Stroke::new(1.5, if late { t.danger } else { t.dim }));
        if tick_resp.hovered() {
            icons::paint(ui.painter(), tick.shrink(3.0), Icon::Read, t.faint);
        }
    }
    if tick_resp.clicked() {
        let p = if done { json!({"key": id, "on": true}) } else { json!({"key": id, "complete": true}) };
        acts.push(Action::Run("mail.flag", p));
    }
    // The far side: the due day, then the red flag.
    let mut edge = 18.0;
    let side = |from: f32, w: f32| {
        let x = if rtl { rect.left() + from } else { rect.right() - from - w };
        egui::Rect::from_min_size(pos2(x, rect.center().y - 9.0), vec2(w, 18.0))
    };
    if let Some(due) = mail.due {
        let text = short_day(due);
        let color = if late {
            t.danger
        } else if done {
            t.faint
        } else {
            t.dim
        };
        let g = widgets::one_line(ui, &text, theme::regular(12.0), color, 110.0);
        let w = g.size().x;
        ui.painter().galley(side(edge, w).left_center() - vec2(0.0, g.size().y / 2.0), g, color);
        edge += w + 12.0;
    }
    let flag = side(edge, 16.0);
    icons::paint(ui.painter(), flag, Icon::Flag, t.flag);
    ui.interact(flag, ui.scope_id().with(("mail-flag", &id)), Sense::hover()).on_hover_text(tl!("Follow up"));
    edge += 22.0;
    // The subject (its follow-up's title when one was set), in what's left.
    let room = (rect.width() - 72.0 - edge).max(40.0);
    let color = if done {
        t.faint
    } else if late {
        t.danger
    } else {
        t.text
    };
    let g = widgets::one_line(ui, &mail.subject, theme::regular(14.0), color, room);
    let size = g.size();
    let x = if rtl { at(72.0) - size.x } else { at(72.0) };
    let top = pos2(x, rect.center().y - size.y / 2.0);
    if done {
        ui.painter().line_segment([pos2(top.x, rect.center().y), pos2(top.x + size.x, rect.center().y)], egui::Stroke::new(1.0, t.faint));
    }
    ui.painter().galley(top, g, color);
    if resp.clicked() {
        tu.selected = Some(id.clone());
    }
    if resp.double_clicked() {
        acts.push(Action::OpenAlone(mail.key.clone()));
    }
    resp.context_menu(|ui| {
        if ui.button((widgets::menu_icon(Some(Icon::Unread)), tl!("Open"))).clicked() {
            acts.push(Action::OpenAlone(mail.key.clone()));
            ui.close();
        }
        ui.menu_button((widgets::menu_icon(Some(Icon::Flag)), tl!("Follow up")), |ui| {
            crate::organize::follow_up_menu(ui, s, t, acts, Some(&id));
        });
        if ui.button((widgets::menu_icon(Some(Icon::Complete)), tl!(if done { "Mark as not complete" } else { "Mark Complete" }))).clicked() {
            let p = if done { json!({"key": id, "on": true}) } else { json!({"key": id, "complete": true}) };
            acts.push(Action::Run("mail.flag", p));
            ui.close();
        }
        if ui.button((widgets::menu_icon(Some(Icon::Delete)), tl!("Remove from List"))).clicked() {
            if picked {
                tu.selected = None;
            }
            acts.push(Action::Run("mail.flag", json!({"key": id, "on": false})));
            ui.close();
        }
    });
}

/// One task: its tick, its subject (struck through once done, red once late), and on the far
/// side its due day, priority, reminder and categories. A click picks it; right-click gives
/// Mark Complete and Delete.
fn task_row(s: &Session, tu: &mut TasksUi, t: &Tokens, ui: &mut Ui, r: &TaskRef, today: i64, acts: &mut Vec<Action>) {
    let task = &r.task;
    let rtl = i18n::current().rtl();
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    let picked = tu.selected.as_deref() == Some(task.uid.as_str());
    if picked || resp.hovered() {
        ui.painter().rect_filled(rect.shrink2(vec2(6.0, 1.0)), 4.0, if picked { t.accent_soft } else { t.hover });
    }
    // Positions from the row's start (its right in a right-to-left language).
    let at = |from: f32| if rtl { rect.right() - from } else { rect.left() + from };
    let done = task.is_complete();
    let late = task.is_overdue(today);
    // The tick: a ring, filled with a tick once done (or shown faintly under the pointer).
    let tick = egui::Rect::from_center_size(pos2(at(26.0), rect.center().y), vec2(18.0, 18.0));
    let tick_resp = ui.interact(tick.expand(3.0), ui.scope_id().with(("task-tick", &task.uid)), Sense::click()).on_hover_text(tl!(if done {
        "Mark as not complete"
    } else {
        "Mark Complete"
    }));
    if done {
        ui.painter().circle_filled(tick.center(), 9.0, t.accent);
        icons::paint(ui.painter(), tick.shrink(3.0), Icon::Read, t.on_accent);
    } else {
        ui.painter().circle_stroke(tick.center(), 8.5, egui::Stroke::new(1.5, if late { t.danger } else { t.dim }));
        if tick_resp.hovered() {
            icons::paint(ui.painter(), tick.shrink(3.0), Icon::Read, t.faint);
        }
    }
    // Someone else's task (kept apart, read-only) isn't ticked from here.
    let theirs = s.task_ref(&task.uid).is_none();
    if tick_resp.clicked() && !theirs {
        acts.push(Action::Run("task.complete", json!({"uid": task.uid, "done": !done})));
    }
    // The far side, from the edge in: due day, then the marks.
    let mut edge = 18.0;
    let side = |from: f32, w: f32| {
        let x = if rtl { rect.left() + from } else { rect.right() - from - w };
        egui::Rect::from_min_size(pos2(x, rect.center().y - 9.0), vec2(w, 18.0))
    };
    if let Some(due) = task.due {
        let text = short_day(due);
        let color = if late {
            t.danger
        } else if done {
            t.faint
        } else {
            t.dim
        };
        let g = widgets::one_line(ui, &text, theme::regular(12.0), color, 110.0);
        let w = g.size().x;
        ui.painter().galley(side(edge, w).left_center() - vec2(0.0, g.size().y / 2.0), g, color);
        edge += w + 12.0;
    }
    let mut mark = |icon: Icon, color: egui::Color32, tip: &str| {
        let r = side(edge, 16.0);
        icons::paint(ui.painter(), r, icon, color);
        ui.interact(r, ui.scope_id().with(("task-mark", &task.uid, tip)), Sense::hover()).on_hover_text(tl!(tip));
        edge += 22.0;
    };
    if task.reminder.is_some() {
        mark(Icon::Reminder, t.dim, "Reminder");
    }
    match task.importance {
        1.. => mark(Icon::Important, t.danger, "High Importance"),
        ..0 => mark(Icon::LowImportance, t.accent, "Low Importance"),
        0 => {}
    }
    for c in task.categories.iter().take(3) {
        let dot = side(edge, 10.0);
        ui.painter().circle_filled(dot.center(), 5.0, theme::category_color(s.category_color_of(c), t.dark));
        ui.interact(dot, ui.scope_id().with(("task-category", &task.uid, c)), Sense::hover()).on_hover_text(c);
        edge += 16.0;
    }
    // The subject, in what's left.
    let room = (rect.width() - 48.0 - edge).max(40.0);
    let color = if done {
        t.faint
    } else if late {
        t.danger
    } else {
        t.text
    };
    let g = widgets::one_line(ui, &task.subject, theme::regular(14.0), color, room);
    let size = g.size();
    let x = if rtl { at(48.0) - size.x } else { at(48.0) };
    let top = pos2(x, rect.center().y - size.y / 2.0);
    if done {
        let y = rect.center().y;
        ui.painter().line_segment([pos2(top.x, y), pos2(top.x + size.x, y)], egui::Stroke::new(1.0, t.faint));
    }
    ui.painter().galley(top, g, color);
    if resp.clicked() {
        tu.selected = Some(task.uid.clone());
    }
    // A double click opens it in a window of its own, as Outlook's.
    if resp.double_clicked() && !theirs {
        acts.push(Action::TaskWindow(task.uid.clone()));
    }
    resp.context_menu(|ui| {
        if theirs {
            ui.label(tl!("Read-only: someone else's task"));
            return;
        }
        if ui.button((widgets::menu_icon(Some(Icon::Complete)), tl!(if done { "Mark as not complete" } else { "Mark Complete" }))).clicked() {
            acts.push(Action::Run("task.complete", json!({"uid": task.uid, "done": !done})));
            ui.close();
        }
        // Made from a message: it opens, found on this computer.
        if task.message_id().is_some() && ui.button((widgets::menu_icon(Some(Icon::Unread)), tl!("Open the message"))).clicked() {
            acts.push(Action::Run("task.openMessage", json!({"uid": task.uid})));
            ui.close();
        }
        if ui.button((widgets::menu_icon(Some(Icon::Delete)), tl!("Delete"))).clicked() {
            // Asked first, as Delete in the ribbon asks.
            acts.push(Action::Dialog(crate::Dialog::ConfirmDeleteTask { uid: task.uid.clone(), subject: task.subject.clone() }));
            ui.close();
        }
    });
}
