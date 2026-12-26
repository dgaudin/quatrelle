// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Task lists made, renamed and deleted (the Folder tab of Tasks). An account whose server
//! keeps no tasks (IMAP, a CalDAV server without task lists, a Microsoft 365 account whose To Do
//! wasn't allowed yet: their tasks stay on this computer) changes its lists here at once.
//! On-premises Exchange (EWS), Microsoft To Do and a CalDAV server change them here at once and
//! keep the change in [`Pim::task_list_changes`] for the next sync to do the same there (a folder of tasks under
//! its Tasks, or a Microsoft To Do list), which reads the lists again after: a new one shows then,
//! as a new address book does. The account's own list (its Tasks folder), the online archive's and a shared mailbox's
//! are never renamed or deleted from here.

use quatrelle_model::pim::{
    LOCAL_TASK_LIST, MAX_TASK_LIST_CHANGES, MAX_TASK_LISTS, TASK_LIST_NAME_CHARS, TaskListChange, TaskListInfo, is_dav_task_list, is_local_task_list,
    plain_name,
};

use super::*;

/// Where an account keeps its task lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskListServer {
    /// On this computer alone (an account whose server keeps no tasks).
    Here,
    /// On its CalDAV server, once its lists were looked for: collections of tasks. The account's
    /// own list, and those made here before, stay on this computer all the same.
    Dav,
    /// On-premises Exchange (EWS): folders of tasks under its Tasks.
    Exchange,
    /// Microsoft To Do, through Microsoft Graph: To Do's lists, once its To Do was read — the
    /// signal is `Pim::todo_read`, not how many lists were read, as an account whose To Do keeps
    /// only its default list syncs its tasks all the same (the sign-in allowed
    /// `Tasks.ReadWrite`); before, its tasks stay on this computer.
    Graph,
}

/// Why a task list can't be made, renamed or deleted here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskListRefusal {
    NoAccount,
    /// The To-Do List: every list's tasks and the flagged mail, not a list of its own.
    ToDo,
    /// The account's own (its Tasks folder, where new tasks go).
    Main,
    /// The online archive's, read on the server.
    Archive,
    /// A shared mailbox's.
    Shared,
    /// Someone else's Tasks, opened by their address.
    Colleague,
    /// A calendar that takes tasks too: its appointments would go with it.
    WithCalendar,
    /// Its server lets it be read alone.
    ReadOnly,
    /// Not one of the account's.
    Unknown,
    /// Too many changes waiting for a sync.
    Waiting,
    /// As many lists as an account keeps.
    Full,
}

impl TaskListRefusal {
    pub fn reason(self) -> &'static str {
        match self {
            TaskListRefusal::NoAccount => "add an account first",
            TaskListRefusal::ToDo => "the To-Do List gathers every list's tasks: it isn't a list of its own",
            TaskListRefusal::Main => "the account's own task list stays as it is",
            TaskListRefusal::Archive => "the online archive's tasks are read on the server, never changed here",
            TaskListRefusal::Shared => "a shared mailbox's tasks aren't changed from here",
            TaskListRefusal::Colleague => "someone else's tasks are read here, never changed",
            TaskListRefusal::WithCalendar => "these tasks are kept in one of the account's calendars: it's changed as a calendar",
            TaskListRefusal::ReadOnly => LIST_READ_ONLY,
            TaskListRefusal::Unknown => "no such task list",
            TaskListRefusal::Waiting => "too many changes to task lists are waiting: try again after the next sync",
            TaskListRefusal::Full => "this account has as many task lists as Quatrelle keeps",
        }
    }
}

/// A task list's name as typed: on one line, without control characters, at most
/// [`TASK_LIST_NAME_CHARS`] characters.
fn typed_name(name: &str) -> Result<String, CmdError> {
    let out = plain_name(name);
    if out.is_empty() {
        return Err(CmdError::Params("a task list needs a name".into()));
    }
    if out.chars().count() > TASK_LIST_NAME_CHARS {
        return Err(CmdError::Params(format!("a task list's name is at most {TASK_LIST_NAME_CHARS} characters")));
    }
    Ok(out)
}

impl Session {
    /// The My Tasks lists to work out again: their memo goes by the mail stamp, which a command
    /// moves before it runs, not after it changed them.
    pub(super) fn task_lists_changed(&mut self) {
        self.mail_stamp = self.mail_stamp.wrapping_add(1);
    }

    /// Where `account` keeps its task lists (`None`: no such account): on its server where it
    /// keeps the tasks, else here.
    pub fn task_list_server(&self, account: &str) -> Option<TaskListServer> {
        let a = self.account(account)?;
        if !a.is_local() && a.config.ews.is_some() {
            return Some(TaskListServer::Exchange);
        }
        // A Microsoft 365 account's lists are on Microsoft To Do once its To Do was read —
        // even when it keeps only its default list, whose tasks then sync (the sign-in allowed
        // `Tasks.ReadWrite`); until then its tasks stay on this computer.
        if a.config.graph.is_some() {
            let read = self.pim.get(account).is_some_and(|p| p.todo_read);
            return Some(if read { TaskListServer::Graph } else { TaskListServer::Here });
        }
        // A CalDAV server whose collections were read for tasks.
        let dav = self.pim.get(account).is_some_and(|p| p.tasks_read_as != 0 && p.caldav_home.as_deref().is_some_and(is_dav_task_list));
        Some(if dav { TaskListServer::Dav } else { TaskListServer::Here })
    }

    /// Whether a task list can be made in `account`. Decided here alone: the ribbon greys what
    /// this refuses, with its reason.
    pub fn task_list_create_refused(&self, account: &str) -> Result<TaskListServer, TaskListRefusal> {
        let server = self.task_list_server(account).ok_or(TaskListRefusal::NoAccount)?;
        let p = self.pim.get(account);
        let waiting = p.map_or(0, |p| p.task_list_changes.len());
        if server != TaskListServer::Here && waiting >= MAX_TASK_LIST_CHANGES {
            return Err(TaskListRefusal::Waiting);
        }
        let made = p.map_or(0, |p| p.task_lists.len() + p.task_list_changes.iter().filter(|c| matches!(c, TaskListChange::Create { .. })).count());
        if made >= MAX_TASK_LISTS {
            return Err(TaskListRefusal::Full);
        }
        Ok(server)
    }

    /// Whether the My Tasks list `id` (a [`Self::task_lists`] id) can be renamed or deleted: its
    /// account, its id in the account, and where it's kept.
    pub fn task_list_change(&self, id: &str) -> Result<(String, String, TaskListServer), TaskListRefusal> {
        let list = self.task_list(id).ok_or(TaskListRefusal::Unknown)?;
        if list.id == "todo" {
            return Err(TaskListRefusal::ToDo);
        }
        if list.archive {
            return Err(TaskListRefusal::Archive);
        }
        if list.mailbox.is_some() {
            return Err(TaskListRefusal::Shared);
        }
        if list.colleague.is_some() {
            return Err(TaskListRefusal::Colleague);
        }
        let account = list.account.ok_or(TaskListRefusal::Unknown)?;
        let own = list.list.ok_or(TaskListRefusal::Main)?;
        // A list the account doesn't own (shared with it on Microsoft To Do): read here, never
        // renamed or deleted from here.
        if self.pim.get(&account).is_some_and(|p| p.task_lists.iter().any(|l| l.id == own && l.foreign)) {
            return Err(TaskListRefusal::Colleague);
        }
        let info = self.pim.get(&account).and_then(|p| p.task_lists.iter().find(|l| l.id == own));
        if info.is_some_and(|l| l.shared_kind) {
            return Err(TaskListRefusal::WithCalendar);
        }
        if info.is_some_and(|l| l.read_only) {
            return Err(TaskListRefusal::ReadOnly);
        }
        let server = self.task_list_server(&account).ok_or(TaskListRefusal::NoAccount)?;
        let waiting = self.pim.get(&account).map_or(0, |p| p.task_list_changes.len());
        // A list of another kind than the account's (one kept here) is changed here, as it lives
        // here.
        let server = if is_local_task_list(&own) { TaskListServer::Here } else { server };
        if server != TaskListServer::Here && waiting >= MAX_TASK_LIST_CHANGES {
            return Err(TaskListRefusal::Waiting);
        }
        Ok((account, own, server))
    }

    /// Make a task list called `name` in `account`: here at once when the account keeps its
    /// tasks here, else on its server at the next sync, which brings it in.
    pub fn create_task_list(&mut self, account: &str, name: &str) -> CmdResult {
        let server = self.task_list_create_refused(account).map_err(|r| CmdError::Disabled(r.reason().into()))?;
        let name = typed_name(name)?;
        let p = self.pim_mut(account);
        let taken = p.task_lists.iter().any(|l| l.name.eq_ignore_ascii_case(&name))
            || p.task_list_changes.iter().any(|c| matches!(c, TaskListChange::Create { name: n } if n.eq_ignore_ascii_case(&name)));
        if taken {
            return Err(CmdError::Params(format!("there's a task list called {name} already")));
        }
        if server == TaskListServer::Here {
            let own = format!("{LOCAL_TASK_LIST}{}", self.new_uid());
            let p = self.pim_mut(account);
            p.task_lists.push(TaskListInfo { id: own.clone(), name: name.clone(), ..Default::default() });
            self.task_lists_changed();
            self.after_pim_change(account, false);
            return Ok(serde_json::json!({"account": account, "list": todo::list_id(account, &own), "name": name}));
        }
        p.task_list_changes.push(TaskListChange::Create { name: name.clone() });
        self.after_pim_change(account, true);
        Ok(serde_json::json!({"account": account, "name": name, "waiting": true}))
    }

    /// Rename one of the account's other task lists: here at once, on its server at the next sync.
    pub fn rename_task_list(&mut self, id: &str, name: &str) -> CmdResult {
        let (account, own, server) = self.task_list_change(id).map_err(|r| CmdError::Disabled(r.reason().into()))?;
        let name = typed_name(name)?;
        let p = self.pim_mut(&account);
        if p.task_lists.iter().any(|l| l.id != own && l.name.eq_ignore_ascii_case(&name)) {
            return Err(CmdError::Params(format!("there's a task list called {name} already")));
        }
        let was = p.task_lists.iter().find(|l| l.id == own).map(|l| l.name.clone()).unwrap_or_default();
        if was == name {
            return Ok(serde_json::json!({"account": account, "list": id, "name": name}));
        }
        if let Some(l) = p.task_lists.iter_mut().find(|l| l.id == own) {
            l.name.clone_from(&name);
        }
        self.task_lists_changed();
        let remote = server != TaskListServer::Here;
        let p = self.pim_mut(&account);
        if remote {
            // The last name given is the one sent.
            p.task_list_changes.retain(|c| !matches!(c, TaskListChange::Rename { list, .. } if *list == own));
            p.task_list_changes.push(TaskListChange::Rename { list: own, name: name.clone() });
        }
        self.after_pim_change(&account, remote);
        Ok(serde_json::json!({"account": account, "list": id, "name": name}))
    }

    /// Delete one of the account's other task lists with its tasks: here at once (what this
    /// computer keeps of them goes too), on its server at the next sync (Exchange: into Deleted
    /// Items, the tasks with it). The interface always asks first.
    pub fn delete_task_list(&mut self, id: &str) -> CmdResult {
        let (account, own, server) = self.task_list_change(id).map_err(|r| CmdError::Disabled(r.reason().into()))?;
        let p = self.pim_mut(&account);
        let gone = p.tasks.iter().filter(|t| t.list == own).count();
        p.task_lists.retain(|l| l.id != own);
        // The server deletes them with it: none goes on its own — but those moved here into it,
        // whose item is still where they were, go there.
        for t in p.tasks.iter().filter(|t| t.list == own) {
            if let Some(there) = p.task_moves.remove(&t.href) {
                p.deleted.push(Tombstone { href: t.href.clone(), etag: t.etag.clone(), calendar: there, ..Default::default() });
            }
        }
        p.tasks.retain(|t| t.list != own);
        let remote = server != TaskListServer::Here;
        if remote {
            p.task_list_changes.retain(|c| c.list() != Some(own.as_str()));
            p.task_list_changes.push(TaskListChange::Delete { list: own });
        }
        self.prefs.task_views.remove(id);
        self.prefs.task_arranges.remove(id);
        self.prefs.task_reversed.remove(id);
        self.prefs.views.forget_list(id);
        self.task_lists_changed();
        self.after_pim_change(&account, remote);
        Ok(serde_json::json!({"account": account, "list": id, "tasks": gone}))
    }
}

/// After a sync: the changes to lists it did (or that its server refused for good) no longer
/// waiting; the lists it read taken as their server has them (those kept here staying), less
/// those deleted here still waiting to go, with the names given here still waiting. A task
/// made here in a list no longer kept goes to the account's own list (nothing typed here is
/// lost); one the server had goes with its list, as the server deleted it.
pub(super) fn after_sync(p: &mut Pim, sync: &DavSync) {
    // A Microsoft To Do account's To Do was read (the lists, or the tasks — an account whose To Do
    // keeps only its default list reads tasks and no other list, and syncs all the same): from
    // now on its tasks go to To Do. On that first read, the tasks kept here and never sent go
    // once (they were waiting for the account's To Do to be allowed).
    if p.caldav_home.as_deref() == Some("graph") && (sync.task_lists.is_some() || sync.tasks.is_some()) && !p.todo_read {
        p.todo_read = true;
        // The tasks kept here and never sent go once — but not those of a list kept on this
        // computer (`local:`), which isn't synced at all.
        for t in p.tasks.iter_mut().filter(|t| t.href.is_empty() && !is_local_task_list(&t.list)) {
            t.dirty = true;
        }
    }
    p.task_list_changes.retain(|c| !sync.task_list_changes_done.contains(c));
    if let Some(listed) = &sync.task_lists {
        let mut lists: Vec<TaskListInfo> = listed.iter().take(MAX_TASK_LISTS).cloned().collect();
        lists.extend(p.task_lists.iter().filter(|l| is_local_task_list(&l.id)).cloned());
        p.task_lists = lists;
    }
    let deleting: Vec<String> =
        p.task_list_changes.iter().filter_map(|c| if let TaskListChange::Delete { list } = c { Some(list.clone()) } else { None }).collect();
    p.task_lists.retain(|l| !deleting.contains(&l.id));
    p.tasks.retain(|t| !deleting.contains(&t.list));
    for c in &p.task_list_changes {
        if let TaskListChange::Rename { list, name } = c
            && let Some(l) = p.task_lists.iter_mut().find(|l| l.id == *list)
        {
            l.name.clone_from(name);
        }
    }
    let known: std::collections::HashSet<String> = p.task_lists.iter().map(|l| l.id.clone()).collect();
    for t in p.tasks.iter_mut().filter(|t| !t.list.is_empty() && !known.contains(&t.list)) {
        match p.task_moves.get(&t.href) {
            _ if t.href.is_empty() => t.list.clear(),
            // Moved here to a list gone since: back where the server has it.
            Some(there) => t.list.clone_from(there),
            None => {}
        }
    }
}
