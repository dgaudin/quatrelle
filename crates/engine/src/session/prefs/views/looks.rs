// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a view keeps, module by module: the settings each View tab already sets, by the names
//! the commands show them — in Mail the arrangement and its order, the table's columns (left
//! out, added, their order and their widths), conversations, the preview line, the list's layout and its filter; in the Calendar the
//! arrangement (Day to Next 7 days) and, but in Month, the time scale; in People its view and,
//! in the List view, the columns and the sort; in Tasks the list's view, its arrangement (but in
//! Prioritized) and its order. Read as they are now, a saved value checked and put as it is set
//! ([`normal`]), and set. Nothing else is a view's.

use super::*;
use quatrelle_model::pim::tasks::{TaskArrange, TaskView};

/// A view's settings by name.
pub type Look = BTreeMap<String, Value>;

/// The setting a module's views are told apart by: the Calendar's arrangement, People's and
/// Tasks' view. Picked on the ribbon, it makes Quatrelle's view of it the one shown. Mail has
/// none: the view shown is the one chosen.
pub(super) fn primary(m: ViewModule) -> Option<&'static str> {
    match m {
        ViewModule::Mail => None,
        ViewModule::Calendar => Some("mode"),
        ViewModule::People | ViewModule::Tasks => Some("view"),
    }
}

/// Mail's table's columns left out, by name: those this version knows, once, in order.
fn hidden_columns<'a>(names: impl Iterator<Item = &'a str>) -> Value {
    let set: BTreeSet<&str> = names.filter_map(|n| LIST_COLUMNS.into_iter().find(|c| *c == n)).collect();
    Value::Array(set.into_iter().map(Value::from).collect())
}

/// Mail's table's columns added, by name: those this version knows, once, in order.
fn added_columns<'a>(names: impl Iterator<Item = &'a str>) -> Value {
    let set: BTreeSet<&str> = names.filter_map(|n| ADDED_COLUMNS.into_iter().find(|c| *c == n)).collect();
    Value::Array(set.into_iter().map(Value::from).collect())
}

/// The order of Mail's table's columns; none while it's Quatrelle's own.
fn column_order<'a>(names: impl Iterator<Item = &'a str>) -> Value {
    let mut look = ListLook::default();
    look.set_order(&names.collect::<Vec<_>>());
    Value::Array(look.order.into_iter().map(Value::from).collect())
}

/// The widths of Mail's table's columns, each as `name:points`.
fn column_widths<'a>(items: impl Iterator<Item = &'a str>) -> Value {
    let mut look = ListLook::default();
    for (name, w) in items.filter_map(|i| i.split_once(':')) {
        if let Ok(w) = w.parse::<u16>() {
            look.set_width(name, Some(f64::from(w)));
        }
    }
    widths_said(&look.widths)
}

fn widths_said(widths: &BTreeMap<String, u16>) -> Value {
    Value::Array(widths.iter().map(|(name, w)| Value::from(format!("{name}:{w}"))).collect())
}

/// People's columns, by code: those this version knows, once, in their order.
fn people_columns<'a>(codes: impl Iterator<Item = &'a str>) -> Value {
    let mut list = PeopleList { columns: Vec::new(), sort: None, descending: false };
    for c in codes.filter_map(PeopleColumn::from_code) {
        list.show(c);
    }
    Value::Array(list.columns.into_iter().map(|c| Value::from(c.code())).collect())
}

/// `value` as setting `name` of module `m` takes it (a code as its own, a list of columns in its
/// order, each once), or `None`: not a setting of the module's views, or not a value it takes.
pub(super) fn normal(m: ViewModule, name: &str, value: &Value) -> Option<Value> {
    let text = value.as_str();
    let code = |c: Option<&'static str>| c.map(Value::from);
    let texts = || value.as_array().map(|items| items.iter().take(SETTING_ITEMS_MAX).filter_map(Value::as_str));
    match (m, name) {
        (ViewModule::Mail, "reverse" | "conversations" | "preview") | (ViewModule::People, "descending") | (ViewModule::Tasks, "reverse") => {
            value.as_bool().map(Value::Bool)
        }
        (ViewModule::Mail, "arrange") => code(text.and_then(Arrange::from_code).map(Arrange::code)),
        (ViewModule::Mail, "hiddenColumns") => texts().map(hidden_columns),
        (ViewModule::Mail, "addedColumns") => texts().map(added_columns),
        (ViewModule::Mail, "columnOrder") => texts().map(column_order),
        (ViewModule::Mail, "columnWidths") => texts().map(column_widths),
        (ViewModule::Mail, "layout") => code(text.and_then(ListLayout::from_code).map(ListLayout::code)),
        (ViewModule::Mail, "filter") => {
            code(text.and_then(|t| ListFilter::EVERY.into_iter().find(|f| f.code().eq_ignore_ascii_case(t))).map(ListFilter::code))
        }
        (ViewModule::Calendar, "mode") => code(text.and_then(pim::CalMode::from_code).map(pim::CalMode::code)),
        (ViewModule::Calendar, "timeScale") => value.as_u64().and_then(|n| u8::try_from(n).ok()).filter(|n| TIME_SCALES.contains(n)).map(Value::from),
        (ViewModule::People, "view") => code(text.and_then(PeopleView::from_code).map(PeopleView::code)),
        (ViewModule::People, "columns") => texts().map(people_columns),
        (ViewModule::People, "sort") if value.is_null() => Some(Value::Null),
        (ViewModule::People, "sort") => code(text.and_then(PeopleColumn::from_code).map(PeopleColumn::code)),
        (ViewModule::Tasks, "view") => code(text.and_then(TaskView::from_code).map(TaskView::code)),
        (ViewModule::Tasks, "arrange") => code(text.and_then(TaskArrange::from_code).map(TaskArrange::code)),
        _ => None,
    }
}

/// What Quatrelle's view `code` of module `m` sets, as it was made.
pub(super) fn quatrelle_look(m: ViewModule, code: &str) -> Option<Look> {
    if !quatrelle_views(m).iter().any(|q| q.code == code) {
        return None;
    }
    let mut look = Look::new();
    let mut put = |k: &str, v: Value| {
        look.insert(k.to_string(), v);
    };
    match m {
        ViewModule::Mail => {
            // Quatrelle's list as it starts, a table without the preview line, or with it.
            let (layout, preview) = match code {
                "oneLine" => (ListLayout::Table, false),
                "preview" => (ListLayout::Table, true),
                _ => (ListLayout::Auto, true),
            };
            put("arrange", Arrange::Date.code().into());
            put("reverse", false.into());
            for columns in ["hiddenColumns", "addedColumns", "columnOrder", "columnWidths"] {
                put(columns, Value::Array(Vec::new()));
            }
            put("conversations", false.into());
            put("preview", preview.into());
            put("layout", layout.code().into());
            put("filter", ListFilter::All.code().into());
        }
        ViewModule::Calendar => {
            put("mode", code.into());
            if code != pim::CalMode::Month.code() {
                put("timeScale", TIME_SCALE.into());
            }
        }
        ViewModule::People => {
            put("view", code.into());
            if code == PeopleView::Phone.code() {
                let list = PeopleList::default();
                put("columns", Value::Array(list.columns.iter().map(|c| Value::from(c.code())).collect()));
                put("sort", Value::Null);
                put("descending", false.into());
            }
        }
        ViewModule::Tasks => {
            put("view", code.into());
            if code != TaskView::Prioritized.code() {
                put("arrange", TaskArrange::default().code().into());
            }
            put("reverse", false.into());
        }
    }
    Some(look)
}

/// Whether setting `key` is one a view keeps where `look` is in place: the time scale but in
/// Month, the List view's columns and sort in it, the arrangement but in Prioritized.
fn applies(m: ViewModule, look: &Look, key: &str) -> bool {
    let is = |code: &str| primary(m).and_then(|p| look.get(p)).and_then(Value::as_str) == Some(code);
    match (m, key) {
        (ViewModule::Calendar, "timeScale") => !is(pim::CalMode::Month.code()),
        (ViewModule::People, "columns" | "sort" | "descending") => is(PeopleView::Phone.code()),
        (ViewModule::Tasks, "arrange") => !is(TaskView::Prioritized.code()),
        _ => true,
    }
}

/// Of what module `m` sets, `whole`, what a view keeps.
fn kept_of(m: ViewModule, whole: &Look) -> Look {
    whole.iter().filter(|(k, _)| applies(m, whole, k)).map(|(k, v)| (k.clone(), v.clone())).collect()
}

/// A task list's view, arrangement and order, as a view keeps them (whole: [`applies`] says
/// what of it a view keeps).
pub(super) fn task_look(view: TaskView, arrange: TaskArrange, reversed: bool) -> Look {
    [("view", Value::from(view.code())), ("arrange", arrange.code().into()), ("reverse", reversed.into())]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect()
}

impl Session {
    /// Everything module `m`'s View tab sets now (Tasks: for list `list`), whether it applies or
    /// not: a command's change is told by it ([`Session::keep_views`]). Mail's columns and sort are
    /// those every folder shares: what a folder with its own changes isn't its view's.
    pub(super) fn whole_look(&self, m: ViewModule, list: &str) -> Look {
        self.whole_look_with(m, list, &self.prefs.shared_look())
    }

    /// [`Session::whole_look`], Mail's columns and sort being `l`'s.
    fn whole_look_with(&self, m: ViewModule, list: &str, l: &ListLook) -> Look {
        let mut look = Look::new();
        let mut put = |k: &str, v: Value| {
            look.insert(k.to_string(), v);
        };
        let p = &self.prefs;
        match m {
            ViewModule::Mail => {
                put("arrange", l.arrange.code().into());
                put("reverse", l.reverse.into());
                put("hiddenColumns", hidden_columns(l.hidden.iter().map(String::as_str)));
                put("addedColumns", added_columns(l.added.iter().map(String::as_str)));
                put("columnOrder", column_order(l.order.iter().map(String::as_str)));
                put("columnWidths", widths_said(&l.widths));
                put("conversations", p.conversations.into());
                put("preview", p.show_preview.into());
                put("layout", p.list_layout.code().into());
                put("filter", self.filter.code().into());
            }
            ViewModule::Calendar => {
                put("mode", self.cal_mode.code().into());
                put("timeScale", p.calendar_look.scale().into());
            }
            ViewModule::People => {
                let l = &p.people_list;
                put("view", p.people_view.code().into());
                put("columns", people_columns(l.columns.iter().map(|c| c.code())));
                put("sort", l.sort.map_or(Value::Null, |c| c.code().into()));
                put("descending", l.descending.into());
            }
            ViewModule::Tasks => {
                let (view, arrange) = self.task_view(list);
                return task_look(view, arrange, self.task_reversed(list));
            }
        }
        look
    }

    /// What module `m`'s View tab sets now (Tasks: for list `list`), as a view keeps it: only
    /// what applies (the time scale but in Month, the List view's columns and sort in the List
    /// view, the arrangement but in Prioritized); in Mail, the list shown's.
    pub fn look_now(&self, m: ViewModule, list: &str) -> Look {
        kept_of(m, &self.whole_look_with(m, list, &self.list_look()))
    }

    /// [`Session::look_now`], in Mail what the folders share.
    pub(super) fn shared_now(&self, m: ViewModule, list: &str) -> Look {
        kept_of(m, &self.whole_look(m, list))
    }

    /// What `look` says set in module `m` (Tasks: for list `list`): each setting the module's
    /// views have, with a value it takes; the names of the others, skipped.
    pub(super) fn set_look(&mut self, m: ViewModule, list: &str, look: &Look) -> Vec<String> {
        let mut known: BTreeMap<&str, Value> = BTreeMap::new();
        let mut skipped = Vec::new();
        for (k, v) in look {
            match normal(m, k, v) {
                Some(n) => {
                    known.insert(k.as_str(), n);
                }
                None => skipped.push(k.clone()),
            }
        }
        let text = |k: &str| known.get(k).and_then(Value::as_str);
        let on = |k: &str| known.get(k).and_then(Value::as_bool);
        let texts =
            |k: &str| known.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>());
        match m {
            ViewModule::Mail => {
                // Over what the list shown has: a view from before a setting leaves it as it is.
                let was = self.arrange();
                let mut l = self.list_look();
                if let Some(a) = text("arrange").and_then(Arrange::from_code) {
                    l.arrange = a;
                }
                if let Some(r) = on("reverse") {
                    l.reverse = r;
                }
                if let Some(hidden) = texts("hiddenColumns") {
                    l.hidden = hidden.into_iter().collect();
                }
                if let Some(added) = texts("addedColumns") {
                    l.added = added.into_iter().collect();
                }
                if let Some(order) = texts("columnOrder") {
                    l.set_order(&order);
                }
                if let Some(widths) = texts("columnWidths") {
                    l.widths.clear();
                    for (name, w) in widths.iter().filter_map(|i| i.split_once(':')) {
                        l.set_width(name, w.parse().ok());
                    }
                }
                self.set_look_of_view(l);
                // Another arrangement has other headings: all of them expanded.
                if self.arrange() != was {
                    self.folded = Default::default();
                }
                let threads = on("conversations").filter(|c| *c != self.prefs.conversations);
                if let Some(c) = threads {
                    self.prefs.conversations = c;
                }
                if let Some(p) = on("preview") {
                    self.prefs.show_preview = p;
                }
                if let Some(l) = text("layout").and_then(ListLayout::from_code) {
                    self.prefs.list_layout = l;
                }
                if let Some(f) = text("filter").and_then(|t| ListFilter::EVERY.into_iter().find(|f| f.code() == t))
                    && f != self.filter
                {
                    self.filter = f;
                    self.filter_keep = None;
                }
                self.refresh_list();
                if threads.is_some() {
                    self.rethread_reading();
                }
            }
            ViewModule::Calendar => {
                if let Some(mode) = text("mode").and_then(pim::CalMode::from_code) {
                    self.set_cal_mode(mode);
                    // The days shown as the arrangement shows them, from the day in place.
                    let _ = self.cal_goto(None, 0);
                }
                if let Some(n) = known.get("timeScale").and_then(Value::as_u64).and_then(|n| u8::try_from(n).ok()) {
                    self.prefs.calendar_look.time_scale = n;
                }
            }
            ViewModule::People => {
                if let Some(v) = text("view").and_then(PeopleView::from_code) {
                    self.prefs.people_view = v;
                }
                let l = &mut self.prefs.people_list;
                if let Some(columns) = texts("columns") {
                    let columns: Vec<PeopleColumn> = columns.iter().filter_map(|c| PeopleColumn::from_code(c)).collect();
                    l.set_columns(&columns);
                }
                match known.get("sort") {
                    Some(Value::Null) => l.sort = None,
                    Some(Value::String(c)) => l.sort = PeopleColumn::from_code(c),
                    _ => {}
                }
                if let Some(d) = on("descending") {
                    l.descending = d;
                }
            }
            ViewModule::Tasks => {
                if let Some(v) = text("view").and_then(TaskView::from_code) {
                    self.prefs.task_views.insert(list.to_string(), v);
                }
                if let Some(a) = text("arrange").and_then(TaskArrange::from_code) {
                    self.prefs.task_arranges.insert(list.to_string(), a);
                }
                match on("reverse") {
                    Some(true) => {
                        self.prefs.task_reversed.insert(list.to_string());
                    }
                    Some(false) => {
                        self.prefs.task_reversed.remove(list);
                    }
                    None => {}
                }
            }
        }
        skipped
    }
}
