// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The Tasks list's lines: its rows under headings as Arrange By puts them (when they're due,
//! their importance, each of their categories, the list or folder they're in, tasks apart from
//! flagged messages), the done ones last under Completed. Each heading says how many rows it
//! holds and is folded away or not, kept so by arrangement between runs.
//!
//! Categories, folder and list names come from the server: a row goes under so many of its
//! categories, a list has so many category headings, and a heading's text is cut short.

use std::collections::{BTreeMap, HashSet};

use quatrelle_model::pim::tasks::{DueGroup, TaskArrange, TaskView};

use super::*;

/// The most headings kept folded, each by its arrangement and key.
pub const TASK_FOLDS_MAX: usize = 500;
/// The most categories one row is listed under.
const ROW_CATEGORIES_MAX: usize = 20;
/// The most category headings a list has: a row whose categories are all past them goes under
/// Other categories.
pub const CATEGORY_HEADINGS_MAX: usize = 200;
/// The longest text a heading says, in characters.
const HEADING_CHARS: usize = 100;
/// The window's own words a heading says, besides when a task is due (translated where drawn).
pub const TASK_HEADINGS: [&str; 7] = ["High Importance", "Normal", "Low Importance", "Other categories", "No category", "Tasks", "Flagged messages"];

/// What a heading of the Tasks list says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskHeading {
    /// One of the window's own words, in English (translated where it's drawn): Overdue,
    /// Today, High Importance, No category, Completed…
    Fixed(&'static str),
    /// A category's name, as written.
    Category(String),
    /// A list's or a folder's name.
    Name(String),
}

/// A line of the Tasks list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskLine {
    /// A heading: what it says, the key it's folded by (`task.foldGroup`), how many rows are
    /// under it, and whether they're folded away (then none follows).
    Heading { heading: TaskHeading, key: String, count: usize, folded: bool },
    /// A row: its place among the rows the list was made from (a row in two categories is
    /// under both, twice), and how deep it is under the task it's a step of (0: under none).
    Row(usize, u8),
}

/// A group of the list, in the order they come: only one arrangement's at a time, and
/// Completed after them all.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Due(DueGroup),
    /// The higher first.
    Importance(std::cmp::Reverse<i8>),
    /// A category's name as compared (lower case), and as written.
    Category(String, String),
    OtherCategories,
    NoCategory,
    /// A list or a folder: as sorted (its account, then its name), its key, its name.
    Folder(String, String, String),
    Tasks,
    Mail,
    Completed,
}

/// A text from the server as a heading says it: no control characters, cut short.
fn heading_text(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(HEADING_CHARS).collect::<String>().trim().to_string()
}

impl Session {
    /// How a list is arranged as shown: the Prioritized view is by importance, whatever was
    /// picked.
    pub fn task_arrangement(&self, list: &str) -> TaskArrange {
        match self.task_view(list) {
            (TaskView::Prioritized, _) => TaskArrange::Importance,
            (_, arrange) => arrange,
        }
    }

    /// What a heading is kept as when folded: the arrangement and its key.
    fn task_fold_key(arrange: TaskArrange, key: &str) -> String {
        format!("{}\u{1}{key}", arrange.code())
    }

    /// The groups a row goes under as the list is arranged: Completed once done, else none by
    /// start date (the order says it), one, or one per category.
    fn todo_groups(&self, r: &TodoRef, arrange: TaskArrange, today: i64, headed: &mut HashSet<String>) -> Vec<Group> {
        if r.is_complete() {
            return vec![Group::Completed];
        }
        match arrange {
            TaskArrange::StartDate => Vec::new(),
            TaskArrange::DueDate => vec![Group::Due(r.group(today))],
            TaskArrange::Importance => vec![Group::Importance(std::cmp::Reverse(r.importance().signum()))],
            TaskArrange::Type => vec![if r.mail().is_some() { Group::Mail } else { Group::Tasks }],
            TaskArrange::Categories => {
                let all = match r {
                    TodoRef::Task(t) => &t.task.categories,
                    TodoRef::Mail(m) => &m.categories,
                };
                let mut out: Vec<Group> = Vec::new();
                let mut seen: HashSet<String> = HashSet::new();
                let mut past = false;
                for name in all.iter().map(|c| heading_text(c)).filter(|c| !c.is_empty()) {
                    let lower = name.to_lowercase();
                    if seen.len() >= ROW_CATEGORIES_MAX || !seen.insert(lower.clone()) {
                        continue;
                    }
                    // A list has so many category headings; one past them isn't made.
                    if !headed.contains(&lower) {
                        if headed.len() >= CATEGORY_HEADINGS_MAX {
                            past = true;
                            continue;
                        }
                        headed.insert(lower.clone());
                    }
                    out.push(Group::Category(lower, name));
                }
                if out.is_empty() {
                    out.push(if past { Group::OtherCategories } else { Group::NoCategory });
                }
                out
            }
            TaskArrange::Folder => {
                let (account, id, name) = match r {
                    TodoRef::Task(t) => (t.account.as_str(), format!("task:{}|{}", t.account, t.list), self.task_folder_name(t)),
                    TodoRef::Mail(m) => (m.account.as_str(), format!("mail:{}|{}", m.account, m.key.folder), m.key.folder.clone()),
                };
                let name = heading_text(&name);
                vec![Group::Folder(format!("{account}/{name}").to_lowercase(), id, name)]
            }
        }
    }

    /// A group's heading, and the key it's folded by.
    fn todo_heading(g: &Group) -> (TaskHeading, String) {
        let fixed = |w: &'static str| (TaskHeading::Fixed(w), w.to_ascii_lowercase());
        match g {
            Group::Due(d) => fixed(d.label()),
            Group::Importance(std::cmp::Reverse(i)) => match *i {
                1.. => (TaskHeading::Fixed("High Importance"), "high".into()),
                ..0 => (TaskHeading::Fixed("Low Importance"), "low".into()),
                0 => (TaskHeading::Fixed("Normal"), "normal".into()),
            },
            Group::Category(lower, name) => (TaskHeading::Category(name.clone()), format!("category:{lower}")),
            Group::OtherCategories => fixed("Other categories"),
            Group::NoCategory => fixed("No category"),
            Group::Folder(_, id, name) => (TaskHeading::Name(name.clone()), format!("folder:{id}")),
            Group::Tasks => (TaskHeading::Fixed("Tasks"), "tasks".into()),
            Group::Mail => (TaskHeading::Fixed("Flagged messages"), "mail".into()),
            Group::Completed => fixed("Completed"),
        }
    }

    /// The lines of `list` shown with `rows` (as [`Session::todo_view`] gives them): under
    /// headings in every arrangement but by start date, the done ones last under Completed, the
    /// rows of a folded heading left out; each row in the order it came. Shown the other way
    /// round (Reverse Sort), the headings are too, Completed staying last.
    pub fn task_lines(&self, list: &str, rows: &[TodoRef]) -> Vec<TaskLine> {
        let arrange = self.task_arrangement(list);
        let today = quatrelle_model::dates::today(&self.clock);
        let mut headed: HashSet<String> = HashSet::new();
        let mut groups: BTreeMap<Group, Vec<(usize, u8)>> = BTreeMap::new();
        let mut plain: Vec<(usize, u8)> = Vec::new();
        // A task's steps go where it goes, under it.
        let nested = steps::Nested::new(rows);
        for (i, r) in rows.iter().enumerate().filter(|(i, _)| nested.top.get(*i).copied().unwrap_or(true)) {
            let gs = self.todo_groups(r, arrange, today, &mut headed);
            if gs.is_empty() {
                plain.extend(nested.with_steps(i));
            }
            for g in gs {
                groups.entry(g).or_default().extend(nested.with_steps(i));
            }
        }
        let mut out: Vec<TaskLine> = plain.into_iter().map(|(i, depth)| TaskLine::Row(i, depth)).collect();
        let completed = groups.remove(&Group::Completed);
        let mut ordered: Vec<(Group, Vec<(usize, u8)>)> = groups.into_iter().collect();
        if self.task_reversed(list) {
            ordered.reverse();
        }
        ordered.extend(completed.map(|c| (Group::Completed, c)));
        for (g, members) in ordered {
            let (heading, key) = Self::todo_heading(&g);
            let folded = self.prefs.task_folded.contains(&Self::task_fold_key(arrange, &key));
            out.push(TaskLine::Heading { heading, key, count: members.len(), folded });
            if !folded {
                out.extend(members.into_iter().map(|(i, depth)| TaskLine::Row(i, depth)));
            }
        }
        out
    }

    /// The headings `list` can show (its done tasks too), by key.
    fn task_heading_keys(&self, list: &str) -> Vec<String> {
        let (view, arrange) = self.task_view(list);
        let rows = self.todo_view(list, "", true, view, arrange);
        self.task_lines(list, &rows)
            .into_iter()
            .filter_map(|l| match l {
                TaskLine::Heading { key, .. } => Some(key),
                TaskLine::Row(..) => None,
            })
            .collect()
    }

    /// Fold a heading of `list` away (`folded`), or show its rows again; the other way when not
    /// said. Kept for the arrangement it's under, every list arranged so sharing it.
    pub fn fold_task_group(&mut self, list: &str, key: &str, folded: Option<bool>) -> CmdResult {
        if self.task_list(list).is_none() {
            return Err(CmdError::Params(format!("no task list `{list}`")));
        }
        let arrange = self.task_arrangement(list);
        let kept = Self::task_fold_key(arrange, key);
        let was = self.prefs.task_folded.contains(&kept);
        // One folded away is one to show again, whatever's listed now.
        if !was && !self.task_heading_keys(list).iter().any(|k| k == key) {
            return Err(CmdError::Params(format!("no group `{key}` in that list as it's arranged")));
        }
        let fold = folded.unwrap_or(!was);
        if fold && !was && self.prefs.task_folded.len() >= TASK_FOLDS_MAX {
            return Err(CmdError::Disabled("too many groups are folded: expand some first".into()));
        }
        if fold {
            self.prefs.task_folded.insert(kept);
        } else {
            self.prefs.task_folded.remove(&kept);
        }
        Ok(serde_json::json!({"list": list, "group": key, "folded": fold}))
    }

    /// Fold every heading of `list` away (Collapse every group), or show them all.
    pub fn fold_task_groups(&mut self, list: &str, folded: bool) -> CmdResult {
        if self.task_list(list).is_none() {
            return Err(CmdError::Params(format!("no task list `{list}`")));
        }
        let arrange = self.task_arrangement(list);
        let keys = self.task_heading_keys(list);
        let n = keys.len();
        if folded {
            for k in keys {
                if self.prefs.task_folded.len() >= TASK_FOLDS_MAX {
                    break;
                }
                self.prefs.task_folded.insert(Self::task_fold_key(arrange, &k));
            }
        } else {
            // Those of this arrangement, listed now or not.
            let prefix = Self::task_fold_key(arrange, "");
            self.prefs.task_folded.retain(|k| !k.starts_with(&prefix));
        }
        Ok(serde_json::json!({"list": list, "groups": n, "folded": folded}))
    }
}
