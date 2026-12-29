// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Outlook's Tasks: each account's, kept with its calendar and address book (Exchange's Tasks
//! folder), or on this computer.

use quatrelle_model::pim::tasks::{CH_ALL, TASKS_READ_AS, changed_fields};
use quatrelle_model::pim::{DavSync, HeldKind, StoredTask, Task, TaskStatus, is_dav_task_list};

use super::*;

mod daily;
mod disk_scan;
mod grouping;
mod linked;
mod lists;
mod moving;
mod repeating;
mod steps;
mod todo;
pub use daily::{DAILY_TASKS_MAX, due_by_day};
pub(crate) use disk_scan::DiskScan;
pub use grouping::{CATEGORY_HEADINGS_MAX, TASK_FOLDS_MAX, TASK_HEADINGS, TaskHeading, TaskLine};
pub(crate) use linked::LinkLook;
pub use linked::{LinkWork, TASK_MESSAGE_GONE};
pub use lists::{TaskListRefusal, TaskListServer};
pub use steps::STEP_DEPTH_MAX;
pub use todo::{FlaggedMail, TaskList, TodoRef};

/// A task with the account it's in, and the account's list it's in (empty: its own).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskRef {
    pub account: String,
    pub task: Task,
    pub list: String,
}

impl TaskRef {
    /// Looked at where it is, as a task in the accounts is ([`Session::task_ref`]).
    pub fn view(&self) -> TaskAt<'_> {
        TaskAt { account: &self.account, task: &self.task, list: &self.list }
    }
}

/// A task where it is ([`Session::task_ref`]): what's drawn each frame looks at the task
/// there, never a copy of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskAt<'a> {
    pub account: &'a str,
    pub task: &'a Task,
    pub list: &'a str,
}

impl TaskAt<'_> {
    /// A copy of it, of its own.
    pub fn to_task_ref(self) -> TaskRef {
        TaskRef { account: self.account.to_string(), task: self.task.clone(), list: self.list.to_string() }
    }
}

/// What a new task has, or what a change changes: each field left `None` stays as it is; a
/// date or the reminder taken off is `Some(None)`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskChange {
    pub subject: Option<String>,
    pub notes: Option<String>,
    pub start: Option<Option<i64>>,
    pub due: Option<Option<i64>>,
    /// The minute of the day it's due by, with the day it's due (`Some(None)`: any time that day).
    pub due_time: Option<Option<u16>>,
    pub status: Option<TaskStatus>,
    pub percent: Option<u8>,
    pub importance: Option<i8>,
    pub reminder: Option<Option<i64>>,
    pub categories: Option<Vec<String>>,
    pub private: Option<bool>,
    /// How it repeats: a rule by days, weeks, months or years (RFC 5545), and whether it counts
    /// from the day the last one was done; `Some(None)`: no more.
    pub repeat: Option<Option<(String, bool)>>,
    /// The task it's a step of, by its uid in the same list; empty: none.
    pub parent: Option<String>,
    /// A new task made from a message: the message's `Message-ID`, kept as the task's link
    /// where the account's tasks are kept on this computer, never in an Exchange account's
    /// ([`Session::task_keeps_link`]). A change leaves the link as it is.
    pub message: Option<String>,
}

/// Why a To Do task's Private, or a % Complete between 0 and 100, can't be set.
pub const TODO_DOESNT_KEEP: &str = "Microsoft To Do keeps neither Private nor a % Complete other than 0 or 100";

/// Why a task's time, or a repeat counted from the day it was done, can't be set.
pub const DAYS_ALONE: &str = "this account's server keeps the day a task is due, not a time";
pub const TODO_COUNTS_FROM_DUE: &str = "Microsoft To Do repeats a task from the day it was due, not from the day it was done";

/// Said of an occurrence skipped on Exchange, which goes on to the next by itself as a repeating
/// task's days change: whether it would then go on twice isn't known.
pub const EXCHANGE_SKIPS: &str = "this account's server goes on to a task's next time itself: skip this one in Outlook";

/// What a task can be given where it's kept ([`Session::task_keeps`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TaskKeeps {
    /// The time it's due by, not its day alone.
    pub time: bool,
    /// Steps under it.
    pub steps: bool,
    /// A repeat counted from the day it was done.
    pub after_done: bool,
    /// One time of a repeating task passed over.
    pub skip: bool,
    /// It repeats in a way that couldn't be read: left as it is.
    pub repeat_unread: bool,
}

/// Said of a change to a field its read cut short.
const CUT_ON_READ: &str = "cut on read, too long to edit here: edit it on its server";

/// Said of a change to a list its server lets be read alone.
pub const LIST_READ_ONLY: &str = "that list can only be read: its server lets no one change it from this account";

/// Most tasks an account keeps, most characters in a subject and in the notes.
const MAX_TASKS: usize = 10_000;
const MAX_SUBJECT: usize = 255;
const MAX_NOTES: usize = 100_000;

impl Session {
    /// Every task matching a search (in its subject or notes, accents read away as the mail
    /// search reads them), in the To-Do List's order; the completed ones too when `completed`.
    pub fn tasks(&self, query: &str, completed: bool) -> Vec<TaskRef> {
        let q = quatrelle_model::search::fold_word(query.trim());
        let has = |text: &str| quatrelle_model::search::fold_word(text).contains(q.as_ref());
        let today = quatrelle_model::dates::today(&self.clock);
        let mut list: Vec<TaskRef> = self
            .pim
            .iter()
            .flat_map(|(a, p)| p.tasks.iter().map(move |t| (a, t)))
            .filter(|(_, t)| completed || !t.task.is_complete())
            .filter(|(_, t)| q.is_empty() || has(&t.task.subject) || has(&t.task.notes))
            .map(|(a, t)| TaskRef { account: a.clone(), task: t.task.clone(), list: t.list.clone() })
            .collect();
        list.sort_by_cached_key(|r| {
            let t = &r.task;
            (quatrelle_model::pim::tasks::due_group(t, today), t.due.unwrap_or(i64::MAX), -t.importance, t.subject.to_lowercase(), t.uid.clone())
        });
        list
    }

    /// A task by its uid, where it is, with its account and list: to look at it.
    pub fn task_ref(&self, uid: &str) -> Option<TaskAt<'_>> {
        self.pim.iter().find_map(|(a, p)| p.tasks.iter().find(|t| t.task.uid == uid).map(|t| TaskAt { account: a, task: &t.task, list: &t.list }))
    }

    /// Task `uid` of `account`: the same one may be in another of the user's accounts too.
    pub(super) fn task_in(&self, account: &str, uid: &str) -> Option<TaskAt<'_>> {
        let (account, p) = self.pim.get_key_value(account)?;
        p.tasks.iter().find(|t| t.task.uid == uid).map(|t| TaskAt { account, task: &t.task, list: &t.list })
    }

    /// A copy of a task by its uid, with its account, to change or to keep
    /// ([`Session::task_ref`] to look at it).
    pub fn find_task(&self, uid: &str) -> Option<TaskRef> {
        let r = self.task_ref(uid)?.to_task_ref();
        self.task_copies.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Some(r)
    }

    /// How many tasks were copied out of the accounts ([`Session::find_task`]; debug stats).
    pub fn task_copies(&self) -> u64 {
        self.task_copies.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn task_account(&self, uid: &str) -> Result<String, CmdError> {
        self.task_ref(uid).map(|r| r.account.to_string()).ok_or_else(|| CmdError::Params(format!("no task `{uid}`")))
    }

    /// Whether the tasks of the account's list `list` (empty: its own) sync with its server:
    /// Exchange's, Microsoft To Do's once its lists were read, and a CalDAV server's own lists;
    /// those kept on this computer don't.
    fn list_syncs(&self, account: &str, list: &str) -> bool {
        match self.task_list_server(account) {
            Some(TaskListServer::Exchange | TaskListServer::Graph) => true,
            Some(TaskListServer::Dav) => is_dav_task_list(list),
            Some(TaskListServer::Here) | None => false,
        }
    }

    /// Whether a task in `account` keeps its link to the message it was made from: not in an
    /// Exchange account (Outlook keeps the message in the task as a file, which Quatrelle doesn't
    /// write, and what Exchange sends back replaces the task). On this computer it's kept with
    /// it, on a CalDAV server as its `URL`.
    pub fn task_keeps_link(&self, account: &str) -> bool {
        self.account(account).is_some() && !self.server_repeats(account)
    }

    /// Whether the account's server makes a repeating task's next occurrence itself as it's marked
    /// complete (Exchange, Microsoft To Do), so Quatrelle doesn't too. A CalDAV server keeps what
    /// it's given.
    fn server_repeats(&self, account: &str) -> bool {
        matches!(self.task_list_server(account), Some(TaskListServer::Exchange | TaskListServer::Graph))
    }

    /// Whether the account's list `list` can only be read.
    fn list_read_only(&self, account: &str, list: &str) -> bool {
        self.pim.get(account).is_some_and(|p| p.task_lists.iter().any(|l| l.id == list && l.read_only))
    }

    /// An error for a task in a list its server lets be read alone.
    fn may_change(&self, uid: &str) -> Result<(), CmdError> {
        if self.task_ref(uid).is_some_and(|t| self.list_read_only(t.account, t.list)) {
            return Err(CmdError::Disabled(LIST_READ_ONLY.into()));
        }
        Ok(())
    }

    /// The list a new task with none named goes to: the account's own (Exchange's Tasks folder, To
    /// Do's default list, the one kept here), or the first of its CalDAV server's that it can
    /// write to, one of tasks alone before a calendar's.
    pub fn default_task_list(&self, account: &str) -> String {
        let lists = self.pim.get(account).map(|p| p.task_lists.as_slice()).unwrap_or_default();
        let theirs = || lists.iter().filter(|l| is_dav_task_list(&l.id) && !l.read_only);
        theirs().find(|l| !l.shared_kind).or_else(|| theirs().next()).map(|l| l.id.clone()).unwrap_or_default()
    }

    /// What the server of `list` of `account` keeps of a task.
    fn list_keeps(&self, account: &str, list: &str) -> TaskKeeps {
        let whole = !self.server_repeats(account) || quatrelle_model::pim::is_local_task_list(list);
        let to_do = matches!(self.task_list_server(account), Some(TaskListServer::Graph));
        TaskKeeps { time: whole, steps: whole, after_done: whole || !to_do, skip: whole || to_do, repeat_unread: false }
    }

    /// What task `uid` can be given where it's kept: the window offers nothing else.
    pub fn task_keeps(&self, uid: &str) -> TaskKeeps {
        let Some(t) = self.task_ref(uid) else { return TaskKeeps::default() };
        let stored = self.pim.get(t.account).and_then(|p| p.tasks.iter().find(|s| s.task.uid == uid));
        TaskKeeps { repeat_unread: stored.is_some_and(|s| s.cut.recurrence), ..self.list_keeps(t.account, t.list) }
    }

    /// What this task's server doesn't keep of a change, said why.
    fn not_kept(&self, account: &str, list: &str, change: &TaskChange) -> Result<(), CmdError> {
        let refused = |why: &str| Err(CmdError::Disabled(why.into()));
        let keeps = self.list_keeps(account, list);
        if !keeps.time && matches!(change.due_time, Some(Some(_))) {
            return refused(DAYS_ALONE);
        }
        if !keeps.steps && change.parent.as_deref().is_some_and(|p| !p.is_empty()) {
            return refused(steps::NO_STEPS);
        }
        let after_done = matches!(change.repeat, Some(Some((_, true))));
        if after_done && !keeps.after_done {
            return refused(TODO_COUNTS_FROM_DUE);
        }
        Ok(())
    }

    /// Whether task `uid` is on Microsoft To Do (a Microsoft 365 account's, in a list that isn't
    /// kept on this computer): To Do keeps neither Private nor how far along it is, but done or
    /// not ([`TODO_DOESNT_KEEP`]), so the window doesn't offer them.
    pub fn task_on_to_do(&self, uid: &str) -> bool {
        self.task_ref(uid).is_some_and(|t| self.list_on_to_do(t.account, t.list))
    }

    fn list_on_to_do(&self, account: &str, list: &str) -> bool {
        matches!(self.task_list_server(account), Some(TaskListServer::Graph)) && !quatrelle_model::pim::is_local_task_list(list)
    }

    /// A new task in `list` of `account` (empty: the account's own); returns its uid.
    pub fn create_task(&mut self, account: Option<&str>, list: &str, change: TaskChange) -> CmdResult {
        if change.subject.as_deref().is_none_or(|s| s.trim().is_empty()) {
            return Err(CmdError::Params("a task needs a subject".into()));
        }
        let account = self.pim_account(account)?;
        if self.list_read_only(&account, list) {
            return Err(CmdError::Disabled(LIST_READ_ONLY.into()));
        }
        self.not_kept(&account, list, &change)?;
        if let Some(parent) = &change.parent {
            self.may_be_step("", &account, list, parent)?;
        }
        let today = quatrelle_model::dates::today(&self.clock);
        let mut task = Task { uid: self.new_uid(), modified: self.clock.now, ..Default::default() };
        let message = change.message.clone();
        apply_change(&mut task, change, today);
        let uid = task.uid.clone();
        let remote = self.list_syncs(&account, list);
        // Made from a message: linked to it where the link is kept (an id that can't be one
        // links nothing, and the task is made all the same).
        if let Some(id) = message.filter(|_| self.task_keeps_link(&account)) {
            task.set_message(&id);
        }
        let p = self.pim_mut(&account);
        if p.tasks.len() >= MAX_TASKS {
            return Err(CmdError::Params(format!("an account keeps at most {MAX_TASKS} tasks")));
        }
        if !list.is_empty() && !p.task_lists.iter().any(|l| l.id == list) {
            return Err(CmdError::Params(format!("no task list `{list}` in that account")));
        }
        p.tasks.push(StoredTask { task, dirty: remote, list: list.to_string(), changed: CH_ALL, ..Default::default() });
        self.task_lists_changed();
        self.after_pim_change(&account, remote);
        Ok(serde_json::json!({"uid": uid, "account": account}))
    }

    /// Change a task.
    pub fn update_task(&mut self, uid: &str, change: TaskChange) -> CmdResult {
        let account = self.task_account(uid)?;
        self.update_task_in(&account, uid, change)
    }

    /// Change task `uid` of `account` ([`Session::task_in`]).
    pub(super) fn update_task_in(&mut self, account: &str, uid: &str, change: TaskChange) -> CmdResult {
        if change.subject.as_deref().is_some_and(|s| s.trim().is_empty()) {
            return Err(CmdError::Params("a task needs a subject".into()));
        }
        let Some(list) = self.task_in(account, uid).map(|t| t.list.to_string()) else {
            return Err(CmdError::Params(format!("no task `{uid}`")));
        };
        if self.list_read_only(account, &list) {
            return Err(CmdError::Disabled(LIST_READ_ONLY.into()));
        }
        self.not_kept(account, &list, &change)?;
        if let Some(parent) = change.parent.as_deref() {
            self.may_be_step(uid, account, &list, parent)?;
        }
        let remote = self.list_syncs(account, &list);
        let to_do = self.list_on_to_do(account, &list);
        let makes_next = !self.server_repeats(account) || quatrelle_model::pim::is_local_task_list(&list);
        let clock = self.clock;
        let (now, today) = (clock.now, quatrelle_model::dates::today(&clock));
        let p = self.pim_mut(account);
        let Some(t) = p.tasks.iter_mut().find(|t| t.task.uid == uid) else { return Err(CmdError::Params(format!("no task `{uid}`"))) };
        // What To Do doesn't keep: taken, the next read undid it without a word. (It reads a
        // task completed as 100 %, any other as 0 %: those two are kept.)
        if to_do
            && (change.private.is_some_and(|on| on != t.task.private) || change.percent.is_some_and(|n| n != t.task.percent && !matches!(n, 0 | 100)))
        {
            return Err(CmdError::Disabled(TODO_DOESNT_KEEP.into()));
        }
        let too_long = if to_do { "cut on read, too long to edit here: edit it in Microsoft To Do" } else { CUT_ON_READ };
        // A field the read cut (a To Do task read past its bound) isn't editable here: the write
        // would send the server the truncated copy. The other fields stay editable.
        if t.cut.notes && change.notes.is_some() {
            return Err(CmdError::Disabled(too_long.into()));
        }
        if t.cut.categories && change.categories.is_some() {
            return Err(CmdError::Disabled(too_long.into()));
        }
        if t.cut.recurrence && change.repeat.is_some() {
            return Err(CmdError::Disabled("its repeat couldn't be read, so it isn't changed here: edit it on its server".into()));
        }
        let before = t.task.clone();
        apply_change(&mut t.task, change.clone(), today);
        if t.task == before {
            return Ok(serde_json::json!({"uid": uid, "changed": false}));
        }
        t.task.modified = now;
        // An occurrence done: a copy of it left done, and the task on its next.
        let done = if makes_next && !before.is_complete() { repeating::go_on(&mut t.task, today, &clock) } else { None };
        // The fields changed here, as bits (found by comparing the copies, as a change moves more
        // than it names: a start moves the due day, a status the completion): a PATCH to the
        // server sends only those.
        let bits = changed_fields(&before, &t.task);
        // As it was read, until the change went: what the server changed since is told from it.
        if remote && !t.dirty && !t.href.is_empty() {
            t.was = Some(Box::new(before));
        }
        t.changed |= bits;
        t.dirty |= remote;
        let mut said = serde_json::json!({"uid": uid});
        if let Some(copy) = done {
            said["done"] = copy.uid.as_str().into();
            said["next"] = t.task.first_day().into();
            repeating::leave_done(p, copy, &list, remote);
        }
        self.after_pim_change(account, remote);
        Ok(said)
    }

    /// Mark a task complete, or not complete again (Outlook's Mark Complete, its tick).
    pub fn complete_task(&mut self, uid: &str, done: bool) -> CmdResult {
        let status = if done { TaskStatus::Completed } else { TaskStatus::NotStarted };
        let known = self.find_task(uid).ok_or_else(|| CmdError::Params(format!("no task `{uid}`")))?;
        if known.task.is_complete() == done {
            return Ok(serde_json::json!({"uid": uid, "changed": false}));
        }
        self.update_task(uid, TaskChange { status: Some(status), ..Default::default() })
    }

    pub fn delete_task(&mut self, uid: &str) -> CmdResult {
        self.may_change(uid)?;
        let (account, _, remote) = self.take_task(uid)?;
        self.after_pim_change(&account, remote);
        Ok(serde_json::json!({"deleted": uid}))
    }

    /// Take a task out of its account (deleted on its server at the next sync): its account, the
    /// task as it was, and whether the server has anything to learn.
    fn take_task(&mut self, uid: &str) -> Result<(String, StoredTask, bool), CmdError> {
        let account = self.task_account(uid)?;
        let synced = self.task_ref(uid).is_some_and(|t| self.list_syncs(t.account, t.list));
        let p = self.pim_mut(&account);
        let mut remote = false;
        let was = p.tasks.iter().find(|t| t.task.uid == uid).cloned().unwrap_or_default();
        for t in p.tasks.iter().filter(|t| t.task.uid == uid) {
            if !t.href.is_empty() {
                remote = true;
                // With the list the server has it in, for a refusal to read it back there.
                let there = p.task_moves.remove(&t.href).unwrap_or_else(|| t.list.clone());
                p.deleted.push(Tombstone { href: t.href.clone(), etag: t.etag.clone(), calendar: there, ..Default::default() });
            } else if synced {
                // Not on the server as far as this computer knows, but a sync may be making it
                // there now: held until a result says where (see `Pim::held`).
                deleting::hold_other(&mut p.held, HeldKind::Task, uid);
            }
        }
        p.tasks.retain(|t| t.task.uid != uid);
        self.task_lists_changed();
        Ok((account, was, remote))
    }
}

/// A change made to a task, as Outlook makes it: a start after the due date moves the due date
/// with it (a due date before the start, the start), and its status and how far along it is
/// stay in step.
pub(crate) fn apply_change(t: &mut Task, c: TaskChange, today: i64) {
    if let Some(s) = c.subject {
        t.subject = s.trim().chars().take(MAX_SUBJECT).collect();
    }
    if let Some(n) = c.notes {
        t.notes = n.chars().take(MAX_NOTES).collect();
    }
    let start_set = c.start.is_some();
    if let Some(d) = c.start {
        t.start = d;
    }
    if let Some(d) = c.due {
        t.due = d;
        t.due_time = None;
    }
    if let Some(m) = c.due_time {
        t.due_time = m.map(|m| m.min(1439));
    }
    if let (Some(s), Some(d)) = (t.start, t.due)
        && s > d
    {
        if start_set {
            t.due = Some(s);
        } else {
            t.start = Some(d);
        }
    }
    if let Some(r) = c.repeat {
        (t.rrule, t.after_done) = r.map_or((None, false), |(rule, after)| (Some(rule), after));
        // A repeat counts from a day: today when it has none.
        if t.rrule.is_some() && t.first_day().is_none() {
            t.due = Some(today);
        }
    }
    if t.due.is_none() {
        t.due_time = None;
    }
    if let Some(p) = c.parent {
        t.parent = p;
    }
    if let Some(i) = c.importance {
        t.importance = i.clamp(-1, 1);
    }
    if let Some(r) = c.reminder {
        t.reminder = r;
    }
    if let Some(list) = c.categories {
        t.categories = list;
    }
    if let Some(p) = c.private {
        t.private = p;
        if !p {
            t.private_kind = Default::default();
        }
    }
    if let Some(s) = c.status {
        t.status = s;
        t.settle(false, today);
    }
    if let Some(p) = c.percent {
        t.percent = p;
        t.settle(true, today);
    }
}

/// Merge the tasks a sync found: those stored on the server get their item there and are no
/// longer to send; the server's list replaces the rest, those changed here (and those never
/// sent) staying, and the state it was read up to is kept with it. A task made on the server as
/// it was deleted here is deleted there next (`Pim::held`): how many.
pub(super) fn merge_tasks(p: &mut Pim, sync: &DavSync) -> usize {
    let buried =
        deleting::settle_held_other(p, HeldKind::Task, sync.pushed_tasks.iter().map(|x| (x.task.uid.as_str(), x.href.as_str(), x.etag.as_str())));
    // The items a task sent left for another (a move gives the item another id): the server's
    // list can't still name the task by them.
    let mut left = std::collections::HashSet::new();
    for (at, x) in sync.pushed_tasks.iter().enumerate() {
        if buried.contains(&at) {
            continue;
        }
        for t in p.tasks.iter_mut().filter(|t| t.task.uid == x.task.uid) {
            let was = std::mem::replace(&mut t.href, x.href.clone());
            if !was.is_empty() && was != x.href {
                left.insert(was.clone());
            }
            t.etag = x.etag.clone();
            let same = t.task == x.task;
            t.dirty &= !same;
            // The fields sent are on the server now: a later PATCH sends only what changes again.
            // A task changed again while it was going keeps the bits of what differs from the copy
            // sent: that change is still to send.
            t.changed = if same { 0 } else { changed_fields(&x.task, &t.task) };
            t.was = (!same).then(|| Box::new(x.task.clone()));
            // In the list the server now has it in; moved again here meanwhile (or a move the
            // server didn't make), still to move there.
            p.task_moves.remove(&was);
            let listed = t.list.is_empty() || p.task_lists.iter().any(|l| l.id == t.list);
            if t.list != x.list && listed && !x.href.is_empty() {
                p.task_moves.insert(x.href.clone(), x.list.clone());
            }
        }
    }
    if let Some(server) = &sync.tasks {
        p.tasks_state.clone_from(&sync.tasks_state);
        // A task moved here, not yet there, stays in the list it went to; one of a list the
        // server couldn't read this time stays as it was.
        let moving = &p.task_moves;
        let unread = &sync.tasks_unread_lists;
        p.tasks.retain(|t| t.dirty || t.href.is_empty() || moving.contains_key(&t.href) || unread.contains(&t.list));
        let mut uids: std::collections::HashSet<String> = p.tasks.iter().map(|t| t.task.uid.clone()).collect();
        let mut here: std::collections::HashSet<String> = p.tasks.iter().filter(|t| !t.href.is_empty()).map(|t| t.href.clone()).collect();
        let deleting: std::collections::HashSet<String> = p.deleted.iter().map(|d| d.href.clone()).collect();
        for x in server {
            // Deleted here, the server not told yet (offline): it stays deleted.
            if !deleting.contains(&x.href) && !left.contains(&x.href) && !here.contains(&x.href) {
                let mut x = x.clone();
                if !x.href.is_empty() {
                    here.insert(x.href.clone());
                }
                // Another of the account's has its uid (a CalDAV server's uids are its clients' to
                // choose, a stranger's among them): known by its address, never taken for it.
                if is_dav_task_list(&x.list) && uids.contains(x.task.uid.as_str()) {
                    x.task.uid.clone_from(&x.href);
                }
                uids.insert(x.task.uid.clone());
                p.tasks.push(x);
            }
        }
        // All of them read as this version reads them, but those it couldn't this time.
        if p.tasks_read_as == TASKS_READ_AS || sync.tasks_unread_lists.is_empty() {
            p.tasks_read_as = TASKS_READ_AS;
        }
    }
    lists::after_sync(p, sync);
    let tasks = &p.tasks;
    // A task the read cut or didn't read whole is never moved on the server (the sync said so
    // once): the move is dropped, not asked again, and told again, at every sync.
    p.task_moves.retain(|href, there| tasks.iter().any(|t| t.href == *href && t.list != *there && t.cut.is_empty()));
    buried.len()
}
