// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: View › Current view in Mail, the Calendar, People and Tasks: Change view lists the
//! module's views and applies the one picked; a change kept in the view shown, after a restart
//! too; a view saved under a name, renamed and deleted from its dialogs; View settings drawn for
//! each module, its changes made at once; Reset view greyed until one of Quatrelle's changes, and
//! for the person's; People's look kept in the preferences, carried over from the window's
//! settings of before.

use quatrelle_engine::{Module, ViewModule, ViewRef};

use super::main_ribbon::{click, texts};
use super::*;
use crate::RibbonTab;

fn has(drawn: &[String], text: &str) -> bool {
    drawn.iter().any(|t| t == text)
}

/// The app in module `m`'s View tab.
fn in_view_tab(name: &str, m: &str) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.run("view.module", json!({"name": m}));
    a.ui.tab = RibbonTab::View;
    (a, dir, ctx)
}

/// For the tour: each module's View tab, Change view open, and the three dialogs drawn for each
/// module, a view of the person's among them; back as before.
pub(in crate::tests) fn tour(a: &mut MailApp, ctx: &egui::Context) {
    let (module, tab, views) = (a.session.module, a.ui.tab, a.session.prefs.views.clone());
    a.ui.tab = RibbonTab::View;
    for (m, name) in [
        (Module::Mail, ViewModule::Mail),
        (Module::Calendar, ViewModule::Calendar),
        (Module::People, ViewModule::People),
        (Module::Tasks, ViewModule::Tasks),
    ] {
        a.session.module = m;
        a.run("view.saveAs", json!({"module": name.code(), "name": "Tour view", "replace": true}));
        frame(ctx, a, vec![]);
        for d in [
            Dialog::SaveView(Box::new(crate::dialogs::SaveViewForm::new(name, "todo"))),
            Dialog::ManageViews(Box::new(crate::dialogs::ManageViewsForm {
                deleting: Some("Tour view".into()),
                ..crate::dialogs::ManageViewsForm::new(name, "todo")
            })),
            Dialog::ManageViews(Box::new(crate::dialogs::ManageViewsForm {
                renaming: Some(("Tour view".into(), "Tour".into())),
                ..crate::dialogs::ManageViewsForm::new(name, "todo")
            })),
            Dialog::ViewSettings(Box::new(crate::dialogs::ViewSettingsForm::new(name, "todo"))),
        ] {
            a.ui.dialog = Some(d);
            frame(ctx, a, vec![]);
        }
        a.ui.dialog = None;
    }
    a.session.prefs.views = views;
    (a.session.module, a.ui.tab) = (module, tab);
}

/// Each module's View tab starts with Current view: Change view, View settings and Reset view.
#[test]
fn every_modules_view_tab_has_its_current_view() {
    for m in ["mail", "calendar", "people", "tasks"] {
        let (mut a, dir, ctx) = in_view_tab(&format!("views-tab-{m}"), m);
        let drawn = texts(&ctx, &mut a);
        for shown in ["Current view", "Change view", "View settings", "Reset view"] {
            assert!(has(&drawn, shown), "{m}: {shown} on View: {drawn:?}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Change view: Quatrelle's views then the person's, and the two ways to save and manage them;
/// one picked is applied, as it's kept. Reset view does nothing until one of Quatrelle's changes,
/// then puts it back as made; for the person's, it stays greyed.
#[test]
fn change_view_applies_and_reset_view_puts_back() {
    let (mut a, dir, ctx) = in_view_tab("views-change", "mail");
    a.run("view.saveAs", json!({"module": "mail", "name": "Zoe's view"}));
    click(&ctx, &mut a, "Change view");
    let drawn = texts(&ctx, &mut a);
    for shown in ["Standard", "One line", "Preview", "Zoe's view", "Save current view as a new view…", "Manage views…"] {
        assert!(has(&drawn, shown), "{shown} in Change view: {drawn:?}");
    }
    click(&ctx, &mut a, "One line");
    assert_eq!((a.session.prefs.list_layout, a.session.prefs.show_preview), (quatrelle_engine::ListLayout::Table, false));
    assert_eq!(a.session.current_view(ViewModule::Mail, ""), ViewRef::Quatrelle("oneLine".into()));
    // Nothing changed: Reset view is greyed, a click does nothing.
    let arrange = a.session.prefs.arrange;
    click(&ctx, &mut a, "Reset view");
    assert_eq!(a.session.prefs.arrange, arrange);
    a.run("view.arrange", json!({"by": "subject"}));
    assert!(a.session.view_changed(ViewModule::Mail, ""));
    // Another view, then back: the change is there again.
    click(&ctx, &mut a, "Change view");
    click(&ctx, &mut a, "Standard");
    assert_eq!(a.session.prefs.arrange, quatrelle_engine::Arrange::Date);
    click(&ctx, &mut a, "Change view");
    click(&ctx, &mut a, "One line");
    assert_eq!(a.session.prefs.arrange, quatrelle_engine::Arrange::Subject);
    click(&ctx, &mut a, "Reset view");
    assert_eq!(a.session.prefs.arrange, quatrelle_engine::Arrange::Date);
    assert!(!a.session.view_changed(ViewModule::Mail, ""));
    // The person's keeps each change: Reset view stays greyed, a click does nothing.
    click(&ctx, &mut a, "Change view");
    click(&ctx, &mut a, "Zoe's view");
    a.run("view.arrange", json!({"by": "from"}));
    assert_eq!(a.session.prefs.views.own_of(ViewModule::Mail)[0].settings["arrange"], json!("from"));
    click(&ctx, &mut a, "Reset view");
    assert_eq!(a.session.prefs.arrange, quatrelle_engine::Arrange::From);
    let _ = std::fs::remove_dir_all(dir);
}

/// A change kept in the view shown comes back with the app: the filter too, which only the view
/// keeps.
#[test]
fn a_views_changes_come_back_after_a_restart() {
    let (mut a, dir, ctx) = in_view_tab("views-restart", "mail");
    a.run("list.filter", json!({"value": "unread"}));
    a.run("view.arrange", json!({"by": "from"}));
    let saved = a.saved_state();
    let (mut b, dir_b) = app("views-restart-again");
    b.restore_state(&saved);
    frame(&ctx, &mut b, vec![]);
    assert_eq!((b.session.filter, b.session.prefs.arrange), (quatrelle_engine::ListFilter::Unread, quatrelle_engine::Arrange::From));
    assert!(b.session.view_changed(ViewModule::Mail, ""), "Standard, as it was changed");
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(dir_b);
}

/// Save the view: a name typed, saved and shown; the same name again says it replaces, and does;
/// Manage views renames it and deletes it once confirmed; Quatrelle's have neither button.
#[test]
fn a_view_is_saved_renamed_and_deleted_from_its_dialogs() {
    let (mut a, dir, ctx) = in_view_tab("views-dialogs", "calendar");
    a.run("calendar.view", json!({"mode": "workWeek"}));
    a.run("calendar.timeScale", json!({"minutes": 15}));
    click(&ctx, &mut a, "Change view");
    click(&ctx, &mut a, "Save current view as a new view…");
    let Some(Dialog::SaveView(f)) = &mut a.ui.dialog else { panic!("the dialog to save the view: {:?}", a.ui.dialog.is_some()) };
    f.name = "Fine week".into();
    click(&ctx, &mut a, "Save");
    assert!(a.ui.dialog.is_none(), "saved, closed");
    assert_eq!(a.session.current_view(ViewModule::Calendar, ""), ViewRef::Own("Fine week".into()));
    // The same name: it says so, and saving replaces it.
    a.run("calendar.timeScale", json!({"minutes": 10}));
    a.ui.dialog = Some(Dialog::SaveView(Box::new(crate::dialogs::SaveViewForm {
        name: "fine WEEK".into(),
        ..crate::dialogs::SaveViewForm::new(ViewModule::Calendar, "")
    })));
    assert!(has(&texts(&ctx, &mut a), "You already have a view of that name: saving gives it what's shown now"));
    click(&ctx, &mut a, "Save");
    let own = a.session.prefs.views.own_of(ViewModule::Calendar);
    assert_eq!((own.len(), own[0].name.as_str(), own[0].settings.get("timeScale")), (1, "Fine week", Some(&json!(10))));
    // Manage views: renamed, then deleted once confirmed.
    a.ui.dialog = Some(Dialog::ManageViews(Box::new(crate::dialogs::ManageViewsForm::new(ViewModule::Calendar, ""))));
    let drawn = texts(&ctx, &mut a);
    assert_eq!(drawn.iter().filter(|t| *t == "Rename").count(), 1, "only the person's view renames: {drawn:?}");
    click(&ctx, &mut a, "Rename");
    if let Some(Dialog::ManageViews(f)) = &mut a.ui.dialog
        && let Some((_, to)) = &mut f.renaming
    {
        *to = "Quarter hours".into();
    }
    click(&ctx, &mut a, "Rename");
    assert_eq!(a.session.prefs.views.own_of(ViewModule::Calendar)[0].name, "Quarter hours");
    click(&ctx, &mut a, "Delete");
    assert!(has(&texts(&ctx, &mut a), "Delete the view “Quarter hours”?"));
    assert_eq!(a.session.prefs.views.own_of(ViewModule::Calendar).len(), 1, "not before the yes");
    click(&ctx, &mut a, "Delete");
    assert!(a.session.prefs.views.own_of(ViewModule::Calendar).is_empty());
    assert!(has(&texts(&ctx, &mut a), "None yet: Save current view as a new view makes one."));
    let _ = std::fs::remove_dir_all(dir);
}

/// View settings: drawn for each module with its settings; a change there is made at once and
/// shows as a change of the view; its Reset view puts it back.
#[test]
fn view_settings_gather_what_the_view_sets() {
    let expected: [(&str, ViewModule, &[&str]); 4] = [
        (
            "mail",
            ViewModule::Mail,
            &["Arrange by", "Reverse sort", "Filter", "Message list", "Conversations", "Message preview", "Columns", "Message icon"],
        ),
        ("calendar", ViewModule::Calendar, &["Arrangement", "Time scale", "30 minutes"]),
        ("people", ViewModule::People, &["View", "Sort by", "Reverse sort", "Columns", "Business phone"]),
        ("tasks", ViewModule::Tasks, &["View", "Arrange by", "Reverse sort", "Simple List"]),
    ];
    for (m, module, settings) in expected {
        let (mut a, dir, ctx) = in_view_tab(&format!("views-settings-{m}"), m);
        click(&ctx, &mut a, "View settings");
        assert!(matches!(&a.ui.dialog, Some(Dialog::ViewSettings(f)) if f.module == module), "{m}");
        let drawn = texts(&ctx, &mut a);
        for shown in settings {
            assert!(has(&drawn, shown), "{m}: {shown} in View settings: {drawn:?}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
    // Mail: a column left out there is the view's change; its Reset view takes it back.
    let (mut a, dir, ctx) = in_view_tab("views-settings-mail-change", "mail");
    a.ui.dialog = Some(Dialog::ViewSettings(Box::new(crate::dialogs::ViewSettingsForm::new(ViewModule::Mail, ""))));
    click(&ctx, &mut a, "Message icon");
    assert!(a.session.prefs.hidden_columns.contains("icon"));
    assert!(has(&texts(&ctx, &mut a), "Changed from how Quatrelle made it"));
    // The dialog's, drawn over the ribbon's.
    click(&ctx, &mut a, "Reset view");
    assert!(a.session.prefs.hidden_columns.is_empty(), "back as the view was made");
    let _ = std::fs::remove_dir_all(dir);
}

/// People's look is the preferences': the gallery sets it through the engine, it's saved with
/// them, and the one an older version kept with the window's settings is carried over once.
#[test]
fn peoples_look_is_kept_in_the_preferences() {
    let (mut a, dir, ctx) = in_view_tab("views-people-look", "people");
    a.ui.tab = RibbonTab::Home;
    click(&ctx, &mut a, "Cards");
    assert_eq!(a.session.prefs.people_view, crate::people::PeopleView::Cards);
    let saved = a.saved_state();
    assert_eq!((saved["prefs"]["peopleView"].clone(), saved["peopleView"].clone()), (json!("cards"), json!("cards")), "for an older version too");
    // Before: the window's settings had it, the preferences didn't.
    let mut old = saved.clone();
    if let Some(p) = old["prefs"].as_object_mut() {
        p.remove("peopleView");
        p.remove("peopleList");
    }
    old["peopleView"] = json!("phone");
    old["peopleList"] = json!({"columns": ["mobile", "birthday", "shoeSize"], "sort": "birthday", "descending": true});
    a.restore_state(&old);
    let l = &a.session.prefs.people_list;
    assert_eq!(a.session.prefs.people_view, crate::people::PeopleView::Phone);
    assert_eq!(
        (l.columns.as_slice(), l.sort, l.descending),
        (&[crate::people::Column::Mobile, crate::people::Column::Birthday][..], Some(crate::people::Column::Birthday), true)
    );
    // Once the preferences have it, theirs wins.
    a.restore_state(&saved);
    assert_eq!(a.session.prefs.people_view, crate::people::PeopleView::Cards);
    let _ = std::fs::remove_dir_all(dir);
}
