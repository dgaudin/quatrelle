// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Outlook's Tasks: things to do, with the day they start and the day they're due, where they
//! stand and how far along, a priority and a reminder — kept with an account's calendar
//! (Exchange's Tasks folder, [MS-OXOTASK]) or on this computer.
//!
//! Days are days since 1970 (a task's dates have no time of day, as Outlook's), the reminder a
//! moment (Unix seconds).

use serde::{Deserialize, Serialize};

pub mod repeat;

/// Where a task stands, as Outlook's Status has it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskStatus {
    #[default]
    NotStarted,
    InProgress,
    Completed,
    WaitingOnOthers,
    Deferred,
}

impl TaskStatus {
    pub const ALL: [TaskStatus; 5] =
        [TaskStatus::NotStarted, TaskStatus::InProgress, TaskStatus::Completed, TaskStatus::WaitingOnOthers, TaskStatus::Deferred];

    /// As EWS (and the commands) name it.
    pub fn name(self) -> &'static str {
        match self {
            TaskStatus::NotStarted => "NotStarted",
            TaskStatus::InProgress => "InProgress",
            TaskStatus::Completed => "Completed",
            TaskStatus::WaitingOnOthers => "WaitingOnOthers",
            TaskStatus::Deferred => "Deferred",
        }
    }

    /// From its name, in any case.
    pub fn named(name: &str) -> Option<TaskStatus> {
        TaskStatus::ALL.into_iter().find(|s| s.name().eq_ignore_ascii_case(name.trim()))
    }

    /// As the interface says it (a key of the interface's catalogs).
    pub fn label(self) -> &'static str {
        match self {
            TaskStatus::NotStarted => "Not Started",
            TaskStatus::InProgress => "In Progress",
            TaskStatus::Completed => "Completed",
            TaskStatus::WaitingOnOthers => "Waiting on someone else",
            TaskStatus::Deferred => "Deferred",
        }
    }
}

/// A task.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Task {
    pub uid: String,
    pub subject: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// The day it starts, and the day it's due.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due: Option<i64>,
    /// The time of the day it's due by, in minutes from midnight where the user is (a CalDAV
    /// server's task may have one, or a task kept here); `None`: any time that day, as Outlook's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_time: Option<u16>,
    pub status: TaskStatus,
    /// How far along it is, 0 to 100 (100 once it's complete).
    pub percent: u8,
    /// The day it was completed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed: Option<i64>,
    /// Its priority as the mail's importance: 1 high, -1 low, 0 normal.
    pub importance: i8,
    /// When its reminder comes; `None`: no reminder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reminder: Option<i64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub private: bool,
    /// Which kind of private it is, while it's private.
    #[serde(skip_serializing_if = "crate::ical::PrivateKind::is_plain")]
    pub private_kind: crate::ical::PrivateKind,
    /// How it repeats (an RFC 5545 rule): this task is the occurrence to do, and marked complete
    /// it goes on to the next ([`repeat`]). A rule Quatrelle can't follow is kept as it came.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rrule: Option<String>,
    /// Its rule's periods count from the day the last one was done (Outlook's "regenerate"), not
    /// from the days it was due.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub after_done: bool,
    /// The task it's a step of (its uid in the same account), on a CalDAV server or kept here;
    /// one not found, or a loop, makes it a task like any other.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub parent: String,
    /// When it was last changed (Unix seconds).
    pub modified: i64,
    /// The message it was made from (Create task): its `Message-ID`, without its `<>`
    /// ([`Task::set_message`]). Kept on this computer for an account whose tasks are kept here;
    /// an Exchange account's tasks keep none (Outlook keeps the message in the task as a file,
    /// which Quatrelle doesn't write). A task's calendar file says it as its `URL`, a `mid:`
    /// address (RFC 2392).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub message: String,
}

/// The longest `Message-ID` a task's link to its message keeps (RFC 5322 §2.1.1's line).
pub const MESSAGE_ID_MAX: usize = 998;

impl Task {
    pub fn is_complete(&self) -> bool {
        self.status == TaskStatus::Completed
    }

    /// The `Message-ID` of the message it was made from, when its link reads as one (a damaged
    /// file's is no link).
    pub fn message_id(&self) -> Option<&str> {
        let id = self.message.as_str();
        (!id.is_empty() && id.len() <= MESSAGE_ID_MAX && !id.chars().any(|c| c.is_control() || c.is_whitespace())).then_some(id)
    }

    /// Link it to the message with this `Message-ID` (with or without its `<>`), as the message
    /// list compares ids ([`crate::thread::norm_id`]). An id that's empty, too long or holds a
    /// control character links nothing, and the link it had stays: whether it was linked.
    pub fn set_message(&mut self, id: &str) -> bool {
        let id = id.trim();
        if id.len() > MESSAGE_ID_MAX || id.chars().any(char::is_control) {
            return false;
        }
        let id = crate::thread::norm_id(id);
        if id.is_empty() {
            return false;
        }
        self.message = id;
        true
    }

    /// Due before `today` and not done: Outlook shows it in red.
    pub fn is_overdue(&self, today: i64) -> bool {
        !self.is_complete() && self.due.is_some_and(|d| d < today)
    }

    /// Mark it complete on `today` (its reminder done with), or not complete again, as
    /// Outlook's Mark Complete and its tick in the list.
    pub fn set_complete(&mut self, done: bool, today: i64) {
        if done {
            self.status = TaskStatus::Completed;
            self.percent = 100;
            self.completed = Some(today);
            self.reminder = None;
        } else if self.is_complete() {
            self.status = TaskStatus::NotStarted;
            self.percent = 0;
            self.completed = None;
        }
    }

    /// Its status and how far along it is kept in step as Outlook keeps them: 100% is
    /// complete and complete is 100%; begun is in progress, and not started is 0%. `percent_set`:
    /// the percentage is what was just changed (else the status was).
    pub fn settle(&mut self, percent_set: bool, today: i64) {
        self.percent = self.percent.min(100);
        if percent_set {
            match self.percent {
                100 => self.set_complete(true, today),
                0 if self.status == TaskStatus::Completed => self.set_complete(false, today),
                0 if self.status == TaskStatus::InProgress => self.status = TaskStatus::NotStarted,
                0 => {}
                _ if matches!(self.status, TaskStatus::NotStarted | TaskStatus::Completed) => {
                    self.status = TaskStatus::InProgress;
                    self.completed = None;
                }
                _ => {}
            }
        } else {
            match self.status {
                TaskStatus::Completed => self.set_complete(true, today),
                TaskStatus::NotStarted => {
                    self.percent = 0;
                    self.completed = None;
                }
                _ => {
                    if self.percent == 100 {
                        self.percent = 0;
                    }
                    self.completed = None;
                }
            }
        }
    }
}

/// What a read of a task from its server cut or didn't read: those fields are never written
/// back (a write would send the server the truncated copy), editing them here is refused, and a
/// move to another To Do list isn't made on the server (the copy wouldn't be complete).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskCut {
    /// The notes were longer than the bound: the server's copy is longer than what's kept.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notes: bool,
    /// More categories than the bound, or one longer than its bound.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub categories: bool,
    /// The repeat rule was there but couldn't be read: its `recurrence` is never sent back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recurrence: bool,
    /// The server has something Quatrelle doesn't read of the task (attachments, checklist
    /// items, linked resources), or its subject was past the bound.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unreadable: bool,
}

fn cut_is_empty(c: &TaskCut) -> bool {
    c.is_empty()
}

fn changed_is_zero(c: &u32) -> bool {
    *c == 0
}

impl TaskCut {
    /// Nothing was cut or unread: the task's server copy is whole.
    pub fn is_empty(self) -> bool {
        !(self.notes || self.categories || self.recurrence || self.unreadable)
    }
}

/// The fields of a task changed here since it was read from its server, as bits of
/// [`CH_SUBJECT`] and the rest: a PATCH to Microsoft To Do sends only those, so a change made
/// elsewhere (a phone) to another field isn't overwritten.
pub const CH_SUBJECT: u32 = 1;
pub const CH_NOTES: u32 = 1 << 1;
pub const CH_START: u32 = 1 << 2;
pub const CH_DUE: u32 = 1 << 3;
pub const CH_STATUS: u32 = 1 << 4;
pub const CH_IMPORTANCE: u32 = 1 << 5;
pub const CH_REMINDER: u32 = 1 << 6;
pub const CH_CATEGORIES: u32 = 1 << 7;
pub const CH_PRIVATE: u32 = 1 << 8;
/// How it repeats: its rule, or that it counts from the day it was done.
pub const CH_REPEAT: u32 = 1 << 9;
pub const CH_PARENT: u32 = 1 << 10;
/// Every field: a task made here is sent whole.
pub const CH_ALL: u32 = (1 << 11) - 1;

/// The fields that differ between two copies of a task, as `CH_*` bits: what a change to one
/// field of it has to send.
pub fn changed_fields(before: &Task, after: &Task) -> u32 {
    let mut bits = 0;
    for (differs, bit) in [
        (before.subject != after.subject, CH_SUBJECT),
        (before.notes != after.notes, CH_NOTES),
        (before.start != after.start, CH_START),
        ((before.due, before.due_time) != (after.due, after.due_time), CH_DUE),
        (before.status != after.status || before.percent != after.percent || before.completed != after.completed, CH_STATUS),
        (before.importance != after.importance, CH_IMPORTANCE),
        (before.reminder != after.reminder, CH_REMINDER),
        (before.categories != after.categories, CH_CATEGORIES),
        ((before.private, before.private_kind) != (after.private, after.private_kind), CH_PRIVATE),
        ((&before.rrule, before.after_done) != (&after.rrule, after.after_done), CH_REPEAT),
        (before.parent != after.parent, CH_PARENT),
    ] {
        if differs {
            bits |= bit;
        }
    }
    bits
}

/// Put `from`'s fields named by `bits` (`CH_*`) in `into`; the others stay.
pub fn take_fields(into: &mut Task, from: &Task, bits: u32) {
    let on = |bit: u32| bits & bit != 0;
    if on(CH_SUBJECT) {
        into.subject.clone_from(&from.subject);
    }
    if on(CH_NOTES) {
        into.notes.clone_from(&from.notes);
    }
    if on(CH_START) {
        into.start = from.start;
    }
    if on(CH_DUE) {
        (into.due, into.due_time) = (from.due, from.due_time);
    }
    if on(CH_STATUS) {
        (into.status, into.percent, into.completed) = (from.status, from.percent, from.completed);
    }
    if on(CH_IMPORTANCE) {
        into.importance = from.importance;
    }
    if on(CH_REMINDER) {
        into.reminder = from.reminder;
    }
    if on(CH_CATEGORIES) {
        into.categories.clone_from(&from.categories);
    }
    if on(CH_PRIVATE) {
        (into.private, into.private_kind) = (from.private, from.private_kind);
    }
    if on(CH_REPEAT) {
        into.rrule.clone_from(&from.rrule);
        into.after_done = from.after_done;
    }
    if on(CH_PARENT) {
        into.parent.clone_from(&from.parent);
    }
}

/// What a read of a server's tasks takes of them ([`super::Pim::tasks_read_as`]): raised when a
/// new field is read, so tasks kept by an older version, or written again by one, are read whole
/// once more. 1: the time due, the repeat, the parent.
pub const TASKS_READ_AS: u32 = 1;

/// A task with where it lives: `href` is its item on the server (Exchange's Tasks folder,
/// or a Microsoft To Do task), empty for one kept on this computer only.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredTask {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub href: String,
    /// The account's list it's in: empty for its own (Exchange's Tasks folder, or the one kept
    /// here), else one of [`super::Pim::task_lists`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub list: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub etag: String,
    pub task: Task,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dirty: bool,
    /// What the read cut or didn't read (see [`TaskCut`]).
    #[serde(default, skip_serializing_if = "cut_is_empty")]
    pub cut: TaskCut,
    /// The fields changed here since the read, as [`CH_SUBJECT`] and the rest's bits.
    #[serde(default, skip_serializing_if = "changed_is_zero")]
    pub changed: u32,
    /// The task as it was read from its server, kept while a change made here waits to go: a
    /// field changed there too since is told from one that wasn't (CalDAV), and an occurrence
    /// done elsewhere meanwhile isn't done twice (Exchange).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<Box<Task>>,
    /// Legacy flag of caches written before `cut`: read, mapped to `cut` when the account's PIM
    /// is loaded, never written.
    #[serde(default, skip_serializing)]
    pub partial: bool,
}

/// Where a task falls in Outlook's To-Do List, grouped by its due date (weeks from Monday).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DueGroup {
    Overdue,
    Today,
    Tomorrow,
    ThisWeek,
    NextWeek,
    Later,
    NoDate,
    Completed,
}

impl DueGroup {
    /// The group's heading (a key of the interface's catalogs).
    pub fn label(self) -> &'static str {
        match self {
            DueGroup::Overdue => "Overdue",
            DueGroup::Today => "Today",
            DueGroup::Tomorrow => "Tomorrow",
            DueGroup::ThisWeek => "This Week",
            DueGroup::NextWeek => "Next Week",
            DueGroup::Later => "Later",
            DueGroup::NoDate => "No Date",
            DueGroup::Completed => "Completed",
        }
    }
}

/// The Tasks module's views (Outlook's View › Current View).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskView {
    #[default]
    SimpleList,
    Detailed,
    Active,
    Completed,
    NextSevenDays,
    Overdue,
    Prioritized,
}

impl TaskView {
    pub const ALL: [TaskView; 7] = [
        TaskView::SimpleList,
        TaskView::Detailed,
        TaskView::Active,
        TaskView::Completed,
        TaskView::NextSevenDays,
        TaskView::Overdue,
        TaskView::Prioritized,
    ];

    /// As the preferences (and the commands) name it.
    pub fn code(self) -> &'static str {
        match self {
            TaskView::SimpleList => "simple",
            TaskView::Detailed => "detailed",
            TaskView::Active => "active",
            TaskView::Completed => "completed",
            TaskView::NextSevenDays => "next7",
            TaskView::Overdue => "overdue",
            TaskView::Prioritized => "prioritized",
        }
    }

    pub fn from_code(code: &str) -> Option<TaskView> {
        TaskView::ALL.into_iter().find(|v| v.code().eq_ignore_ascii_case(code.trim()))
    }

    /// As the interface says it (a key of the interface's catalogs).
    pub fn label(self) -> &'static str {
        match self {
            TaskView::SimpleList => "Simple List",
            TaskView::Detailed => "Detailed",
            TaskView::Active => "Active",
            TaskView::Completed => "Completed",
            TaskView::NextSevenDays => "Next 7 Days",
            TaskView::Overdue => "Overdue",
            TaskView::Prioritized => "Prioritized",
        }
    }
}

/// How the Tasks module arranges a list (Outlook's View › Arrange By).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskArrange {
    #[default]
    DueDate,
    StartDate,
    Importance,
    Categories,
    Folder,
    Type,
}

impl TaskArrange {
    pub const ALL: [TaskArrange; 6] =
        [TaskArrange::DueDate, TaskArrange::StartDate, TaskArrange::Importance, TaskArrange::Categories, TaskArrange::Folder, TaskArrange::Type];

    pub fn code(self) -> &'static str {
        match self {
            TaskArrange::DueDate => "due",
            TaskArrange::StartDate => "start",
            TaskArrange::Importance => "importance",
            TaskArrange::Categories => "categories",
            TaskArrange::Folder => "folder",
            TaskArrange::Type => "type",
        }
    }

    pub fn from_code(code: &str) -> Option<TaskArrange> {
        TaskArrange::ALL.into_iter().find(|v| v.code().eq_ignore_ascii_case(code.trim()))
    }

    pub fn label(self) -> &'static str {
        match self {
            TaskArrange::DueDate => "Due date",
            TaskArrange::StartDate => "Start date",
            TaskArrange::Importance => "Importance",
            TaskArrange::Categories => "Categories",
            TaskArrange::Folder => "Folder",
            TaskArrange::Type => "Type",
        }
    }
}

/// A `Message-ID` as a `mid:` address (RFC 2392): the characters a URL takes as they are
/// (RFC 3986's unreserved ones, `@` and the sub-delimiters), any other byte as `%XX`.
pub fn mid_url(id: &str) -> String {
    let mut out = String::with_capacity(id.len().saturating_add(4));
    out.push_str("mid:");
    for b in id.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=@".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The `Message-ID` a `mid:` address names (a part of it, `mid:id/part`, names its message), as
/// the message list compares ids; none for any other scheme, or an id that's empty or too long.
/// Only ever looked for among the messages on this computer: a link names, it never fetches.
pub fn mid_id(url: &str) -> Option<String> {
    let url = url.trim();
    // Read only so far: an id is at most a line, each byte at most three characters.
    if url.len() > MESSAGE_ID_MAX.saturating_mul(3).saturating_add(4) {
        return None;
    }
    let rest = url.get(..4).filter(|p| p.eq_ignore_ascii_case("mid:")).and_then(|_| url.get(4..))?;
    let id = crate::mailto::percent_decode(rest.split('/').next().unwrap_or_default());
    let mut t = Task::default();
    t.set_message(&id).then_some(t.message)
}

/// The group a follow-up falls in on `today`: a task's, or a flagged message's due day.
pub fn due_group_for(due: Option<i64>, complete: bool, today: i64) -> DueGroup {
    if complete {
        return DueGroup::Completed;
    }
    let Some(due) = due else { return DueGroup::NoDate };
    // Monday of this week (1970-01-01 was a Thursday).
    let monday = today - (today + 3).rem_euclid(7);
    match due - today {
        d if d < 0 => DueGroup::Overdue,
        0 => DueGroup::Today,
        1 => DueGroup::Tomorrow,
        _ if due < monday + 7 => DueGroup::ThisWeek,
        _ if due < monday + 14 => DueGroup::NextWeek,
        _ => DueGroup::Later,
    }
}

/// The group a task falls in on `today`.
pub fn due_group(t: &Task, today: i64) -> DueGroup {
    due_group_for(t.due, t.is_complete(), today)
}

/// Tasks in the To-Do List's order: by group, then by due day, the higher priority first, then
/// by subject.
pub fn sort_for_list(tasks: &mut [Task], today: i64) {
    tasks.sort_by_cached_key(|t| (due_group(t, today), t.due.unwrap_or(i64::MAX), -t.importance, t.subject.to_lowercase(), t.uid.clone()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dates::days_from_civil;

    #[test]
    fn complete_and_percent_move_together() {
        let today = days_from_civil(2026, 10, 27);
        let mut t = Task { reminder: Some(5), ..Default::default() };
        t.set_complete(true, today);
        assert_eq!((t.status, t.percent, t.completed, t.reminder), (TaskStatus::Completed, 100, Some(today), None));
        t.set_complete(false, today);
        assert_eq!((t.status, t.percent, t.completed), (TaskStatus::NotStarted, 0, None));
        // Begun: in progress; all of it: complete; back to nothing: not started.
        t.percent = 40;
        t.settle(true, today);
        assert_eq!(t.status, TaskStatus::InProgress);
        t.percent = 100;
        t.settle(true, today);
        assert!(t.is_complete() && t.completed == Some(today));
        t.percent = 0;
        t.settle(true, today);
        assert_eq!((t.status, t.percent), (TaskStatus::NotStarted, 0));
        t.percent = 20;
        t.settle(true, today);
        t.percent = 0;
        t.settle(true, today);
        assert_eq!(t.status, TaskStatus::NotStarted, "in progress back to nothing");
        // The status set: the percentage follows.
        t.percent = 60;
        t.status = TaskStatus::Completed;
        t.settle(false, today);
        assert_eq!(t.percent, 100);
        t.status = TaskStatus::WaitingOnOthers;
        t.settle(false, today);
        assert_eq!((t.percent, t.completed), (0, None), "no longer complete");
        t.percent = 30;
        t.status = TaskStatus::NotStarted;
        t.settle(false, today);
        assert_eq!(t.percent, 0);
        t.percent = 250;
        t.settle(true, today);
        assert!(t.is_complete(), "capped at 100");
    }

    #[test]
    fn tasks_fall_in_outlooks_groups() {
        // Tuesday 27 October 2026.
        let today = days_from_civil(2026, 10, 27);
        let due = |d: Option<i64>| Task { due: d, ..Default::default() };
        let group = |d: Option<i64>| due_group(&due(d), today);
        assert_eq!(group(Some(today - 1)), DueGroup::Overdue);
        assert_eq!(group(Some(today)), DueGroup::Today);
        assert_eq!(group(Some(today + 1)), DueGroup::Tomorrow);
        assert_eq!(group(Some(days_from_civil(2026, 11, 1))), DueGroup::ThisWeek, "Sunday ends the week");
        assert_eq!(group(Some(days_from_civil(2026, 11, 2))), DueGroup::NextWeek);
        assert_eq!(group(Some(days_from_civil(2026, 11, 9))), DueGroup::Later);
        assert_eq!(group(None), DueGroup::NoDate);
        let mut done = due(Some(today - 3));
        done.set_complete(true, today);
        assert_eq!(due_group(&done, today), DueGroup::Completed);
        assert!(due(Some(today - 1)).is_overdue(today) && !done.is_overdue(today));
        // Sorted: by group, then day, the important first.
        let mut list = vec![
            Task { uid: "c".into(), subject: "Later".into(), due: Some(today + 30), ..Default::default() },
            Task { uid: "b".into(), subject: "b".into(), due: Some(today), ..Default::default() },
            Task { uid: "a".into(), subject: "a".into(), due: Some(today), importance: 1, ..Default::default() },
            Task { uid: "d".into(), subject: "None".into(), ..Default::default() },
            Task { uid: "e".into(), subject: "Late".into(), due: Some(today - 2), ..Default::default() },
        ];
        sort_for_list(&mut list, today);
        let order: Vec<&str> = list.iter().map(|t| t.uid.as_str()).collect();
        assert_eq!(order, ["e", "a", "b", "c", "d"]);
    }

    #[test]
    fn statuses_read_by_name() {
        for s in TaskStatus::ALL {
            assert_eq!(TaskStatus::named(s.name()), Some(s));
        }
        assert_eq!(TaskStatus::named(" inprogress "), Some(TaskStatus::InProgress));
        assert_eq!(TaskStatus::named("done"), None);
        // An old file without the newer fields still reads.
        let t: Task = serde_json::from_str(r#"{"uid":"x","subject":"Call"}"#).unwrap();
        assert_eq!((t.status, t.percent, t.importance), (TaskStatus::NotStarted, 0, 0));
    }
}
