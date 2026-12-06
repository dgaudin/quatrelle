// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Follow Up › Custom… and Add Reminder…: a flagged message's title, its start and due days
//! and the time its reminder rings, as Outlook's small Follow Up window has them; or a task's
//! start and due days and its reminder (Tasks › Follow Up › Custom…); or the due day and the
//! reminder of the message being written, for its copy in Sent once it's sent (adapted from
//! upstream d2f0df6).

use quatrelle_engine::model::dates;
use serde_json::Value;

use super::*;
use crate::pim_dialogs::pickers;

/// The form as typed: days as `YYYY-MM-DD`, the reminder's time as `YYYY-MM-DDTHH:MM`.
#[derive(Clone, Debug, Default)]
pub struct FollowUpForm {
    pub start: String,
    pub due: String,
    /// The flag's title as typed, and as it was when the form opened (to tell an untouched one
    /// from a cleared one: an untouched empty one is left to the server's own, the subject).
    pub title: String,
    pub title0: String,
    pub remind: bool,
    pub remind_day: String,
    pub remind_time: String,
    /// Custom… (the dates and the reminder) or Add Reminder… (the reminder alone).
    pub dates: bool,
    pub error: Option<String>,
    /// The message the change is for when it isn't the list's selection: the To-Do List's row or
    /// the To-Do bar's entry the menu was opened on, by its key (`mail.flag`'s `key`).
    pub key: Option<String>,
    /// A task's uid, when the form is for a task (`task.update`): no title then, the task's
    /// subject is its own.
    pub task: Option<String>,
    /// For the message being written (`compose.update`'s `followUp`): its due day and its
    /// reminder alone.
    pub compose: bool,
}

impl FollowUpForm {
    /// The form filled in from the message's follow-up, as the server or this computer has it:
    /// the one `key` names (a To-Do List row), else the selected one. A `key` that doesn't
    /// resolve gets an empty form, not the selection's: the change is for that row alone.
    pub fn of(s: &Session, dates: bool, key: Option<&str>) -> FollowUpForm {
        let keyed = key.and_then(|k| s.message_by_id(k));
        let m = match (&key, &keyed) {
            (Some(_), _) => keyed.as_deref(),
            (None, _) => keyed.as_deref().or_else(|| s.first_selected()),
        };
        let Some(m) = m else {
            return FollowUpForm { dates, key: key.map(str::to_string), ..Default::default() };
        };
        let day = |d: Option<i64>| d.map(pickers::text_of).unwrap_or_default();
        let (remind_day, remind_time) = match s.follow_up_reminder(m) {
            Some(at) => {
                let c = dates::civil(at, &s.clock);
                (format!("{:04}-{:02}-{:02}", c.year, c.month, c.day), format!("{:02}:{:02}", c.hour, c.minute))
            }
            None => (String::new(), String::new()),
        };
        let title = s.follow_up_title(m).unwrap_or_default().to_string();
        FollowUpForm {
            start: day(s.follow_up_start(m)),
            due: day(s.follow_up_due(m)),
            title: title.clone(),
            title0: title,
            remind: s.follow_up_reminder(m).is_some(),
            remind_day,
            remind_time,
            dates,
            error: None,
            key: key.map(str::to_string),
            task: None,
            compose: false,
        }
    }

    /// Custom… (`dates`) or Add Reminder… for the message being written, as it's flagged. A
    /// reminder not set yet is offered at eight in the morning of its day (today without one), or
    /// at the next full hour once that's passed.
    pub fn for_compose(c: &Compose, clock: &dates::Clock, dates: bool) -> FollowUpForm {
        let f = c.follow_up.unwrap_or_default();
        let today = dates::today(clock);
        let at = f.reminder.unwrap_or_else(|| {
            let eight = clock.utc(f.due.unwrap_or(today).saturating_mul(86_400).saturating_add(8 * 3600));
            if eight > clock.now { eight } else { (clock.now.div_euclid(3600) + 1).saturating_mul(3600) }
        });
        let when = dates::civil(at, clock);
        FollowUpForm {
            due: f.due.map(pickers::text_of).unwrap_or_default(),
            // Add Reminder… is for the reminder: it's on as the form opens.
            remind: f.reminder.is_some() || !dates,
            remind_day: format!("{:04}-{:02}-{:02}", when.year, when.month, when.day),
            remind_time: format!("{:02}:{:02}", when.hour, when.minute),
            dates,
            compose: true,
            ..Default::default()
        }
    }

    /// Custom… for task `uid`: its start and due days and its reminder, as it has them.
    pub fn of_task(s: &Session, uid: &str) -> FollowUpForm {
        let Some(t) = s.find_task(uid) else {
            return FollowUpForm { dates: true, task: Some(uid.to_string()), ..Default::default() };
        };
        let day = |d: Option<i64>| d.map(pickers::text_of).unwrap_or_default();
        let (remind_day, remind_time) = match t.task.reminder {
            Some(at) => {
                let c = dates::civil(at, &s.clock);
                (format!("{:04}-{:02}-{:02}", c.year, c.month, c.day), format!("{:02}:{:02}", c.hour, c.minute))
            }
            None => (String::new(), String::new()),
        };
        FollowUpForm {
            start: day(t.task.start),
            due: day(t.task.due),
            remind: t.task.reminder.is_some(),
            remind_day,
            remind_time,
            dates: true,
            task: Some(uid.to_string()),
            ..Default::default()
        }
    }

    /// The command the form's OK runs, with its params: `task.update` for a task, else
    /// `mail.flag` ([`Self::params`]).
    pub(crate) fn command(&self) -> (&'static str, Value) {
        if self.compose {
            return ("compose.update", json!({"followUp": self.follow_up()}));
        }
        let Some(uid) = &self.task else { return ("mail.flag", self.params()) };
        let day = |text: &str| {
            let text = text.trim();
            if text.is_empty() { json!("none") } else { json!(text) }
        };
        let reminder = if self.remind { json!(format!("{}T{}", self.remind_day.trim(), self.remind_time.trim())) } else { Value::Null };
        ("task.update", json!({"uid": uid, "start": day(&self.start), "due": day(&self.due), "reminder": reminder}))
    }

    /// What `mail.flag` is given: the message's `key` when the form was opened on a To-Do List
    /// row or a To-Do bar entry, the days (`none` for an empty one), the title (`none` for an
    /// emptied one; an untouched empty one is left out, so the server's own title stays), and
    /// the reminder's time, or `false` for none.
    pub(crate) fn params(&self) -> Value {
        let day = |text: &str| {
            let text = text.trim();
            if text.is_empty() { json!("none") } else { json!(text) }
        };
        let reminder = if self.remind { json!(format!("{}T{}", self.remind_day.trim(), self.remind_time.trim())) } else { json!(false) };
        let mut p = if self.dates {
            json!({ "start": day(&self.start), "due": day(&self.due), "reminder": reminder })
        } else {
            json!({ "reminder": reminder })
        };
        if self.dates
            && let Some(o) = p.as_object_mut()
        {
            let title = self.title.trim();
            if self.title != self.title0 || !title.is_empty() {
                o.insert("title".into(), if title.is_empty() { json!("none") } else { json!(title.chars().take(255).collect::<String>()) });
            }
        }
        if let (Some(k), Some(o)) = (&self.key, p.as_object_mut()) {
            o.insert("key".into(), json!(k));
        }
        p
    }

    /// What `compose.update` is given as its `followUp`: the due day (`none` for an empty one) and
    /// the reminder's time, or `none`.
    fn follow_up(&self) -> Value {
        let due = self.due.trim();
        let reminder = if self.remind { json!(format!("{}T{}", self.remind_day.trim(), self.remind_time.trim())) } else { json!("none") };
        json!({"due": if due.is_empty() { "none" } else { due }, "reminder": reminder})
    }

    /// Says what's wrong with the form, if anything: days as `YYYY-MM-DD`, a reminder's time as
    /// `HH:MM`.
    pub(crate) fn check(&self) -> Option<String> {
        if self.dates {
            let mut days = Vec::new();
            for (name, label, text) in [("start", tl!("Start date"), &self.start), ("due", tl!("Due date"), &self.due)] {
                if !text.trim().is_empty() {
                    match pickers::day_of(text) {
                        Some(d) => days.push((name, d)),
                        None => return Some(tf!("`{name}` is a day, YYYY-MM-DD", name = label)),
                    }
                }
            }
            // A start after the due makes no task.
            if let [(s_name, s), (d_name, d)] = days.as_slice()
                && s > d
            {
                let _ = (s_name, d_name);
                return Some(tf!("The start date is after the due date"));
            }
        }
        if self.remind {
            let time = self.remind_time.trim();
            let ok = time.len() == 5
                && time.get(2..3) == Some(":")
                && time.get(0..2).and_then(|h| h.parse::<u32>().ok()).is_some_and(|h| h <= 23)
                && time.get(3..5).and_then(|m| m.parse::<u32>().ok()).is_some_and(|m| m <= 59);
            if pickers::day_of(&self.remind_day).is_none() || !ok {
                return Some(tl!("The reminder is a day (YYYY-MM-DD) and a time (HH:MM)").to_string());
            }
        }
        None
    }
}

pub(super) fn draw(ui: &mut Ui, d: &mut Dialog, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    let Dialog::FollowUp(f) = d else { return true };
    ui.set_width(380.0);
    title(ui, t, if f.dates { "Custom Follow Up" } else { "Add Reminder" });
    let today = dates::today(&s.clock);
    if f.dates && f.task.is_none() && !f.compose {
        egui::Grid::new("follow-up-title").num_columns(2).spacing([14.0, 10.0]).show(ui, |ui| {
            ui.label(RichText::new(tl!("Title")).color(t.dim));
            ui.add(egui::TextEdit::singleline(&mut f.title).desired_width(280.0).hint_text(tl!("Follow up")));
            ui.end_row();
        });
    }
    if f.dates {
        ui.add_space(4.0);
        egui::Grid::new("follow-up-dates").num_columns(2).spacing([14.0, 10.0]).show(ui, |ui| {
            let start = (!f.compose).then_some(("Start date", &mut f.start, "follow-up-start"));
            for (label, text, id) in start.into_iter().chain([("Due date", &mut f.due, "follow-up-due")]) {
                ui.label(RichText::new(tl!(label)).color(t.dim));
                ui.horizontal(|ui| {
                    pickers::date(ui, t, id, text, today);
                    if !text.is_empty() && widgets::tiny_icon_button(ui, crate::icons::Icon::Close, "None", t).clicked() {
                        text.clear();
                    }
                });
                ui.end_row();
            }
        });
        ui.add_space(4.0);
    }
    ui.horizontal(|ui| {
        ui.checkbox(&mut f.remind, tl!("Reminder"));
        if f.remind {
            pickers::date(ui, t, "follow-up-remind", &mut f.remind_day, today);
            pickers::time(ui, t, &mut f.remind_time);
        }
    });
    if let Some(e) = &f.error {
        ui.label(RichText::new(e.as_str()).color(t.danger).small());
    }
    let (ok, cancel) = buttons(ui, t, "OK", true);
    if ok {
        match f.check() {
            Some(e) => f.error = Some(e),
            None => {
                f.error = None;
                let (id, p) = f.command();
                acts.push(Action::Run(id, p));
            }
        }
    }
    !(cancel || (ok && f.error.is_none()))
}
