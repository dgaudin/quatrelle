// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Microsoft To Do lists and tasks through Microsoft Graph (`/me/todo/…`).
//!
//! To Do's own Tasks list (its well-known `defaultList`) is the account's own list here (an
//! empty [`StoredTask::list`]); each other list is a task list of its own
//! (`graph:todo:<id>`), and a task's item is `graph-task:<list>/<id>`. To Do's Flagged email list
//! isn't a list here: its tasks are the flagged messages, which the To-Do Bar lists from the mail
//! itself.
//!
//! What the server sends is hostile: a listing is read whole or not at all
//! ([`Client::all_whole`]: past its bound, or whose pages leave the account's server, it's
//! refused rather than cut short — a truncated read would take the tasks past the cap out of
//! their list), and each field is bounded.

mod lists;
mod reading;
mod writing;

pub(super) use lists::{ToDoList, list_of, lists};
pub(crate) use reading::recurrence_keeps;
pub(super) use reading::{moment, read, task_of};
#[cfg(test)]
pub(super) use writing::task_json;
pub(super) use writing::{push, push_deletions};

use quatrelle_model::pim::{
    MAX_TASK_LISTS, Pim, StoredTask, TASK_LIST_NAME_CHARS, TODO_TASK_HREF, TODO_TASK_LIST, Task, TaskListChange, TaskStatus, is_todo_task,
    plain_name, todo_task_list,
};

use super::*;

/// The most lists read: the engine's own bound ([`MAX_TASK_LISTS`]).
const MAX_LISTS: usize = MAX_TASK_LISTS;
/// The most tasks of one list, and the most pages a listing is followed through.
const MAX_TASKS: usize = 20_000;
/// Bounds on what one task says: its subject, its notes, its categories (count and length), and
/// its id (an id past it names nothing here).
const SUBJECT_KEPT: usize = 1_000;
const NOTES_KEPT: usize = 20_000;
const CATEGORIES_KEPT: usize = 20;
const CATEGORY_KEPT: usize = 255;
const ID_MAX: usize = 512;
/// Asked on every To Do listing, so a server that pages by ten doesn't cap the read at the page
/// count's worth.
const TOP: &str = "?$top=100";

fn href(list: &str, id: &str) -> String {
    format!("{TODO_TASK_HREF}{}/{}", crate::http::pct(list), crate::http::pct(id))
}

fn href_parts(value: &str) -> Option<(String, String)> {
    let rest = value.strip_prefix(TODO_TASK_HREF)?;
    let (list, id) = rest.split_once('/')?;
    if list.is_empty() || id.is_empty() {
        return None;
    }
    Some((crate::oauth::unpct(list), crate::oauth::unpct(id)))
}

fn path(list: &str, id: Option<&str>) -> String {
    match id {
        Some(id) => format!("/me/todo/lists/{}/tasks/{}", seg(list), seg(id)),
        None => format!("/me/todo/lists/{}/tasks", seg(list)),
    }
}

fn task_path(href: &str) -> Result<String> {
    let (list, id) = href_parts(href).ok_or_else(|| NetError::No(format!("{}: invalid task id", what())))?;
    Ok(path(&list, Some(&id)))
}

/// A task's `@odata.etag`, kept as its id is: one past [`ID_MAX`] is dropped (it is only kept,
/// never sent back), not stored whatever its size.
fn etag(v: &Value) -> String {
    let etag = s(v, "@odata.etag");
    if etag.len() > ID_MAX { String::new() } else { etag }
}

fn what() -> &'static str {
    "Microsoft To Do"
}

fn refusal(e: &NetError) -> String {
    match e {
        NetError::No(message) if message.starts_with("HTTP 403") => {
            format!("sign in again to allow Quatrelle to sync Microsoft To Do tasks ({message})")
        }
        _ => format!("{}: {e}", what()),
    }
}

/// For the fuzz target: a `todoTask` as Quatrelle's task.
#[doc(hidden)]
pub fn task_of_fuzz(data: &[u8]) {
    if let Ok(v) = serde_json::from_slice::<Value>(data) {
        let _ = task_of(&v, "TL", "graph-task:TL/x", None);
    }
}

/// For the fuzz target: a To Do list as Graph gives it.
#[doc(hidden)]
pub fn list_of_fuzz(data: &[u8]) {
    if let Ok(v) = serde_json::from_slice::<Value>(data) {
        let _ = list_of(&v, true);
        let _ = list_of(&v, false);
    }
}

/// For the fuzz target: a `dateTimeTimeZone` as To Do gives it.
#[doc(hidden)]
pub fn moment_fuzz(data: &[u8]) {
    if let Ok(v) = serde_json::from_slice::<Value>(data) {
        let _ = moment(Some(&v));
    }
}

/// For the fuzz target: whether a converted rule keeps the one as written (`{"rule": …, "converted": …}`).
#[doc(hidden)]
pub fn recurrence_keeps_fuzz(data: &[u8]) {
    if let Ok(v) = serde_json::from_slice::<Value>(data)
        && let (Some(rule), Some(converted)) = (v.get("rule").and_then(Value::as_str), v.get("converted"))
    {
        let _ = recurrence_keeps(rule, converted);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A listing is read to its last page, and one with more than it may hold isn't taken as
    /// whole: before, the first `max` came in as if they were all, and the tasks past the cap
    /// were taken out of their list here.
    #[test]
    fn a_listing_is_whole_or_none() {
        let mut d = crate::fakes::fake_graph::Data::default();
        d.folder("Inbox", None, Some("inbox"));
        d.task_lists.push(("TL".into(), "Tasks".into()));
        for n in 0..5 {
            d.tasks.push(json!({"id": format!("T{n}"), "list": "TL", "title": "x", "status": "notStarted", "importance": "normal"}));
        }
        let server = crate::fakes::fake_graph::serve(d);
        let c = Client::connect(&server.base, crate::fakes::fake_graph::TOKEN).unwrap();
        assert_eq!(c.all_whole(&path("TL", None), 5).unwrap().map(|v| v.len()), Some(5), "three pages of two");
        assert!(c.all_whole(&path("TL", None), 4).unwrap().is_none(), "over the bound: refused, not truncated");
        // The same past the bytes its pages may bring in together.
        let small = c.with_round_bytes(300);
        assert!(small.all_whole(&path("TL", None), 5).unwrap().is_none(), "over the bytes: refused, not truncated");
    }

    /// An etag is kept as an id is: one past the bound isn't stored whatever its size.
    #[test]
    fn a_huge_etag_isnt_kept() {
        let v = json!({"id": "T1", "title": "x", "status": "notStarted", "@odata.etag": "e".repeat(ID_MAX + 1)});
        let task = task_of(&v, "", "graph-task:TL/T1", None).unwrap();
        assert!(task.etag.is_empty(), "{} bytes kept", task.etag.len());
        let v = json!({"id": "T1", "title": "x", "status": "notStarted", "@odata.etag": "W/\"e1\""});
        assert_eq!(task_of(&v, "", "graph-task:TL/T1", None).unwrap().etag, "W/\"e1\"");
    }

    #[test]
    fn task_rules_keep_every_constraint() {
        let task = Task { uid: "t".into(), rrule: Some("FREQ=DAILY;BYDAY=MO".into()), ..Default::default() };
        assert!(task_json(&task, false, quatrelle_model::pim::tasks::CH_ALL, Default::default()).is_err());
        let daily = Task { rrule: Some("FREQ=DAILY".into()), ..task };
        assert!(task_json(&daily, false, quatrelle_model::pim::tasks::CH_ALL, Default::default()).is_ok());
        // The same rule written another way is kept: an end as Quatrelle's repeat writes it (the
        // day alone), a number with a nought before it, a list's days in another order.
        let due = Some(1_792_000_000 / 86_400);
        for kept in ["FREQ=WEEKLY;BYDAY=MO;UNTIL=20271231", "FREQ=WEEKLY;BYDAY=MO;INTERVAL=02", "FREQ=WEEKLY;BYDAY=WE,MO", "FREQ=DAILY;COUNT=05"] {
            let t = Task { rrule: Some(kept.into()), due, ..daily.clone() };
            assert!(task_json(&t, false, quatrelle_model::pim::tasks::CH_ALL, Default::default()).is_ok(), "{kept}");
        }
        for lost in ["FREQ=WEEKLY;BYDAY=MO;BYHOUR=9", "FREQ=MONTHLY;BYMONTHDAY=1,15"] {
            let t = Task { rrule: Some(lost.into()), due, ..daily.clone() };
            assert!(task_json(&t, false, quatrelle_model::pim::tasks::CH_ALL, Default::default()).is_err(), "{lost}");
        }
        let padded = Task { rrule: Some("FREQ=WEEKLY;BYDAY=MO;INTERVAL=02".into()), ..daily };
        assert!(task_json(&padded, false, quatrelle_model::pim::tasks::CH_ALL, Default::default()).is_ok());
    }

    /// A list as Graph gives it: the default one is the account's own, Flagged email isn't a
    /// list, another is `graph:todo:<id>`.
    #[test]
    fn lists_are_whose_they_are() {
        let default = list_of(&json!({"id": "TL-T", "displayName": "Tasks", "wellknownListName": "defaultList"}), true).unwrap();
        assert_eq!((default.raw.as_str(), default.id.as_str(), default.name.as_str()), ("TL-T", "", "Tasks"));
        let other = list_of(&json!({"id": "TL-G", "displayName": "Groceries", "wellknownListName": "none"}), false).unwrap();
        assert_eq!((other.raw.as_str(), other.id.as_str()), ("TL-G", "graph:todo:TL-G"));
        assert!(list_of(&json!({"id": "TL-F", "wellknownListName": "flaggedEmails"}), false).is_none());
        assert!(list_of(&json!({"displayName": "No id"}), false).is_none());
        // A list shared with the account (not owned by it) is foreign; its name is on one line;
        // an id past the bound names nothing.
        let shared = list_of(&json!({"id": "TL-S", "displayName": "Shared\nlist", "isOwner": false}), false).unwrap();
        assert!(shared.foreign && shared.name == "Shared list", "{:?}", shared.name);
        assert!(list_of(&json!({"id": "x".repeat(ID_MAX + 1), "displayName": "Big"}), false).is_none());
    }

    /// A field the read cut is never written back, and a PATCH sends only the fields changed
    /// here since the read: a change made elsewhere (a phone) to another field isn't overwritten.
    #[test]
    fn a_cut_field_is_never_written_back_and_a_patch_sends_only_what_changed() {
        use quatrelle_model::pim::tasks::{CH_CATEGORIES, CH_NOTES, CH_SUBJECT, TaskCut};
        let task = Task { uid: "t".into(), subject: "S".into(), notes: "notes".into(), categories: vec!["C".into()], ..Default::default() };
        let cut = TaskCut { notes: true, ..Default::default() };
        // A PATCH of the notes on a notes-cut task: the body is never sent back.
        let v = task_json(&task, true, CH_NOTES, cut).unwrap();
        assert!(v.get("body").is_none() && v.as_object().unwrap().is_empty(), "{v}");
        // A PATCH of the subject: only the title goes.
        let v = task_json(&task, true, CH_SUBJECT, cut).unwrap();
        assert_eq!(v.as_object().unwrap().keys().collect::<Vec<_>>(), ["title"], "{v}");
        // A PATCH of the categories on an uncut task: only they go.
        let v = task_json(&task, true, CH_CATEGORIES, TaskCut::default()).unwrap();
        assert_eq!(v.as_object().unwrap().keys().collect::<Vec<_>>(), ["categories"], "{v}");
        // A create sends everything but the cut field.
        let v = task_json(&task, false, 0, cut).unwrap();
        assert!(v.get("title").is_some() && v.get("categories").is_some() && v.get("body").is_none(), "{v}");
    }

    /// What the read cut is marked, the bounds strict: a note of 20 001 characters is cut, one
    /// of 20 000 isn't, and likewise a category's length and the categories' count.
    #[test]
    fn what_a_read_cut_is_marked_with_strict_bounds() {
        let read = |v: Value| task_of(&v, "TL", "graph-task:TL/x", None).unwrap();
        let with_notes = |n: usize| json!({"id": "x", "title": "t", "body": {"contentType": "text", "content": "a".repeat(n)}});
        assert!(read(with_notes(NOTES_KEPT + 1)).cut.notes);
        assert!(!read(with_notes(NOTES_KEPT)).cut.notes);
        let with_categories = |n: usize, len: usize| json!({"id": "x", "title": "t", "categories": vec!["c".repeat(len); n]});
        assert!(read(with_categories(CATEGORIES_KEPT + 1, 1)).cut.categories);
        assert!(!read(with_categories(CATEGORIES_KEPT, 1)).cut.categories);
        assert!(read(with_categories(1, CATEGORY_KEPT + 1)).cut.categories);
        assert!(!read(with_categories(1, CATEGORY_KEPT)).cut.categories);
        assert_eq!(read(with_notes(NOTES_KEPT + 1)).task.notes.chars().count(), NOTES_KEPT);
    }
}
