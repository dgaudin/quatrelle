// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The account's Notes and Tasks folders (and its other task lists) read by their changes, from
//! the state kept with them ([`Pim::notes_state`], [`Pim::tasks_state`], each other list's own). A sync gives the engine the whole list, as a whole
//! read does (what's kept here and unchanged, with what changed): it keeps those changed here
//! meanwhile, and those never sent. Other people's Tasks opened here are read whole, bounded, and
//! kept apart ([`others_tasks_read`]).

use quatrelle_model::pim::StoredTask;

use super::super::tasks::{TASK_FIELDS, task_of};
use super::*;

/// A list's folder (its element) read: by its changes when a state is kept and something it
/// stands for is here (`here`), else whole. The items read, the items touched (`None`: read
/// whole), and the state.
fn read_list(
    c: &Client,
    element: &str,
    label: &str,
    kept: &str,
    here: bool,
    again: &[String],
    shape: Shape,
) -> Result<(Vec<El>, Option<HashSet<String>>, String)> {
    if let Some(read) = read_changes(c, element, label, if here { kept } else { "" }, again, shape)? {
        log::info!("{label} read by their changes: {} made or changed, {} deleted", read.changed, read.deleted);
        return Ok((read.found, Some(read.touched), read.state));
    }
    let state = state_now(c, element, label)?.unwrap_or_default();
    let shape = match shape {
        Shape::All(extra) => extra,
        Shape::Appointment => "",
    };
    Ok((items_in(c, element, shape, None)?, None, state))
}

/// The ids of the items `prefix` (`note:`, `task:`) names among `again` (deletions refused).
fn ids(again: &[String], prefix: &str) -> Vec<String> {
    again.iter().filter_map(|h| h.strip_prefix(prefix)).map(str::to_string).collect()
}

/// The server's notes now, and the state they were read up to; a mailbox without a Notes folder
/// keeps them on this computer (an error).
pub(in crate::exchange::ews_pim) fn notes_read(c: &Client, pim: &Pim, again: &[String]) -> Result<(Vec<StoredNote>, String)> {
    let here = pim.notes.iter().any(|n| n.href.starts_with("note:"));
    let (found, touched, state) =
        read_list(c, &distinguished("notes"), "the notes", &pim.notes_state, here, &ids(again, "note:"), Shape::All(NOTE_FIELDS))?;
    let mut list: Vec<StoredNote> = found.iter().filter_map(note_of).collect();
    if let Some(touched) = touched {
        // Those kept, unchanged there; one changed here is the engine's.
        let keep = |n: &&StoredNote| n.href.strip_prefix("note:").is_some_and(|id| !touched.contains(id)) && !n.dirty;
        list.extend(pim.notes.iter().filter(keep).cloned());
    }
    Ok((list, state))
}

/// The server's tasks of its Tasks folder now, and the state they were read up to; a mailbox
/// without a Tasks folder keeps them on this computer (an error).
pub(in crate::exchange::ews_pim) fn tasks_read(c: &Client, pim: &Pim, again: &[String]) -> Result<(Vec<StoredTask>, String)> {
    tasks_read_in(c, pim, &distinguished("tasks"), "", &pim.tasks_state, again)
}

/// The tasks of the folder `element` names now, as list `list` of the account (empty: its own,
/// the Tasks), read from `kept` (the state kept with it), and the state they were read up to.
pub(in crate::exchange::ews_pim) fn tasks_read_in(
    c: &Client,
    pim: &Pim,
    element: &str,
    list: &str,
    kept: &str,
    again: &[String],
) -> Result<(Vec<StoredTask>, String)> {
    let mine = |t: &StoredTask| t.list == list;
    // Kept by a version that read less of a task: read whole once.
    let kept = if pim.tasks_read_as == quatrelle_model::pim::tasks::TASKS_READ_AS { kept } else { "" };
    let here = pim.tasks.iter().any(|t| mine(t) && t.href.starts_with("task:"));
    let label = if list.is_empty() { "the tasks" } else { "a task list" };
    let (found, touched, state) = read_list(c, element, label, kept, here, &ids(again, "task:"), Shape::All(TASK_FIELDS))?;
    let mut out: Vec<StoredTask> = found
        .iter()
        .filter_map(task_of)
        .map(|mut t| {
            t.list = list.to_string();
            t
        })
        .collect();
    if let Some(touched) = touched {
        // Not one moved here (`Pim::task_moves`): it was still in another folder as the sync
        // began, and the move sent before this read gave it another id, read here if it's there.
        // Kept, its old id came back beside the new one.
        let keep = |t: &&StoredTask| {
            mine(t) && t.href.strip_prefix("task:").is_some_and(|id| !touched.contains(id)) && !t.dirty && !pim.task_moves.contains_key(&t.href)
        };
        out.extend(pim.tasks.iter().filter(keep).cloned());
    }
    Ok((out, state))
}

/// Other people's Tasks opened here by their addresses, read whole (at most
/// [`quatrelle_model::pim::MAX_OTHERS_TASKS`] each), each in its own list
/// (`shared-tasks:<address>`): read-only, never sent. One that can't be read keeps what was read
/// of it before, and says why.
pub(in crate::exchange::ews_pim) fn others_tasks_read(c: &Client, pim: &Pim, out: &mut DavSync) -> Vec<StoredTask> {
    let mut all = Vec::new();
    for email in pim.shared_tasks.iter().take(quatrelle_model::pim::MAX_SHARED_FOLDERS) {
        let list = quatrelle_model::pim::shared_tasks_id(email);
        match items_in(c, &super::others::folder_of(c, email, "tasks"), TASK_FIELDS, None) {
            Ok(items) => {
                let read = items.iter().filter_map(task_of).take(quatrelle_model::pim::MAX_OTHERS_TASKS);
                all.extend(read.map(|t| StoredTask { list: list.clone(), dirty: false, ..t }));
            }
            Err(e) => {
                out.errors.push(format!("{email}'s tasks: {e}"));
                all.extend(pim.others_tasks.iter().filter(|t| t.list == list).cloned());
            }
        }
    }
    all
}
