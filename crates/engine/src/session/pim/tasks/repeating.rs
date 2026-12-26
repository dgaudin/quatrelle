// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tasks that repeat, marked complete, skipped or stopped, as Outlook does it ([MS-OXOTASK]
//! 3.1.4.6): one task holds the series, on the occurrence to do; done, it leaves a copy of itself,
//! completed, and goes on to the next. Quatrelle does it for the tasks kept on this computer and
//! those of a CalDAV server; Exchange and Microsoft To Do do it themselves as a task is marked
//! complete there, so here it only shows complete until the next sync brings what they made.

use quatrelle_model::dates::Clock;

use super::*;

/// A task just marked complete goes on to its next occurrence: the copy left of this one. `None`:
/// it isn't complete, doesn't repeat, or this was the last (it stays, complete).
pub(super) fn go_on(t: &mut Task, today: i64, clock: &Clock) -> Option<Task> {
    if !t.is_complete() {
        return None;
    }
    let mut next = t.next_occurrence(today, clock)?;
    next.modified = t.modified;
    let copy = t.done_copy(today);
    *t = next;
    Some(copy)
}

/// The copy of an occurrence done put beside its series: one left before for the same day (the
/// series was put back on it) is the one that stays, done again.
pub(super) fn leave_done(p: &mut Pim, copy: Task, list: &str, remote: bool) {
    if let Some(t) = p.tasks.iter_mut().find(|t| t.task.uid == copy.uid) {
        let bits = changed_fields(&t.task, &copy);
        if bits != 0 && remote && !t.dirty && !t.href.is_empty() {
            t.was = Some(Box::new(t.task.clone()));
        }
        t.task = copy;
        t.changed |= bits;
        t.dirty |= remote && bits != 0;
        return;
    }
    p.tasks.push(StoredTask { task: copy, dirty: remote, list: list.to_string(), changed: CH_ALL, ..Default::default() });
}

impl Session {
    /// Whether task `uid` repeats by a rule Quatrelle follows, and has a next occurrence to go to.
    pub fn task_can_skip(&self, uid: &str) -> bool {
        let today = quatrelle_model::dates::today(&self.clock);
        self.task_keeps(uid).skip && self.task_ref(uid).is_some_and(|t| !t.task.is_complete() && t.task.next_occurrence(today, &self.clock).is_some())
    }

    /// Go on to a repeating task's next occurrence, this one neither done nor left behind
    /// (Outlook's Skip Occurrence).
    pub fn skip_task(&mut self, uid: &str) -> CmdResult {
        let t = self.find_task(uid).ok_or_else(|| CmdError::Params(format!("no task `{uid}`")))?;
        self.may_change(uid)?;
        if !t.task.repeats() || t.task.is_complete() {
            return Err(CmdError::Disabled("this task doesn't repeat".into()));
        }
        if !self.task_keeps(uid).skip {
            return Err(CmdError::Disabled(EXCHANGE_SKIPS.into()));
        }
        let (now, today) = (self.clock.now, quatrelle_model::dates::today(&self.clock));
        let Some(mut next) = t.task.next_occurrence(today, &self.clock) else {
            return Err(CmdError::Disabled("this is its last time: mark it complete, or delete it".into()));
        };
        next.modified = now;
        let remote = self.list_syncs(&t.account, &t.list);
        let day = next.first_day();
        let p = self.pim_mut(&t.account);
        for s in p.tasks.iter_mut().filter(|s| s.task.uid == uid) {
            if s.cut.recurrence {
                return Err(CmdError::Disabled("its repeat couldn't be read, so it isn't changed here: edit it on its server".into()));
            }
            if remote && !s.dirty && !s.href.is_empty() {
                s.was = Some(Box::new(s.task.clone()));
            }
            s.changed |= changed_fields(&s.task, &next);
            s.dirty |= remote;
            s.task.clone_from(&next);
        }
        self.after_pim_change(&t.account, remote);
        Ok(serde_json::json!({"uid": uid, "next": day}))
    }
}
