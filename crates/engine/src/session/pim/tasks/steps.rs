// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A task's steps: tasks of the same list that name it as their parent (`RELATED-TO`, RFC 5545
//! §3.8.4.5), shown under it and indented. A parent that isn't there, or a loop, makes a task like
//! any other: what a server says of them only changes where a row is, never whether it's shown.

use std::collections::{HashMap, HashSet};

use super::*;

/// How deep a row is indented: a step deeper shows at that depth.
pub const STEP_DEPTH_MAX: u8 = 8;

/// Why a task can't be a step where it is.
pub(super) const NO_STEPS: &str = "this account's server keeps no steps under a task";

impl Session {
    /// Whether task `uid` (empty: a new one) in `list` can be a step of `parent` (empty: of none).
    pub(super) fn may_be_step(&self, uid: &str, account: &str, list: &str, parent: &str) -> Result<(), CmdError> {
        if parent.is_empty() {
            return Ok(());
        }
        let tasks = self.pim.get(account).map(|p| p.tasks.as_slice()).unwrap_or_default();
        let find = |uid: &str| tasks.iter().find(|t| t.task.uid == uid);
        if find(parent).is_none_or(|t| t.list != list) {
            return Err(CmdError::Params(format!("no task `{parent}` in that list")));
        }
        // Up from it: never itself.
        let mut seen: HashSet<&str> = HashSet::new();
        let mut at = parent;
        while !at.is_empty() && seen.insert(at) {
            if at == uid {
                return Err(CmdError::Disabled("a task can't be a step of itself, nor of one of its own steps".into()));
            }
            at = find(at).map_or("", |t| t.task.parent.as_str());
        }
        Ok(())
    }

    /// The tasks that task `uid` can be made a step of: their uids and subjects, by subject, those
    /// to do alone, at most `most`.
    pub fn task_can_be_under(&self, uid: &str, most: usize) -> Vec<(String, String)> {
        let Some(at) = self.task_ref(uid) else { return Vec::new() };
        let under: HashSet<String> = self.steps_under(at.account, uid).into_iter().collect();
        let tasks = self.pim.get(at.account).map(|p| p.tasks.as_slice()).unwrap_or_default();
        let mut out: Vec<(String, String)> = tasks
            .iter()
            .filter(|t| t.list == at.list && t.task.uid != uid && !t.task.is_complete() && !under.contains(&t.task.uid))
            .map(|t| (t.task.uid.clone(), t.task.subject.clone()))
            .collect();
        out.sort_by_cached_key(|(uid, subject)| (subject.to_lowercase(), uid.clone()));
        out.truncate(most);
        out
    }

    /// The steps of task `uid`, and theirs, in the same list of `account`.
    pub(super) fn steps_under(&self, account: &str, uid: &str) -> Vec<String> {
        let tasks = self.pim.get(account).map(|p| p.tasks.as_slice()).unwrap_or_default();
        let mut under: HashMap<(&str, &str), Vec<&str>> = HashMap::new();
        for t in tasks.iter().filter(|t| !t.task.parent.is_empty()) {
            under.entry((&t.list, &t.task.parent)).or_default().push(&t.task.uid);
        }
        let Some(list) = tasks.iter().find(|t| t.task.uid == uid).map(|t| t.list.as_str()) else { return Vec::new() };
        let mut out: Vec<String> = Vec::new();
        let mut seen: HashSet<&str> = HashSet::from([uid]);
        let mut next: Vec<&str> = vec![uid];
        while let Some(at) = next.pop() {
            for s in under.get(&(list, at)).into_iter().flatten().filter(|s| seen.insert(s)) {
                out.push((*s).to_string());
                next.push(s);
            }
        }
        out
    }
}

/// The rows of a list with each task's steps under it: for each row, the rows right under it
/// (`steps`), and whether it's under none of them (`top`). A step is under its task when both are
/// among `rows`, in the same list, and both done or both not.
pub(super) struct Nested {
    pub steps: Vec<Vec<usize>>,
    pub top: Vec<bool>,
}

impl Nested {
    pub fn new(rows: &[TodoRef]) -> Nested {
        let mut at: HashMap<(&str, &str, &str), usize> = HashMap::new();
        for (i, t) in rows.iter().enumerate().filter_map(|(i, r)| r.task().map(|t| (i, t))) {
            at.entry((&t.account, &t.list, &t.task.uid)).or_insert(i);
        }
        let parent: Vec<Option<usize>> = rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let t = r.task().filter(|t| !t.task.parent.is_empty())?;
                let up = *at.get(&(t.account.as_str(), t.list.as_str(), t.task.parent.as_str()))?;
                (up != i && rows.get(up).is_some_and(|p| p.is_complete() == r.is_complete())).then_some(up)
            })
            .collect();
        // A row whose way up comes to no top is in a loop, or under one: at the top itself.
        let mut comes_out: Vec<Option<bool>> = vec![None; rows.len()];
        for i in 0..rows.len() {
            let mut way = Vec::new();
            let mut on_way = HashSet::new();
            let mut j = i;
            let ends = loop {
                match comes_out.get(j).copied().flatten() {
                    Some(b) => break b,
                    None if !on_way.insert(j) => break false,
                    None => way.push(j),
                }
                match parent.get(j).copied().flatten() {
                    Some(up) => j = up,
                    None => break true,
                }
            };
            for w in way {
                if let Some(c) = comes_out.get_mut(w) {
                    *c = Some(ends);
                }
            }
        }
        let mut n = Nested { steps: vec![Vec::new(); rows.len()], top: vec![true; rows.len()] };
        for (i, up) in parent.into_iter().enumerate() {
            if let Some(up) = up.filter(|_| comes_out.get(i).copied().flatten() == Some(true))
                && let (Some(steps), Some(top)) = (n.steps.get_mut(up), n.top.get_mut(i))
            {
                steps.push(i);
                *top = false;
            }
        }
        n
    }

    /// `i` and all under it, in order, each with how deep it is.
    pub fn with_steps(&self, i: usize) -> Vec<(usize, u8)> {
        let mut out = Vec::new();
        let mut next = vec![(i, 0u8)];
        while let Some((at, depth)) = next.pop() {
            out.push((at, depth));
            let below = depth.saturating_add(1).min(STEP_DEPTH_MAX);
            next.extend(self.steps.get(at).into_iter().flatten().rev().map(|s| (*s, below)));
        }
        out
    }
}
