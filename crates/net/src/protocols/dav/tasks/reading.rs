// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The server's lists that hold tasks, read with its calendars. What the engine gets replaces what
//! it has, so a task is left out only when the server lists its collection whole without it: one
//! named without its version, asked for and not given, or that can't be read stays as it was here,
//! and its list is read again next time; a list the home no longer names is asked for itself.

use std::collections::{HashMap, HashSet};

use quatrelle_model::ical;
use quatrelle_model::pim::tasks::TASKS_READ_AS;
use quatrelle_model::pim::{CalendarInfo, DavSync, MAX_TASK_LISTS, Pim, StoredTask, TaskListInfo, is_dav_task_list};
use quatrelle_model::zone::Zone;

use super::super::syncing::Changed;
use super::super::{Dav, Item};
use super::{Touched, list_there, place_in, takes};
use crate::{NetError, Result};

/// The most tasks taken from a server's lists.
const TASKS_MAX: usize = 10_000;

/// The lists that hold tasks, as a sync reads them.
pub(in super::super) struct Lists<'a> {
    dav: &'a Dav,
    pim: &'a Pim,
    touched: &'a Touched,
    /// The tasks kept were read as this version reads them.
    current: bool,
    tasks: Vec<StoredTask>,
    lists: Vec<TaskListInfo>,
    /// The collections the home names that take tasks.
    named: HashSet<String>,
}

/// A collection's color, `#RRGGBB` or `#RRGGBBAA`.
fn color(c: &Item) -> Option<u32> {
    let hex = c.props.get("calendar-color")?.trim().strip_prefix('#')?;
    let digits = hex.get(..6).filter(|_| matches!(hex.len(), 6 | 8))?;
    digits.bytes().all(|b| b.is_ascii_hexdigit()).then(|| u32::from_str_radix(digits, 16).ok()).flatten()
}

impl<'a> Lists<'a> {
    pub fn new(dav: &'a Dav, pim: &'a Pim, touched: &'a Touched) -> Self {
        Lists { dav, pim, touched, current: pim.tasks_read_as == TASKS_READ_AS, tasks: Vec::new(), lists: Vec::new(), named: HashSet::new() }
    }

    fn known(&self, id: &str) -> Option<&'a TaskListInfo> {
        self.pim.task_lists.iter().find(|l| l.id == id)
    }

    /// Whether what's kept of the collection's tasks is what it has at the version `ctag`.
    pub fn same(&self, c: &Item, ctag: &str) -> bool {
        !takes(c, "VTODO")
            || (self.current
                && !self.touched.lists.contains(&c.href)
                // One that doesn't say what it takes and held no task isn't listed.
                && self.known(&c.href).map_or(c.comps.is_empty(), |l| l.state == ctag))
    }

    /// The versions of the collection's tasks kept, by address, but those to read again.
    pub fn have(&self, list: &str) -> HashMap<&'a str, &'a str> {
        let pim: &'a Pim = self.pim;
        pim.tasks
            .iter()
            .filter(|t| self.current && !t.href.is_empty() && list_there(pim, t) == list && !self.touched.items.contains(&t.href))
            .map(|t| (t.href.as_str(), t.etag.as_str()))
            .collect()
    }

    /// The list a collection is, read up to `state`; one that doesn't say it takes tasks is one
    /// once it holds any (`holds`), or was before.
    fn list(&mut self, c: &Item, info: &CalendarInfo, state: &str, holds: bool) {
        self.named.insert(c.href.clone());
        if self.lists.len() >= MAX_TASK_LISTS || (c.comps.is_empty() && !holds && self.known(&c.href).is_none()) {
            return;
        }
        self.lists.push(TaskListInfo {
            id: c.href.clone(),
            name: info.name.clone(),
            state: state.to_string(),
            foreign: false,
            color: color(c),
            read_only: info.read_only,
            shared_kind: takes(c, "VEVENT"),
        });
    }

    /// The collection didn't change: its tasks stay as they are.
    pub fn unchanged(&mut self, c: &Item, info: &CalendarInfo, out: &mut DavSync) {
        if takes(c, "VTODO") {
            self.list(c, info, &info.ctag, false);
            out.tasks_unread_lists.push(c.href.clone());
        }
    }

    /// It couldn't be read: its tasks stay, and it's read again next time.
    pub fn unread(&mut self, c: &Item, info: &CalendarInfo, out: &mut DavSync) {
        if takes(c, "VTODO") {
            self.list(c, info, "", false);
            out.tasks_unread_lists.push(c.href.clone());
        }
    }

    /// Its tasks as they are now. Whether all it names was read.
    pub fn read(&mut self, c: &Item, info: &CalendarInfo, changed: &Changed, local: Zone, out: &mut DavSync) -> bool {
        if !takes(c, "VTODO") {
            return true;
        }
        let pim = self.pim;
        let mut whole = changed.itself && changed.untagged.is_empty();
        let kept: HashSet<&str> = changed.kept.iter().map(String::as_str).collect();
        let untagged: HashSet<&str> = changed.untagged.iter().map(String::as_str).collect();
        let asked: HashSet<&str> = changed.asked.iter().map(String::as_str).collect();
        let read: HashMap<&str, (&str, &str)> = changed.read.iter().map(|(h, tag, data)| (h.as_str(), (tag.as_str(), data.as_str()))).collect();
        whole &= asked.iter().all(|h| read.contains_key(h));
        let mut found: Vec<StoredTask> = Vec::new();
        let mut settled: HashSet<&str> = HashSet::new();
        // Those kept here, or stored just now.
        let pushed: Vec<&StoredTask> = out.pushed_tasks.iter().filter(|t| t.list == c.href).collect();
        let before =
            pim.tasks.iter().filter(|t| !t.href.is_empty() && list_there(pim, t) == c.href && !pushed.iter().any(|p| p.task.uid == t.task.uid));
        for t in pushed.iter().copied().chain(before) {
            if !settled.insert(t.href.as_str()) {
                continue;
            }
            let mut stays = || {
                whole = false;
                true
            };
            let keep = match read.get(t.href.as_str()) {
                Some((etag, data)) => match ical::read_task(data, local) {
                    Some(r) => {
                        found.push(StoredTask { cut: r.cut, ..stored(&c.href, &t.href, etag, r.task) });
                        false
                    }
                    // Another kind of item under its address: the task is gone; what can't be read
                    // isn't.
                    None => ical::parse_in(data, local).events.is_empty() && stays(),
                },
                None if kept.contains(t.href.as_str()) => true,
                // Named, or perhaps: not given this time.
                None => {
                    (untagged.contains(t.href.as_str())
                        || asked.contains(t.href.as_str())
                        || !changed.itself
                        || pushed.iter().any(|p| p.href == t.href))
                        && stays()
                }
            };
            if keep {
                found.push(StoredTask { list: c.href.clone(), ..t.clone() });
            }
        }
        // The others: not one this computer is still to make or to move there, stored by a sync
        // whose answer was lost (the next one finds it there).
        let coming: HashSet<String> = pim
            .tasks
            .iter()
            .filter(|t| t.list == c.href && (t.href.is_empty() || pim.task_moves.contains_key(&t.href)))
            .filter(|t| !pushed.iter().any(|p| p.task.uid == t.task.uid))
            .map(|t| place_in(&c.href, &t.task))
            .collect();
        let room = TASKS_MAX.saturating_sub(self.tasks.len());
        let mut over = found.len() > room;
        for (href, etag, data) in &changed.read {
            if settled.contains(href.as_str()) || coming.contains(href) {
                continue;
            }
            let Some(r) = ical::read_task(data, local) else { continue };
            if found.len() >= room {
                over = true;
                break;
            }
            found.push(StoredTask { cut: r.cut, ..stored(&c.href, href, etag, r.task) });
        }
        if over {
            log::warn!("tasks: more than {TASKS_MAX} in the account's lists; the others are left on the server");
        }
        let state = if whole { info.ctag.clone() } else { String::new() };
        self.list(c, info, &state, !found.is_empty());
        self.tasks.append(&mut found);
        whole
    }

    /// The lists and tasks read, for the engine to take. A list kept here the home no longer names
    /// is gone only when the server says so of it: else its tasks stay.
    pub fn finish(mut self, out: &mut DavSync) -> Result<()> {
        for l in self.pim.task_lists.iter().filter(|l| is_dav_task_list(&l.id) && !self.named.contains(&l.id)) {
            let gone = match self.dav.propfind_or(&l.id, "0", "<d:resourcetype/><c:supported-calendar-component-set/>") {
                Ok(Ok((found, _))) => found.iter().any(|i| i.kinds.iter().any(|k| k == "calendar") && !takes(i, "VTODO")),
                Ok(Err(status)) => matches!(status, 403 | 404 | 410),
                Err(e @ (NetError::Auth(_) | NetError::Untrusted { .. })) => return Err(e),
                // Nothing said of it.
                Err(_) => false,
            };
            if !gone {
                out.tasks_unread_lists.push(l.id.clone());
                self.lists.push(TaskListInfo { state: String::new(), ..l.clone() });
            }
        }
        out.task_lists = Some(self.lists);
        out.tasks = Some(self.tasks);
        Ok(())
    }
}

fn stored(list: &str, href: &str, etag: &str, task: quatrelle_model::pim::Task) -> StoredTask {
    StoredTask { href: href.to_string(), list: list.to_string(), etag: etag.to_string(), task, ..Default::default() }
}
