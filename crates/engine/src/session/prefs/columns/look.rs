// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The columns, their widths and the sort of the list shown. Every folder shares them, until the
//! person gives a folder its own ([`Session::set_own_list`]): what's changed there then stays
//! there, and what's changed elsewhere doesn't reach it. A folder's can be given to every folder,
//! or to those within it. A saved view keeps the shared ones; one chosen in a folder that has its
//! own sets that folder's too, as it's what the list shown takes.

use super::*;

/// The most folders whose list has columns of its own.
pub const FOLDER_LISTS_MAX: usize = 500;
/// The longest place kept, in bytes: an account and a folder's path.
const PLACE_MAX: usize = 4096;

/// A list's columns and how it's sorted.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListLook {
    /// Those of [`LIST_COLUMNS`] left out, and those of [`ADDED_COLUMNS`] shown.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub hidden: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub added: BTreeSet<String>,
    /// The order they were moved to; empty while they stand in Quatrelle's own.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub widths: BTreeMap<String, u16>,
    pub arrange: Arrange,
    pub reverse: bool,
}

impl ListLook {
    /// As the settings file has it, field by field.
    fn read(v: &Value) -> ListLook {
        let of = |k: &str| v.get(k).unwrap_or(&Value::Null);
        ListLook {
            hidden: read_names(of("hidden"), &LIST_COLUMNS),
            added: read_names(of("added"), &ADDED_COLUMNS),
            order: read_order(of("order")),
            widths: read_widths(of("widths")),
            arrange: of("arrange").as_str().and_then(Arrange::from_code).unwrap_or_default(),
            reverse: of("reverse").as_bool().unwrap_or(false),
        }
    }

    /// Every column in the order they stand, shown or not.
    pub fn columns(&self) -> Vec<&'static str> {
        ordered_columns(&self.order)
    }

    /// Whether column `name` is shown (the checkboxes aside, which the preferences alone say).
    pub fn shows(&self, name: &str) -> bool {
        if ADDED_COLUMNS.contains(&name) { self.added.contains(name) } else { !self.hidden.contains(name) }
    }

    /// Show column `name`, or leave it out; the subject stays.
    pub fn show(&mut self, name: &str, on: bool) {
        let (set, put) = if ADDED_COLUMNS.contains(&name) {
            (&mut self.added, on)
        } else if LIST_COLUMNS.contains(&name) {
            (&mut self.hidden, !on)
        } else {
            return;
        };
        if put {
            set.insert(name.to_string());
        } else {
            set.remove(name);
        }
    }

    /// The columns put in `order`, the others after their neighbours.
    pub fn set_order<S: AsRef<str>>(&mut self, order: &[S]) {
        self.order = kept_order(order);
    }

    /// Column `name` as wide as `width`, or as the table sets it.
    pub fn set_width(&mut self, name: &str, width: Option<f64>) {
        match width.and_then(|w| column_width(name, w)) {
            Some(w) => {
                self.widths.insert(name.to_string(), w);
            }
            None => {
                self.widths.remove(name);
            }
        }
    }
}

/// The folders' own as saved: [`FOLDER_LISTS_MAX`] at most, each read field by field.
pub(super) fn read_folder_lists(v: &Value) -> BTreeMap<String, ListLook> {
    let items = v.as_object().into_iter().flatten();
    items
        .filter(|(k, v)| (k.starts_with("folder:") || k.starts_with("all:") || *k == "outbox") && k.len() <= PLACE_MAX && v.is_object())
        .take(FOLDER_LISTS_MAX)
        .map(|(k, v)| (k.clone(), ListLook::read(v)))
        .collect()
}

/// The place of a folder's list.
fn folder_place(account: &str, folder: &str) -> String {
    format!("folder:{account}/{folder}")
}

impl Prefs {
    /// The columns and the sort every folder shares.
    pub(crate) fn shared_look(&self) -> ListLook {
        ListLook {
            hidden: self.hidden_columns.clone(),
            added: self.added_columns.clone(),
            order: self.column_order.clone(),
            widths: self.column_widths.clone(),
            arrange: self.arrange,
            reverse: self.reverse_sort,
        }
    }

    pub(crate) fn set_shared_look(&mut self, look: ListLook) {
        let ListLook { hidden, added, order, widths, arrange, reverse } = look;
        (self.hidden_columns, self.added_columns, self.column_order, self.column_widths) = (hidden, added, order, widths);
        (self.arrange, self.reverse_sort) = (arrange, reverse);
    }

    /// The widths an earlier version kept beside the preferences (`listColumns`), when these have
    /// none said: carried over once.
    pub fn carry_over_widths(&mut self, saved: &Value) {
        let mut widths = read_widths(saved);
        if let Some(from) = saved.get("who").and_then(Value::as_f64).and_then(|w| column_width("from", w)) {
            widths.insert("from".into(), from);
        }
        if self.column_widths.is_empty() {
            self.column_widths = widths;
        }
    }

    /// The widths as an earlier version reads them.
    pub fn earlier_widths(&self) -> Value {
        let w = |c: &str| self.column_widths.get(c);
        serde_json::json!({"who": w("from"), "received": w("received"), "size": w("size"), "categories": w("categories")})
    }
}

impl Session {
    /// `view` shown: where its list keeps columns of its own is worked out here, once, and the
    /// headings collapsed are another arrangement's no more when it has another.
    pub fn set_view(&mut self, view: View) {
        let was = self.arrange();
        self.view = view;
        self.list_place = self.place_of_view();
        if self.arrange() != was {
            self.folded = Default::default();
        }
    }

    /// Where the list shown keeps columns of its own, when it does.
    pub(crate) fn place_of_view(&self) -> Option<String> {
        match &self.view {
            View::Folder { account, folder } => Some(folder_place(account, folder)),
            View::Unified { role } => serde_json::to_value(role).ok()?.as_str().map(|r| format!("all:{r}")),
            View::Outbox => Some("outbox".into()),
            View::Empty => None,
        }
    }

    fn own_look(&self) -> Option<&ListLook> {
        if self.prefs.folder_lists.is_empty() {
            return None;
        }
        self.prefs.folder_lists.get(self.list_place.as_deref()?)
    }

    /// The columns and the sort of the list shown: the folder's own, else those every folder shares.
    pub fn list_look(&self) -> ListLook {
        self.own_look().cloned().unwrap_or_else(|| self.prefs.shared_look())
    }

    /// Whether the folder shown has columns and a sort of its own.
    pub fn has_own_list(&self) -> bool {
        self.own_look().is_some()
    }

    /// What the list shown is arranged by.
    pub fn arrange(&self) -> Arrange {
        self.own_look().map_or(self.prefs.arrange, |l| l.arrange)
    }

    /// Whether it's turned the other way round.
    pub fn reverse_sort(&self) -> bool {
        self.own_look().map_or(self.prefs.reverse_sort, |l| l.reverse)
    }

    /// Change the columns or the sort of the list shown: the folder's own when it has some, else
    /// those every folder shares.
    pub(crate) fn change_list_look<R>(&mut self, f: impl FnOnce(&mut ListLook) -> R) -> R {
        if let Some(own) = self.list_place.as_ref().and_then(|p| self.prefs.folder_lists.get_mut(p)) {
            return f(own);
        }
        let mut shared = self.prefs.shared_look();
        let r = f(&mut shared);
        self.prefs.set_shared_look(shared);
        r
    }

    /// `look` for the list shown and for every folder that shares: a saved view's.
    pub(in crate::session) fn set_look_of_view(&mut self, look: ListLook) {
        if let Some(own) = self.list_place.as_ref().and_then(|p| self.prefs.folder_lists.get_mut(p)) {
            own.clone_from(&look);
        }
        self.prefs.set_shared_look(look);
    }

    /// Give the folder shown columns and a sort of its own (`on`), those it shows now to begin
    /// with, or have it share the others' again; whether it has its own then.
    pub(crate) fn set_own_list(&mut self, on: bool) -> Result<bool, CmdError> {
        let place = self.list_place.clone().ok_or_else(|| CmdError::Disabled("open a folder first".into()))?;
        if on == self.prefs.folder_lists.contains_key(&place) {
            return Ok(on);
        }
        if on {
            if self.prefs.folder_lists.len() >= FOLDER_LISTS_MAX || place.len() > PLACE_MAX {
                return Err(CmdError::Failed(format!("at most {FOLDER_LISTS_MAX} folders keep columns of their own")));
            }
            self.prefs.folder_lists.insert(place, self.prefs.shared_look());
        } else {
            self.prefs.folder_lists.remove(&place);
            self.folded = Default::default();
            self.refresh_list();
        }
        Ok(on)
    }

    /// The columns and the sort of the list shown given to every folder, or (`within`) to those
    /// within the one shown; how many folders had others of their own.
    pub(crate) fn give_list_look(&mut self, within: bool) -> Result<usize, CmdError> {
        let look = self.list_look();
        if !within {
            let others = self.prefs.folder_lists.values().filter(|l| **l != look).count();
            self.prefs.folder_lists.clear();
            self.prefs.set_shared_look(look);
            return Ok(others);
        }
        let View::Folder { account, folder } = &self.view else { return Err(CmdError::Disabled("open a folder first".into())) };
        let delimiter = self.folder(account, folder).and_then(|f| f.delimiter);
        let places: Vec<String> = self
            .account(account)
            .into_iter()
            .flat_map(|a| &a.folders)
            .filter(|f| f.path != *folder && quatrelle_model::is_within(&f.path, folder, delimiter))
            .map(|f| folder_place(account, &f.path))
            .collect();
        let new = places.iter().filter(|p| !self.prefs.folder_lists.contains_key(*p)).count();
        if self.prefs.folder_lists.len().saturating_add(new) > FOLDER_LISTS_MAX {
            return Err(CmdError::Failed(format!("at most {FOLDER_LISTS_MAX} folders keep columns of their own")));
        }
        // Without its own, the folder shown shares: those within it do too.
        let own = self.has_own_list();
        let mut changed = 0usize;
        for place in places {
            let was = if own { self.prefs.folder_lists.insert(place, look.clone()) } else { self.prefs.folder_lists.remove(&place) };
            changed += usize::from(was.is_some_and(|w| w != look));
        }
        Ok(changed)
    }

    /// A folder renamed or moved here keeps its columns.
    pub(crate) fn lists_follow_folder(&mut self, account: &str, from: &str, to: &str, delimiter: Option<char>) {
        let top = folder_place(account, "");
        let moved: Vec<(String, String)> = self
            .prefs
            .folder_lists
            .keys()
            .filter_map(|k| Some((k.clone(), folder_place(account, &quatrelle_model::rebase_path(k.strip_prefix(&top)?, from, to, delimiter)?))))
            .collect();
        for (was, now) in moved {
            if let Some(l) = self.prefs.folder_lists.remove(&was) {
                self.prefs.folder_lists.insert(now, l);
            }
        }
    }

    /// `account`'s folders as its server lists them: the columns kept for one no longer there (renamed
    /// or deleted elsewhere) go, so another of its name doesn't take them. Those read from the
    /// server when they're opened needn't be listed. Nothing goes while a change to the folders waits to be sent: one
    /// renamed here isn't listed yet under its new name.
    pub(crate) fn lists_keep_listed(&mut self, account: &str) {
        let top = folder_place(account, "");
        let Some(a) = self.account(account).filter(|a| !a.folders.is_empty()) else { return };
        if !self.prefs.folder_lists.keys().any(|k| k.starts_with(&top)) {
            return;
        }
        let waits = |store: &Store| !store.load_ops(account).is_ok_and(|ops| !ops.iter().any(Op::is_folder_op));
        if self.store.as_ref().is_some_and(waits) {
            return;
        }
        let listed: std::collections::HashSet<&str> = a.folders.iter().map(|f| f.path.as_str()).collect();
        let gone = |k: &&String| k.strip_prefix(&top).is_some_and(|f| !listed.contains(f) && !self.read_on_server(account, f));
        let gone: Vec<String> = self.prefs.folder_lists.keys().filter(gone).cloned().collect();
        for place in gone {
            self.prefs.folder_lists.remove(&place);
        }
    }

    /// Folder `folder` of `account` gone, with those within it, or (`None`) the whole account:
    /// their columns go too.
    pub(crate) fn lists_forget(&mut self, account: &str, folder: Option<&str>, delimiter: Option<char>) {
        let top = folder_place(account, "");
        self.prefs.folder_lists.retain(|k, _| match (k.strip_prefix(&top), folder) {
            (Some(path), Some(gone)) => !quatrelle_model::is_within(path, gone, delimiter),
            (Some(_), None) => false,
            (None, _) => true,
        });
    }
}
