// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A task moved to another list, and a category put on or taken off it.
//!
//! Between two lists of the same account, a move changes the list the task is in, nothing more:
//! where Exchange keeps it, the next sync moves its item there (`MoveItem`, which keeps all of it:
//! how it repeats, its files, the day it was done), and a sync answering late never takes the move
//! back ([`Pim::task_moves`]). To another account, the task is taken out of where it was (deleted
//! there at the next sync, or held while a sync may be making it there) and made in the other list
//! under a uid of its own — never one Exchange has, of which Quatrelle doesn't read everything.

use super::*;

/// The most categories a task keeps, and the longest one, in characters (as a contact's).
const MAX_TASK_CATEGORIES: usize = 20;
const MAX_CATEGORY_CHARS: usize = 100;

impl Session {
    /// Why task `uid` can't be moved to the My Tasks list `to` (a [`Self::task_lists`] id);
    /// `None`: it can.
    pub fn task_move_refused(&self, uid: &str, to: &str) -> Option<&'static str> {
        let Some(t) = self.task_ref(uid) else { return Some("no such task") };
        let Some(list) = self.task_list(to) else { return Some("no such task list") };
        if list.id == "todo" {
            return Some("the To-Do List gathers every list's tasks: pick one of an account's lists");
        }
        if list.read_only {
            return Some(if list.archive { crate::ARCHIVE_READ_ONLY } else { LIST_READ_ONLY });
        }
        if self.list_read_only(t.account, t.list) {
            return Some(LIST_READ_ONLY);
        }
        if list.mailbox.is_some() {
            return Some("a shared mailbox's tasks aren't changed from here");
        }
        let account = list.account.as_deref().unwrap_or_default();
        if account == t.account && list.list.as_deref().unwrap_or_default() == t.list {
            return Some("the task is in that list already");
        }
        // Made again elsewhere, an Exchange task would lose what Quatrelle doesn't read of it.
        let kept = self.pim.get(t.account).and_then(|p| p.tasks.iter().find(|s| s.task.uid == uid)).is_some_and(|s| !s.href.is_empty());
        // A CalDAV server's task stays on it, in one of its lists: elsewhere, the lines Quatrelle
        // doesn't know would be lost.
        let to = list.list.as_deref().unwrap_or_default();
        if is_dav_task_list(t.list) && (account != t.account || !is_dav_task_list(to)) {
            return Some("a task on a calendar server moves only to another of its account's lists there");
        }
        if account != t.account && kept && self.list_syncs(t.account, t.list) {
            return Some("an Exchange task moves only to another of its mailbox's lists: elsewhere, how it repeats and its files would be lost");
        }
        // A To Do task stays on To Do: moved to a list kept on this computer, it stayed on the
        // server in its old list as well.
        if account == t.account && self.task_on_to_do(uid) && quatrelle_model::pim::is_local_task_list(list.list.as_deref().unwrap_or_default()) {
            return Some("a Microsoft To Do task moves only to another of the account's To Do lists");
        }
        // A To Do task that wasn't read whole (attachments, steps, links, or a field cut on
        // read) can't be copied on a move: the server's copy would lose what Quatrelle doesn't
        // read of it. Move it in Microsoft To Do.
        if account == t.account
            && matches!(self.task_list_server(account), Some(crate::TaskListServer::Graph))
            && self.pim.get(account).and_then(|p| p.tasks.iter().find(|s| s.task.uid == uid)).is_some_and(|s| !s.href.is_empty() && !s.cut.is_empty())
        {
            return Some("this task wasn't read whole (files, steps, links or a cut field): move it in Microsoft To Do");
        }
        None
    }

    /// Move task `uid` to the My Tasks list `to`: its uid afterwards, its account and list.
    pub fn move_task(&mut self, uid: &str, to: &str) -> CmdResult {
        if let Some(why) = self.task_move_refused(uid, to) {
            return Err(CmdError::Disabled(why.into()));
        }
        let from = self.find_task(uid).ok_or_else(|| CmdError::Params(format!("no task `{uid}`")))?;
        let target = self.task_list(to).ok_or_else(|| CmdError::Params(format!("no task list `{to}`")))?;
        let account = target.account.clone().unwrap_or_default();
        let list = target.list.clone().unwrap_or_default();
        let same = account == from.account;
        if same {
            let remote = self.list_syncs(&account, &list);
            // Its steps go with it; a step moved alone is a step no more.
            let mut going: std::collections::HashSet<String> = self.steps_under(&account, uid).into_iter().collect();
            going.insert(uid.to_string());
            let dav = is_dav_task_list(&list);
            let p = self.pim_mut(&account);
            for t in p.tasks.iter_mut().filter(|t| going.contains(&t.task.uid)) {
                if !t.task.parent.is_empty() && !going.contains(&t.task.parent) {
                    if remote && !t.dirty && !t.href.is_empty() {
                        t.was = Some(Box::new(t.task.clone()));
                    }
                    t.task.parent.clear();
                    t.changed |= quatrelle_model::pim::tasks::CH_PARENT;
                    t.dirty |= remote;
                }
                // Kept here until now: the user's move is what sends it.
                if dav && t.href.is_empty() {
                    (t.dirty, t.changed) = (true, CH_ALL);
                }
                // Where the server has it, kept from the first move not yet made there.
                if remote && !t.href.is_empty() && !p.task_moves.contains_key(&t.href) {
                    p.task_moves.insert(t.href.clone(), t.list.clone());
                }
                t.list.clone_from(&list);
            }
            // Moved back to where the server has it: nothing to move.
            let tasks = &p.tasks;
            p.task_moves.retain(|href, there| tasks.iter().any(|t| t.href == *href && t.list != *there));
            self.task_lists_changed();
            self.after_pim_change(&account, remote);
            return Ok(serde_json::json!({"uid": uid, "account": account, "list": to}));
        }
        let (src, was, src_remote) = self.take_task(uid)?;
        let new_uid = self.new_uid();
        let remote = self.list_syncs(&account, &list);
        let mut task = was.task;
        // Its parent isn't there; nor what that server doesn't keep.
        task.parent.clear();
        if self.server_repeats(&account) {
            task.due_time = None;
            if matches!(self.task_list_server(&account), Some(TaskListServer::Graph)) {
                task.after_done = false;
            }
        }
        task.uid.clone_from(&new_uid);
        task.modified = self.clock.now;
        // Into an Exchange account, the link to the message it was made from isn't kept.
        if !self.task_keeps_link(&account) {
            task.message.clear();
        }
        let p = self.pim_mut(&account);
        p.tasks.push(StoredTask { task, list, dirty: remote, changed: CH_ALL, ..Default::default() });
        self.task_lists_changed();
        self.after_pim_change(&src, src_remote);
        self.after_pim_change(&account, remote);
        Ok(serde_json::json!({"uid": new_uid, "account": account, "list": to}))
    }

    /// Put category `name` on task `uid`, or take it off (`on` false; none: the other way from
    /// how it is). At most [`MAX_TASK_CATEGORIES`], each of at most [`MAX_CATEGORY_CHARS`]
    /// characters, without control characters.
    pub fn categorize_task(&mut self, uid: &str, name: &str, on: Option<bool>) -> CmdResult {
        let name: String = name.chars().filter(|c| !c.is_control()).collect::<String>().trim().to_string();
        if name.is_empty() || name.chars().count() > MAX_CATEGORY_CHARS {
            return Err(CmdError::Params(format!("a category is 1 to {MAX_CATEGORY_CHARS} characters")));
        }
        let t = self.find_task(uid).ok_or_else(|| CmdError::Params(format!("no task `{uid}`")))?;
        let has = t.task.categories.iter().any(|c| c.eq_ignore_ascii_case(&name));
        let on = on.unwrap_or(!has);
        let mut list = t.task.categories.clone();
        if on && !has {
            if list.len() >= MAX_TASK_CATEGORIES {
                return Err(CmdError::Params(format!("a task has at most {MAX_TASK_CATEGORIES} categories")));
            }
            list.push(name.clone());
        } else if !on {
            list.retain(|c| !c.eq_ignore_ascii_case(&name));
        }
        self.update_task(uid, TaskChange { categories: Some(list.clone()), ..Default::default() })?;
        Ok(serde_json::json!({"uid": uid, "category": name, "on": on, "categories": list}))
    }
}
