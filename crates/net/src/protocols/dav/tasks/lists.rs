// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The task lists made, renamed or deleted here, done on the server: a new one is a calendar
//! collection that takes tasks alone (RFC 4791 §5.3.1). Only the account's own lists are changed,
//! and never a calendar that holds appointments as well: they would go, or be renamed, with it.
//! The server is asked what a list takes just before it's deleted.

use quatrelle_model::pim::{DavSync, Pim, TaskListChange, is_dav_task_list};

use super::super::syncing::in_home;
use super::super::{CALDAV, DAV, Dav, xml_escape};
use crate::{NetError, Result};

/// Said of a list that isn't the account's to change, never asked.
const NOT_ALONE: &str = "only the account's own lists that hold nothing but tasks are changed from here";

/// The changes to task lists waiting here, done on the server (they're read again after). One the
/// server refuses is given up, said; one it couldn't be asked about waits for the next sync.
pub(in super::super) fn list_changes(dav: &Dav, home: &str, pim: &Pim, out: &mut DavSync) -> Result<()> {
    for change in &pim.task_list_changes {
        let asked = match change {
            TaskListChange::Create { name } => create(dav, home, name),
            TaskListChange::Rename { list, name } => {
                let own = in_home(list, home) && pim.task_lists.iter().any(|l| l.id == *list && !l.shared_kind && !l.read_only && !l.foreign);
                if own && is_dav_task_list(list) {
                    let body = format!(
                        "<?xml version=\"1.0\" encoding=\"utf-8\"?><d:propertyupdate xmlns:d=\"{DAV}\"><d:set><d:prop><d:displayname>{}</d:displayname></d:prop></d:set></d:propertyupdate>",
                        xml_escape(name)
                    );
                    dav.book_request("PROPPATCH", list, &body)
                } else {
                    Err(NetError::No(NOT_ALONE.into()))
                }
            }
            TaskListChange::Delete { list } => {
                if in_home(list, home) && !pim.calendars.iter().any(|c| c.id == *list) {
                    delete(dav, list)
                } else {
                    Err(NetError::No(NOT_ALONE.into()))
                }
            }
        };
        match asked {
            Ok(200..=299) => out.task_list_changes_done.push(change.clone()),
            Ok(s) if s >= 500 => out.errors.push(format!("task lists: the server answered HTTP {s}; tried again next time")),
            Ok(s) => {
                out.errors.push(format!("task lists: the server refused the change (HTTP {s})"));
                out.task_list_changes_done.push(change.clone());
            }
            Err(e @ NetError::Auth(_)) => return Err(e),
            Err(e @ NetError::No(_)) => {
                out.errors.push(format!("task lists: {e}"));
                out.task_list_changes_done.push(change.clone());
            }
            // Somewhere the account doesn't trust: nothing went there, and nothing will.
            Err(NetError::Untrusted { site }) => {
                out.errors.push(format!("task lists: {site} isn't one of the account's sites; the change isn't sent"));
                out.task_list_changes_done.push(change.clone());
            }
            Err(e) => out.errors.push(format!("task lists: {e}")),
        }
    }
    Ok(())
}

/// A list made, named after its name alone: a sync that made it and lost the answer asks for the
/// same one again, there already.
fn create(dav: &Dav, home: &str, name: &str) -> Result<u16> {
    let url = format!("{}/quatrelle-tasks-{:016x}/", home.trim_end_matches('/'), quatrelle_store::fnv64(&name.to_lowercase()));
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><c:mkcalendar xmlns:d=\"{DAV}\" xmlns:c=\"{CALDAV}\"><d:set><d:prop><d:displayname>{}</d:displayname><c:supported-calendar-component-set><c:comp name=\"VTODO\"/></c:supported-calendar-component-set></d:prop></d:set></c:mkcalendar>",
        xml_escape(name)
    );
    match dav.book_request("MKCALENDAR", &url, &body)? {
        // Something there already (RFC 4791 §5.3.1.2): made, when it's a list of tasks.
        s @ (403 | 405 | 409) => Ok(if tasks_alone(dav, &url)? == Some(true) { 201 } else { s }),
        s => Ok(s),
    }
}

/// A list deleted, if it still holds nothing but tasks; one gone already is.
fn delete(dav: &Dav, list: &str) -> Result<u16> {
    match tasks_alone(dav, list)? {
        None => Ok(204),
        Some(false) => Err(NetError::No(NOT_ALONE.into())),
        Some(true) => Ok(match dav.book_request("DELETE", list, "")? {
            404 | 410 => 204,
            s => s,
        }),
    }
}

/// Whether the collection at `url` says it takes tasks and nothing else; `None`: there's none.
fn tasks_alone(dav: &Dav, url: &str) -> Result<Option<bool>> {
    match dav.propfind_or(url, "0", "<d:resourcetype/><c:supported-calendar-component-set/>")? {
        Ok((found, _)) => {
            Ok(Some(found.iter().any(|i| i.kinds.iter().any(|k| k == "calendar") && !i.comps.is_empty() && i.comps.iter().all(|c| c == "VTODO"))))
        }
        Err(404 | 410) => Ok(None),
        // Not said this time: asked again next time.
        Err(status) => Err(NetError::Later(format!("the server didn't say what the list holds (HTTP {status})"))),
    }
}
