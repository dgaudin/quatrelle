// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The mailbox's other task lists: the plain folders of tasks under its Tasks (at any depth), as
//! Outlook lists them under My Tasks. Listed with one `FindFolder` per sync, each read by its
//! changes as the Tasks is (its state kept with its entry, [`TaskListInfo::state`]); a task is
//! made in its own list's folder. And the lists made, renamed or deleted here
//! ([`Pim::task_list_changes`]), done on the server first: `CreateFolder` of a `TasksFolder`
//! under the Tasks, `UpdateFolder` of its name, `DeleteFolder` into Deleted Items with its tasks.
//! The Tasks itself is never renamed or deleted from here.
//!
//! The server's answers are hostile: so many folders at most, ids and names of bounded length
//! ([`super::contact_folders::plain_folders_listed`]).

use quatrelle_model::pim::{MAX_TASK_LISTS, StoredTask, TaskListChange, TaskListInfo, Tombstone, plain_name};

use super::changes::{distinguished, tasks_read_in};
use super::*;

/// The id another task list is kept under: `ews:tasks:<the server's FolderId>`.
pub const TASK_LIST: &str = "ews:tasks:";

/// The plain kind of task folder.
const PLAIN: &str = "IPF.Task";

/// The folder of one of the account's other task lists (`ews:tasks:<id>`).
pub fn task_list_folder(list: &str) -> Option<&str> {
    list.strip_prefix(TASK_LIST).filter(|id| !id.is_empty())
}

/// The element naming the folder a task of list `list` is made in: one of the account's other
/// lists, else its Tasks.
pub(super) fn folder_of(list: &str) -> String {
    match task_list_folder(list) {
        Some(id) => format!("<t:FolderId Id=\"{}\"/>", esc(id)),
        None => distinguished("tasks"),
    }
}

/// The plain folders of tasks under the account's Tasks, at most [`MAX_TASK_LISTS`]: their ids
/// and names.
fn list(c: &Client) -> Result<Vec<(String, String)>> {
    let m = c.call_one(&format!(
        "<m:FindFolder Traversal=\"Deep\"><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>\
         <t:FieldURI FieldURI=\"folder:DisplayName\"/><t:FieldURI FieldURI=\"folder:FolderClass\"/></t:AdditionalProperties></m:FolderShape>\
         <m:IndexedPageFolderView MaxEntriesReturned=\"{}\" Offset=\"0\" BasePoint=\"Beginning\"/>\
         <m:ParentFolderIds><t:DistinguishedFolderId Id=\"tasks\"/></m:ParentFolderIds></m:FindFolder>",
        4 * MAX_TASK_LISTS
    ))?;
    Ok(task_folders_listed(&m))
}

/// The plain folders of tasks a `FindFolder` answer lists (`m`, its response message), at most
/// [`MAX_TASK_LISTS`], each id and name of bounded length: their ids and names. The fuzz target
/// reads answers so.
pub fn task_folders_listed(m: &El) -> Vec<(String, String)> {
    super::contact_folders::plain_folders_listed(m, PLAIN, MAX_TASK_LISTS, "Tasks")
}

/// The deletions the server refused in list `list` (empty: the account's own), to read again.
pub(super) fn again_in(refused: &[Tombstone], list: &str) -> Vec<String> {
    refused.iter().filter(|t| t.href.starts_with("task:") && t.calendar == list).map(|t| t.href.clone()).collect()
}

/// The account's other task lists read into `tasks` (their tasks), each by its changes: the
/// lists as the server has them, or `None` when the listing failed (what's kept of them then
/// stays as it was). One the server won't read keeps its tasks as they were.
pub(super) fn read_all(c: &Client, pim: &Pim, refused: &[Tombstone], tasks: &mut Vec<StoredTask>) -> Option<Vec<TaskListInfo>> {
    let kept_as_were = |list: &str, tasks: &mut Vec<StoredTask>| {
        tasks.extend(pim.tasks.iter().filter(|t| t.list == list && !t.dirty && t.href.starts_with("task:")).cloned());
    };
    let listed = match list(c) {
        Ok(l) => l,
        Err(e) => {
            log::info!("the account's other task lists weren't listed ({e}): kept as they were");
            for l in pim.task_lists.iter().filter(|l| task_list_folder(&l.id).is_some()) {
                kept_as_were(&l.id, tasks);
            }
            return None;
        }
    };
    let mut lists = Vec::new();
    for (folder_id, name) in listed {
        let id = format!("{TASK_LIST}{folder_id}");
        let state = pim.task_lists.iter().find(|l| l.id == id).map(|l| l.state.clone()).unwrap_or_default();
        let folder = format!("<t:FolderId Id=\"{}\"/>", esc(&folder_id));
        match tasks_read_in(c, pim, &folder, &id, &state, &again_in(refused, &id)) {
            Ok((found, state)) => {
                tasks.extend(found);
                lists.push(TaskListInfo { id, name, state, ..Default::default() });
            }
            Err(e) => {
                log::info!("one of the account's other task lists wasn't read: {e}");
                kept_as_were(&id, tasks);
                // One a version that read less of a task left: still to read whole.
                let state = if pim.tasks_read_as == quatrelle_model::pim::tasks::TASKS_READ_AS { state } else { String::new() };
                lists.push(TaskListInfo { id, name, state, ..Default::default() });
            }
        }
    }
    Some(lists)
}

/// The changes to task lists made here, done on the server: those done, or that it refused for
/// good (said in the errors), noted in `out`; one it couldn't be asked about waits for the next
/// sync.
pub(super) fn apply_changes(c: &Client, pim: &Pim, out: &mut DavSync) {
    let only = || NetError::No("only the account's other task lists are changed from here".into());
    for change in &pim.task_list_changes {
        let asked = match change {
            TaskListChange::Create { name } => super::contact_folders::create_folder(
                c,
                &format!(
                    "<m:CreateFolder><m:ParentFolderId><t:DistinguishedFolderId Id=\"tasks\"/></m:ParentFolderId><m:Folders><t:TasksFolder>\
                     <t:FolderClass>{PLAIN}</t:FolderClass><t:DisplayName>{}</t:DisplayName></t:TasksFolder></m:Folders></m:CreateFolder>",
                    esc(&plain_name(name))
                ),
            ),
            TaskListChange::Rename { list, name } => match task_list_folder(list) {
                Some(id) => c
                    .call_one(&format!(
                        "<m:UpdateFolder><m:FolderChanges><t:FolderChange><t:FolderId Id=\"{}\"/><t:Updates><t:SetFolderField>\
                         <t:FieldURI FieldURI=\"folder:DisplayName\"/><t:TasksFolder><t:DisplayName>{}</t:DisplayName></t:TasksFolder>\
                         </t:SetFolderField></t:Updates></t:FolderChange></m:FolderChanges></m:UpdateFolder>",
                        esc(id),
                        esc(&plain_name(name))
                    ))
                    .map(drop),
                None => Err(only()),
            },
            // Into Deleted Items with its tasks, as Outlook deletes one (never with other lists
            // inside it).
            TaskListChange::Delete { list } => match task_list_folder(list) {
                Some(id) => super::contact_folders::delete_folder(c, id),
                None => Err(only()),
            },
        };
        match asked {
            Ok(()) => out.task_list_changes_done.push(change.clone()),
            Err(e @ NetError::No(_)) => {
                out.errors.push(format!("task lists: {e}"));
                out.task_list_changes_done.push(change.clone());
            }
            Err(e) => out.errors.push(format!("task lists: {e}")),
        }
    }
}
