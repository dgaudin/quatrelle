// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The dialogs of View › Current view: the view as it is now saved under a name; the module's
//! views managed (the person's renamed or deleted, Quatrelle's kept); and View settings,
//! everything the view shown sets in one place, each change made at once by the command the
//! ribbon runs for it.

use quatrelle_engine::model::pim::tasks::{TaskArrange, TaskView};
use quatrelle_engine::{
    Arrange, ListFilter, ListLayout, PeopleView, TIME_SCALES, VIEW_NAME_MAX, VIEWS_MAX, ViewModule, ViewRef, same_name, view_name,
};

use super::*;

/// Save current view as a new view: the name it's saved under.
#[derive(Clone, Debug)]
pub struct SaveViewForm {
    pub module: ViewModule,
    /// Tasks: the list shown.
    pub list: String,
    pub name: String,
    pub error: Option<String>,
}

impl SaveViewForm {
    pub fn new(module: ViewModule, list: &str) -> Self {
        SaveViewForm { module, list: list.to_string(), name: String::new(), error: None }
    }
}

/// Manage views: the person's renamed, one at a time, or deleted once confirmed.
#[derive(Clone, Debug)]
pub struct ManageViewsForm {
    pub module: ViewModule,
    pub list: String,
    /// The view being renamed, and its new name as typed.
    pub renaming: Option<(String, String)>,
    /// The view whose deletion waits for a yes.
    pub deleting: Option<String>,
}

impl ManageViewsForm {
    pub fn new(module: ViewModule, list: &str) -> Self {
        ManageViewsForm { module, list: list.to_string(), renaming: None, deleting: None }
    }
}

/// View settings: what the view shown in a module sets.
#[derive(Clone, Debug)]
pub struct ViewSettingsForm {
    pub module: ViewModule,
    pub list: String,
}

impl ViewSettingsForm {
    pub fn new(module: ViewModule, list: &str) -> Self {
        ViewSettingsForm { module, list: list.to_string() }
    }
}

/// The params naming module `m`'s view `r` (none: the module alone), for list `list` in Tasks.
pub(crate) fn view_params(m: ViewModule, list: &str, r: Option<&ViewRef>) -> serde_json::Value {
    let mut p = r.map_or_else(|| json!({}), ViewRef::to_json);
    p["module"] = json!(m.code());
    if m == ViewModule::Tasks {
        p["list"] = json!(list);
    }
    p
}

/// Why Reset view is greyed for view `current`: the person's keep each change; Quatrelle's is
/// as it was made.
pub(crate) fn nothing_to_reset(current: &ViewRef) -> &'static str {
    match current {
        ViewRef::Own(_) => tl!("Your own views keep each change: there is nothing to reset"),
        ViewRef::Quatrelle(_) => tl!("This view is as Quatrelle made it"),
    }
}

/// A view's name as it's shown: Quatrelle's in the interface's language, the person's as named.
pub(crate) fn view_label(s: &Session, m: ViewModule, r: &ViewRef) -> String {
    match r {
        ViewRef::Quatrelle(code) => {
            quatrelle_engine::quatrelle_views(m).iter().find(|q| q.code == code).map_or_else(|| code.clone(), |q| tl!(q.label).to_string())
        }
        ViewRef::Own(name) => s.prefs.views.own_of(m).iter().find(|v| same_name(&v.name, name)).map_or_else(|| name.clone(), |v| v.name.clone()),
    }
}

/// The module's name, as the navigation names it.
fn module_name(m: ViewModule) -> &'static str {
    match m {
        ViewModule::Mail => "Mail",
        ViewModule::Calendar => "Calendar",
        ViewModule::People => "People",
        ViewModule::Tasks => "Tasks",
    }
}

/// The message table's columns that can be left out (the checkboxes: chosen, #358), with their
/// names, in `TABLE_COLUMNS`' order.
const MAIL_COLUMNS: [(&str, &str); 7] = [
    ("checkboxes", "Checkboxes"),
    ("importance", "Importance"),
    ("icon", "Message icon"),
    ("attachments", "Attachments"),
    ("size", "Size"),
    ("categories", "Categories"),
    ("flag", "Flag status"),
];

/// Mail's table's columns, each shown or left out (View › Add columns, View settings), in the
/// order they stand (#358).
pub(crate) fn mail_column_menu(ui: &mut Ui, s: &Session, acts: &mut Vec<Action>) {
    let ordered = s.prefs.table_columns().into_iter().filter_map(|code| MAIL_COLUMNS.into_iter().find(|(name, _)| *name == code));
    for (name, label) in ordered {
        // The checkboxes are off until chosen (#358), the others shown until left out.
        let mut on = if name == "checkboxes" { s.prefs.checkbox_column } else { !s.prefs.hidden_columns.contains(name) };
        if ui.checkbox(&mut on, tl!(label)).clicked() {
            acts.push(Action::Run("view.column", json!({"name": name, "on": on})));
        }
    }
}

/// Save the view: a name of the person's; one of theirs named so takes what's shown now (said
/// first); none past the most a module keeps.
pub(super) fn draw_save(ui: &mut Ui, f: &mut SaveViewForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(400.0);
    title(ui, t, "Save the view");
    ui.label(RichText::new(tf!("{module}: what's shown now, under a name of yours", module = tl!(module_name(f.module)))).color(t.dim));
    ui.add_space(6.0);
    let r = ui.add(egui::TextEdit::singleline(&mut f.name).hint_text(tl!("Name")).char_limit(VIEW_NAME_MAX).desired_width(f32::INFINITY));
    if ui.memory(|m| m.focused().is_none()) {
        r.request_focus();
    }
    let own = s.prefs.views.own_of(f.module);
    let name = f.name.trim();
    let taken = own.iter().any(|v| same_name(&v.name, name));
    let full = !taken && own.len() >= VIEWS_MAX;
    if taken {
        ui.label(RichText::new(tl!("You already have a view of that name: saving gives it what's shown now")).color(t.warn).small());
    }
    if full {
        ui.label(RichText::new(tf!("A module keeps {n} views of yours at most: delete one first", n = VIEWS_MAX)).color(t.danger).small());
    }
    if let Some(e) = &f.error {
        ui.label(RichText::new(e.as_str()).color(t.danger).small());
    }
    let ready = view_name(name).is_some() && !full;
    let (ok, cancel) = buttons(ui, t, "Save", ready);
    if ok {
        f.error = None;
        let mut p = view_params(f.module, &f.list, None);
        p["name"] = json!(name);
        p["replace"] = json!(taken);
        acts.push(Action::Submit("view.saveAs", p));
    }
    !cancel
}

/// Manage views: each of the module's, the one shown marked; any shown at a click; the person's
/// renamed or deleted (asked first). Quatrelle's can't be renamed or deleted.
pub(super) fn draw_manage(ui: &mut Ui, f: &mut ManageViewsForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(480.0);
    title(ui, t, "Manage views");
    let (m, list) = (f.module, f.list.clone());
    let current = s.current_view(m, &list);
    ui.label(
        RichText::new(tf!("{module}: Quatrelle's views stay as they are; yours can be renamed or deleted", module = tl!(module_name(m))))
            .color(t.dim),
    );
    ui.add_space(8.0);
    let show = |ui: &mut Ui, r: &ViewRef, acts: &mut Vec<Action>| {
        let on = r.is(&current);
        if ui.add_enabled(!on, egui::Button::new(tl!("Show"))).on_disabled_hover_text(tl!("Shown now")).clicked() {
            acts.push(Action::Run("view.apply", view_params(m, &list, Some(r))));
        }
    };
    ui.label(RichText::new(tl!("Quatrelle's views")).strong());
    for q in quatrelle_engine::quatrelle_views(m) {
        let r = ViewRef::Quatrelle(q.code.to_string());
        ui.horizontal(|ui| {
            let name = RichText::new(tl!(q.label));
            ui.label(if r.is(&current) { name.strong().color(t.accent) } else { name });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| show(ui, &r, acts));
        });
    }
    ui.add_space(8.0);
    ui.label(RichText::new(tl!("Your views")).strong());
    let own = s.prefs.views.own_of(m);
    if own.is_empty() {
        ui.label(RichText::new(tl!("None yet: Save current view as a new view makes one.")).color(t.faint));
    }
    for v in own {
        let r = ViewRef::Own(v.name.clone());
        ui.horizontal(|ui| match (&mut f.renaming, &f.deleting) {
            (Some((was, to)), _) if same_name(was, &v.name) => {
                let edit =
                    ui.add(egui::TextEdit::singleline(to).char_limit(VIEW_NAME_MAX).desired_width(240.0).id_salt(("rename-view", v.name.as_str())));
                let taken = own.iter().any(|o| same_name(&o.name, to.trim()) && !same_name(&o.name, &v.name));
                let ready = view_name(to).is_some() && !taken;
                // Enter in the name renames the view, taken from the dialog's Close.
                let enter = edit.lost_focus() && ready && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
                if ui.add_enabled(ready, egui::Button::new(tl!("Rename"))).clicked() || enter {
                    acts.push(Action::Run("view.renameView", {
                        let mut p = view_params(m, &list, None);
                        p["name"] = json!(v.name);
                        p["to"] = json!(to.trim());
                        p
                    }));
                    f.renaming = None;
                } else if ui.button(tl!("Cancel")).clicked() {
                    f.renaming = None;
                } else if taken {
                    ui.label(RichText::new(tl!("You have a view of that name")).color(t.danger).small());
                }
            }
            (_, Some(gone)) if same_name(gone, &v.name) => {
                ui.label(RichText::new(tf!("Delete the view “{name}”?", name = v.name)).color(t.danger));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(tl!("Cancel")).clicked() {
                        f.deleting = None;
                    }
                    if ui.button(tl!("Delete")).clicked() {
                        let mut p = view_params(m, &list, None);
                        p["name"] = json!(v.name);
                        acts.push(Action::Run("view.deleteView", p));
                        f.deleting = None;
                    }
                });
            }
            _ => {
                let name = RichText::new(v.name.as_str());
                ui.label(if r.is(&current) { name.strong().color(t.accent) } else { name });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(tl!("Delete")).clicked() {
                        f.deleting = Some(v.name.clone());
                        f.renaming = None;
                    }
                    if ui.button(tl!("Rename")).clicked() {
                        f.renaming = Some((v.name.clone(), v.name.clone()));
                        f.deleting = None;
                    }
                    show(ui, &r, acts);
                });
            }
        });
    }
    ui.add_space(10.0);
    button_row(ui, |ui| {
        let keep = !ui.button(tl!("Close")).clicked() && !enter(ui);
        if ui.add_enabled(own.len() < VIEWS_MAX, egui::Button::new(tl!("Save current view as a new view…"))).clicked() {
            acts.push(Action::Dialog(Dialog::SaveView(Box::new(SaveViewForm::new(m, &list)))));
        }
        keep
    })
}

/// A setting's row in View settings: its name (translated), then what sets it.
fn setting(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui)) {
    ui.label(name);
    add(ui);
    ui.end_row();
}

/// View settings: the view shown and whether it changed, what it sets (each change made at
/// once), Reset view and Close.
pub(super) fn draw_settings(ui: &mut Ui, f: &ViewSettingsForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(480.0);
    title(ui, t, "View settings");
    let (m, list) = (f.module, f.list.as_str());
    let current = s.current_view(m, list);
    let changed = s.view_changed(m, list);
    let shown = tf!("{module}, the view shown: {view}", module = tl!(module_name(m)), view = view_label(s, m, &current));
    ui.label(RichText::new(shown).color(t.dim));
    if changed {
        ui.label(RichText::new(tl!("Changed from how Quatrelle made it")).color(t.warn).small());
    }
    ui.add_space(8.0);
    egui::Grid::new(("view-settings", m.code())).num_columns(2).spacing(vec2(16.0, 8.0)).show(ui, |ui| match m {
        ViewModule::Mail => mail_settings(ui, s, acts),
        ViewModule::Calendar => calendar_settings(ui, s, acts),
        ViewModule::People => people_settings(ui, s, acts),
        ViewModule::Tasks => task_settings(ui, s, list, acts),
    });
    ui.add_space(10.0);
    button_row(ui, |ui| {
        let keep = !ui.button(tl!("Close")).clicked() && !enter(ui);
        let r = ui.add_enabled(changed, egui::Button::new(tl!("Reset view"))).on_disabled_hover_text(nothing_to_reset(&current));
        if r.clicked() {
            acts.push(Action::Run("view.reset", view_params(m, list, None)));
        }
        keep
    })
}

/// A pick among a few, each by its name, the one in place selected.
fn pick<T: Copy + PartialEq>(ui: &mut Ui, id: &str, now: T, all: &[(T, &str)], mut set: impl FnMut(T)) {
    let shown = all.iter().find(|(v, _)| *v == now).map_or("", |(_, l)| *l);
    egui::ComboBox::from_id_salt(id).width(220.0).selected_text(tl!(shown)).show_ui(ui, |ui| {
        for (v, label) in all {
            if ui.selectable_label(*v == now, tl!(label)).clicked() && *v != now {
                set(*v);
            }
        }
    });
}

fn mail_settings(ui: &mut Ui, s: &Session, acts: &mut Vec<Action>) {
    let p = &s.prefs;
    setting(ui, tl!("Arrange by"), |ui| {
        let all: Vec<(Arrange, &str)> = Arrange::ALL.iter().map(|a| (*a, a.label())).collect();
        pick(ui, "view-settings-arrange", p.arrange, &all, |a| acts.push(Action::Run("view.arrange", json!({"by": a.code()}))));
    });
    setting(ui, tl!("Reverse sort"), |ui| {
        let mut on = p.reverse_sort;
        if ui.add(egui::Checkbox::without_text(&mut on)).clicked() {
            acts.push(Action::Run("view.reverseSort", json!({"on": on})));
        }
    });
    setting(ui, tl!("Filter"), |ui| {
        let all: Vec<(ListFilter, &str)> = ListFilter::EVERY.iter().map(|f| (*f, f.label())).collect();
        pick(ui, "view-settings-filter", s.filter, &all, |f| acts.push(Action::Run("list.filter", json!({"value": f.code()}))));
    });
    setting(ui, tl!("Message list"), |ui| {
        let all = [(ListLayout::Auto, "Automatic"), (ListLayout::Cards, "Cards"), (ListLayout::Table, "Table")];
        pick(ui, "view-settings-layout", p.list_layout, &all, |l| acts.push(Action::Run("view.listLayout", json!({"value": l.code()}))));
    });
    setting(ui, tl!("Conversations"), |ui| {
        let mut on = p.conversations;
        if ui.add(egui::Checkbox::without_text(&mut on)).on_hover_text(tl!("Group messages by conversation")).clicked() {
            acts.push(Action::Run("view.conversations", json!({"on": on})));
        }
    });
    setting(ui, tl!("Message preview"), |ui| {
        let mut on = p.show_preview;
        if ui.add(egui::Checkbox::without_text(&mut on)).on_hover_text(tl!("A line of each message's text under its subject")).clicked() {
            acts.push(Action::Run("view.preview", json!({"on": on})));
        }
    });
    setting(ui, tl!("Columns"), |ui| {
        ui.vertical(|ui| {
            mail_column_menu(ui, s, acts);
            if !s.list_as_table() {
                ui.label(RichText::new(tl!("The columns are those of the message list as a table")).weak().small());
            }
        });
    });
}

fn calendar_settings(ui: &mut Ui, s: &Session, acts: &mut Vec<Action>) {
    setting(ui, tl!("Arrangement"), |ui| {
        let views = quatrelle_engine::quatrelle_views(ViewModule::Calendar);
        let all: Vec<(&str, &str)> = views.iter().map(|q| (q.code, q.label)).collect();
        pick(ui, "view-settings-mode", s.cal_mode.code(), &all, |mode| acts.push(Action::Run("calendar.view", json!({"mode": mode}))));
    });
    setting(ui, tl!("Time scale"), |ui| {
        let month = s.cal_mode == quatrelle_engine::CalMode::Month;
        let now = s.prefs.calendar_look.scale();
        let r = ui.add_enabled_ui(!month, |ui| {
            egui::ComboBox::from_id_salt("view-settings-scale").width(220.0).selected_text(tf!("{n} minutes", n = now)).show_ui(ui, |ui| {
                for n in TIME_SCALES {
                    if ui.selectable_label(n == now, tf!("{n} minutes", n = n)).clicked() && n != now {
                        acts.push(Action::Run("calendar.timeScale", json!({"minutes": n})));
                    }
                }
            });
        });
        r.response.on_disabled_hover_text(tl!("The time scale is the Day and Week views'"));
    });
}

fn people_settings(ui: &mut Ui, s: &Session, acts: &mut Vec<Action>) {
    let look = &s.prefs.people_list;
    setting(ui, tl!("View"), |ui| {
        let all: Vec<(PeopleView, &str)> = PeopleView::ALL.iter().map(|v| (*v, v.label())).collect();
        pick(ui, "view-settings-people", s.prefs.people_view, &all, |v| acts.push(Action::Run("contacts.view", json!({"view": v.code()}))));
    });
    let list = s.prefs.people_view == PeopleView::Phone;
    setting(ui, tl!("Sort by"), |ui| {
        ui.add_enabled_ui(list, |ui| {
            let mut all: Vec<(Option<quatrelle_engine::PeopleColumn>, &str)> = vec![(None, "Full name")];
            all.extend(look.columns.iter().map(|c| (Some(*c), c.label())));
            if let Some(c) = look.sort.filter(|c| !look.columns.contains(c)) {
                all.push((Some(c), c.label()));
            }
            pick(ui, "view-settings-sort", look.sort, &all, |c| acts.push(Action::Run("contacts.view", json!({"sort": c.map(|c| c.code())}))));
        })
        .response
        .on_disabled_hover_text(tl!("In the List view"));
    });
    setting(ui, tl!("Reverse sort"), |ui| {
        let mut on = look.descending;
        if ui.add_enabled(list, egui::Checkbox::without_text(&mut on)).on_disabled_hover_text(tl!("In the List view")).clicked() {
            acts.push(Action::Run("contacts.view", json!({"descending": on})));
        }
    });
    setting(ui, tl!("Columns"), |ui| {
        ui.add_enabled_ui(list, |ui| ui.vertical(|ui| crate::people::column_menu(ui, s, acts)))
            .response
            .on_disabled_hover_text(tl!("In the List view"));
    });
}

fn task_settings(ui: &mut Ui, s: &Session, list: &str, acts: &mut Vec<Action>) {
    let (view, arrange) = s.task_view(list);
    setting(ui, tl!("View"), |ui| {
        let all: Vec<(TaskView, &str)> = TaskView::ALL.iter().map(|v| (*v, v.label())).collect();
        pick(ui, "view-settings-tasks", view, &all, |v| acts.push(Action::Run("task.view", json!({"list": list, "view": v.code()}))));
    });
    let prioritized = view == TaskView::Prioritized;
    setting(ui, tl!("Arrange by"), |ui| {
        ui.add_enabled_ui(!prioritized, |ui| {
            let all: Vec<(TaskArrange, &str)> = TaskArrange::ALL.iter().map(|a| (*a, a.label())).collect();
            pick(ui, "view-settings-task-arrange", arrange, &all, |a| {
                acts.push(Action::Run("task.view", json!({"list": list, "arrange": a.code()})))
            });
        })
        .response
        .on_disabled_hover_text(tl!("The Prioritized view is by importance"));
    });
    setting(ui, tl!("Reverse sort"), |ui| {
        let mut on = s.task_reversed(list);
        if ui.add(egui::Checkbox::without_text(&mut on)).clicked() {
            acts.push(Action::Run("task.view", json!({"list": list, "reverse": on})));
        }
    });
}
