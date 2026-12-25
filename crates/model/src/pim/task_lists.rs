// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An account's other task lists, besides its own (Exchange's Tasks folder, or the one this
//! computer keeps): the lists made here or found on the server ([`TaskListInfo`]), and the lists
//! made, renamed or deleted here ([`TaskListChange`]), kept with the account's tasks until a sync
//! does the same on its server.

use serde::{Deserialize, Serialize};

/// What's put before the id of a task list made on this computer.
pub const LOCAL_TASK_LIST: &str = "local:";

/// The most changes to task lists waiting at once (one more is refused until a sync).
pub const MAX_TASK_LIST_CHANGES: usize = 32;

/// The most other task lists an account keeps.
pub const MAX_TASK_LISTS: usize = 64;

/// The longest name of a task list, in characters.
pub const TASK_LIST_NAME_CHARS: usize = 255;

/// Whether a task list is kept on this computer alone (its tasks never go to a server).
pub fn is_local_task_list(id: &str) -> bool {
    id.strip_prefix(LOCAL_TASK_LIST).is_some_and(|rest| !rest.is_empty())
}

/// What's put before the Graph id of a Microsoft To Do list kept as a task list
/// (`graph:todo:<id>`); the default To Do list is the account's own (an empty
/// [`crate::pim::StoredTask::list`]).
pub const TODO_TASK_LIST: &str = "graph:todo:";

/// What a Microsoft To Do task's href starts with (`graph-task:<list>/<id>`).
pub const TODO_TASK_HREF: &str = "graph-task:";

/// The raw Graph id of the To Do list a task list id names, when it is one.
pub fn todo_task_list(list: &str) -> Option<&str> {
    list.strip_prefix(TODO_TASK_LIST).filter(|id| !id.is_empty())
}

/// Whether `href` is a Microsoft To Do task's item.
pub fn is_todo_task(href: &str) -> bool {
    href.starts_with(TODO_TASK_HREF)
}

/// One of an account's other task lists: its id (`local:<n>` for one kept here, the server's
/// own for one on it), its name, and where its folder was last read up to (Exchange's sync
/// state; empty: read whole next time).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskListInfo {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub state: String,
    /// Someone else's (a Microsoft To Do list shared with the account, not owned by it): shown,
    /// never renamed or deleted from here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub foreign: bool,
    /// Its color on its server (`0xRRGGBB`), when it has one (CalDAV).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u32>,
    /// Its tasks are read here, never changed (a CalDAV list the account may only read).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
    /// The collection holds more than tasks (a calendar that takes both): it's never renamed or
    /// deleted as a list, its appointments would go with it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared_kind: bool,
}

/// Whether a task list is a collection of a CalDAV server: its id is the collection's address.
pub fn is_dav_task_list(id: &str) -> bool {
    id.starts_with("https://") || id.starts_with("http://")
}

/// A change to an account's task lists made here, done on its server by the next sync, which
/// says so ([`super::DavSync::task_list_changes_done`]); the lists are then read again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "camelCase")]
pub enum TaskListChange {
    /// A new task list called `name` (Exchange: a folder of tasks under its Tasks).
    Create { name: String },
    /// One renamed (`list`: its id, as the account keeps it).
    Rename { list: String, name: String },
    /// One deleted with its tasks (Exchange: into Deleted Items).
    Delete { list: String },
}

impl TaskListChange {
    /// The list it changes (none for one to make).
    pub fn list(&self) -> Option<&str> {
        match self {
            TaskListChange::Create { .. } => None,
            TaskListChange::Rename { list, .. } | TaskListChange::Delete { list } => Some(list),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_task_lists_are_told_apart() {
        assert!(is_local_task_list("local:x1"));
        assert!(!is_local_task_list("local:") && !is_local_task_list("ews:tasks:F1") && !is_local_task_list(""));
        let c = TaskListChange::Rename { list: "ews:tasks:F1".into(), name: "Home".into() };
        assert_eq!(c.list(), Some("ews:tasks:F1"));
        assert_eq!(TaskListChange::Create { name: "x".into() }.list(), None);
        // Kept as the account's file has it.
        let text = serde_json::to_string(&c).unwrap();
        assert_eq!(serde_json::from_str::<TaskListChange>(&text).unwrap(), c);
    }
}
