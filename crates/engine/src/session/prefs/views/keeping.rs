// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A view keeps what's changed while it's shown, as Outlook's do: a command that changes what a
//! module's views set (the ribbon's arrangement, order, columns, conversations, preview, filter,
//! the calendar's arrangement and time scale, People's and a task list's view…) changes the view
//! shown, at once and for next time. What each module sets is marked before a command runs and
//! compared after ([`Session::keep_views`]): whatever the command, nothing is missed.
//!
//! What's picked on the ribbon among a module's ways to lay itself out (the Calendar's Day…
//! Schedule view, People's and a list's view) is the person's view's, changed. Without one of
//! theirs, it's Quatrelle's view of it that's shown: People's and a list's as it's kept, but for
//! what the command set besides, as Outlook's gallery of views shows each with its own settings;
//! the Calendar's with what's set staying as it is (the time scale), as the arrangements of
//! Outlook's calendar view share it. One of the person's views shown in several task lists is the
//! same view: changed in one, the others show it so too.

use super::*;
use quatrelle_model::pim::tasks::{TaskArrange, TaskView};

/// What of Mail's views a folder can have of its own.
const LIST_SETTINGS: [&str; 6] = ["arrange", "reverse", "hiddenColumns", "addedColumns", "columnOrder", "columnWidths"];

/// What each module's views set, as it was before a command ran ([`Session::view_marks`]).
pub(crate) struct ViewMarks {
    /// Mail's, the Calendar's and People's, whole ([`Session::whole_look`]).
    looks: Vec<(ViewModule, Look)>,
    tasks: TaskLooks,
}

/// Every task list's view, arrangement and order, as the preferences keep them.
struct TaskLooks {
    views: BTreeMap<String, TaskView>,
    arranges: BTreeMap<String, TaskArrange>,
    reversed: BTreeSet<String>,
}

impl TaskLooks {
    fn of(p: &Prefs) -> TaskLooks {
        TaskLooks { views: p.task_views.clone(), arranges: p.task_arranges.clone(), reversed: p.task_reversed.clone() }
    }

    /// List `list`'s, whole.
    fn look(&self, list: &str) -> Look {
        looks::task_look(
            self.views.get(list).copied().unwrap_or_default(),
            self.arranges.get(list).copied().unwrap_or_default(),
            self.reversed.contains(list),
        )
    }

    /// The lists whose look isn't the same in `other`.
    fn changed(&self, other: &TaskLooks) -> Vec<String> {
        let lists: BTreeSet<&String> = [&self.views, &other.views]
            .into_iter()
            .flat_map(|m| m.keys())
            .chain([&self.arranges, &other.arranges].into_iter().flat_map(|m| m.keys()))
            .chain(self.reversed.iter().chain(other.reversed.iter()))
            .collect();
        lists.into_iter().filter(|l| self.look(l) != other.look(l)).cloned().collect()
    }
}

impl Session {
    /// What the views set now, for [`Session::keep_views`] once a command has run.
    pub(crate) fn view_marks(&self) -> ViewMarks {
        let looks = [ViewModule::Mail, ViewModule::Calendar, ViewModule::People].into_iter().map(|m| (m, self.whole_look(m, ""))).collect();
        ViewMarks { looks, tasks: TaskLooks::of(&self.prefs) }
    }

    /// After a command: what it changed of a module's views (Tasks: of a list's) kept in the
    /// view shown there ([`Session::keep_view`]).
    pub(crate) fn keep_views(&mut self, before: ViewMarks) {
        for (m, look) in &before.looks {
            self.keep_view(*m, "", look);
        }
        let after = TaskLooks::of(&self.prefs);
        for list in before.tasks.changed(&after) {
            // A list deleted takes its settings with it: nothing to keep.
            if self.task_list(&list).is_some() {
                self.keep_view(ViewModule::Tasks, &list, &before.tasks.look(&list));
            }
        }
    }

    /// Module `m` (Tasks: list `list`) set `before` as a command began: what it set otherwise is
    /// kept in the view shown. Quatrelle's view of People's or a list's view picked on the
    /// ribbon is shown as it's kept, what the command set besides staying as it set it; the
    /// Calendar's arrangement picked takes what's set.
    fn keep_view(&mut self, m: ViewModule, list: &str, before: &Look) {
        let after = self.whole_look(m, list);
        if after == *before {
            return;
        }
        let now = self.current_view(m, list);
        let picked = m != ViewModule::Calendar && primary(m).is_some_and(|key| before.get(key) != after.get(key));
        if picked
            && matches!(now, ViewRef::Quatrelle(_))
            && let Some(mut look) = self.view_look(m, list, &now)
        {
            look.extend(after.iter().filter(|(k, v)| before.get(*k) != Some(*v)).map(|(k, v)| (k.clone(), v.clone())));
            // Only what isn't so already: the arrangement isn't set twice.
            look.retain(|k, v| normal(m, k, v).is_some_and(|n| after.get(k) != Some(&n)));
            if !look.is_empty() {
                self.set_look(m, list, &look);
            }
        }
        self.keep_look(m, list, &now, Some(before));
    }

    /// What module `m` shows now (Tasks: list `list`) kept as view `r`'s: Quatrelle's, as what
    /// differs from how it was made; the person's, over what it set (a setting this version
    /// doesn't know stays in it), and, after a command (`before` it), shown so in the other task
    /// lists that show it. Of the columns and the sort, one of the person's in Mail takes only
    /// what the command changed, and none at start: saved from a folder with its own, it isn't
    /// what the others show.
    fn keep_look(&mut self, m: ViewModule, list: &str, r: &ViewRef, before: Option<&Look>) {
        let mut now = self.shared_now(m, list);
        if m == ViewModule::Mail && matches!(r, ViewRef::Own(_)) {
            now.retain(|k, v| !LIST_SETTINGS.contains(&k.as_str()) || before.is_some_and(|b| b.get(k) != Some(v)));
        }
        match r {
            ViewRef::Quatrelle(code) => {
                let Some(made) = looks::quatrelle_look(m, code) else { return };
                let differs: Look = now
                    .into_iter()
                    .filter(|(k, v)| Some(k.as_str()) != primary(m) && made.get(k).and_then(|x| normal(m, k, x)).as_ref() != Some(v))
                    .collect();
                let scope = m.scope(list);
                self.prefs.views.set_changed(&scope, code, (!differs.is_empty()).then_some(differs));
            }
            ViewRef::Own(name) => {
                let others = if before.is_some() && m == ViewModule::Tasks { self.lists_showing(name, Some(list)) } else { Vec::new() };
                let Some(v) = self.prefs.views.own_view_mut(m, name) else { return };
                if now.iter().all(|(k, x)| v.settings.get(k) == Some(x)) {
                    return;
                }
                v.settings.extend(now);
                let settings = v.settings.clone();
                for other in others {
                    self.set_look(ViewModule::Tasks, &other, &settings);
                }
            }
        }
    }

    /// The task lists showing the person's view `name`, but `but`.
    pub(super) fn lists_showing(&self, name: &str, but: Option<&str>) -> Vec<String> {
        let view = ViewRef::Own(name.to_string());
        let listed: Vec<String> = self
            .prefs
            .views
            .current
            .iter()
            .filter_map(|(scope, r)| scope.strip_prefix("tasks:").filter(|_| r.is(&view)))
            .filter(|l| Some(*l) != but)
            .map(str::to_string)
            .collect();
        listed.into_iter().filter(|l| self.current_view(ViewModule::Tasks, l).is(&view)).collect()
    }

    /// Once the preferences are read (at start): Mail's filter, which they don't keep, as its
    /// view shown has it; then what each module shows, and each task list with settings of its
    /// own, kept in its view shown — a setting changed by a version without views is the view's
    /// from now on.
    pub fn restore_views(&mut self) {
        let mail = self.current_view(ViewModule::Mail, "");
        let filter = self
            .view_look(ViewModule::Mail, "", &mail)
            .and_then(|l| l.get("filter").and_then(Value::as_str).and_then(|t| ListFilter::EVERY.into_iter().find(|f| f.code() == t)));
        if let Some(f) = filter
            && f != self.filter
        {
            self.filter = f;
            self.filter_keep = None;
            self.refresh_list();
        }
        for m in [ViewModule::Mail, ViewModule::Calendar, ViewModule::People] {
            let r = self.current_view(m, "");
            self.keep_look(m, "", &r, None);
        }
        let p = &self.prefs;
        let lists: BTreeSet<String> = p.task_views.keys().chain(p.task_arranges.keys()).chain(p.task_reversed.iter()).cloned().collect();
        for list in lists {
            let r = self.current_view(ViewModule::Tasks, &list);
            self.keep_look(ViewModule::Tasks, &list, &r, None);
        }
    }
}
