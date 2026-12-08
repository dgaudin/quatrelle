// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: People's ribbon. Home: the contact picked invited to a meeting, forwarded as a card,
//! moved to another address book, categorized, flagged and marked private; Folder: an address
//! book made, renamed and deleted (always asked first), its properties; View: the List view
//! arranged under headings, the other way round; each tab fitting a narrow window.

use super::main_ribbon::{click, texts};
use super::*;
use crate::RibbonTab;

/// The sample's People shown, on `tab`, its first contact with an address and a company picked.
fn people(name: &str, tab: RibbonTab) -> (MailApp, std::path::PathBuf, egui::Context, String) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    a.run("view.module", json!({"name": "people"}));
    a.ui.tab = tab;
    let uid = a.session.people("").into_iter().find(|p| !p.card.emails.is_empty() && !p.card.org.is_empty()).map(|p| p.card.uid).unwrap();
    a.ui.person = Some(uid.clone());
    (a, dir, ctx, uid)
}

/// For the tour: People's List view under its headings, its contact's marks, and the address
/// books' dialogs (new, rename, delete, properties), each drawn once; back as before.
pub(in crate::tests) fn tour(a: &mut MailApp, ctx: &egui::Context) {
    let (module, view, list, person) = (a.session.module, a.session.prefs.people_view, a.session.prefs.people_list.clone(), a.ui.person.clone());
    a.run("view.module", json!({"name": "people"}));
    a.session.prefs.people_view = crate::people::PeopleView::Phone;
    for col in [crate::people::Column::Company, crate::people::Column::Categories, crate::people::Column::Location] {
        a.session.prefs.people_list.sort = Some(col);
        frame(ctx, a, vec![]);
    }
    a.session.prefs.people_view = crate::people::PeopleView::People;
    a.ui.person = a.session.people("").first().map(|p| p.card.uid.clone());
    frame(ctx, a, vec![]);
    if let Some(b) = a.session.pim.get("sample").and_then(|p| p.books.first()).cloned() {
        for d in [
            Dialog::new_book("sample"),
            Dialog::rename_book("sample", &b),
            Dialog::delete_book(&a.session, "sample", &b),
            Dialog::BookProperties { account: "sample".into(), book: b.id.clone() },
        ] {
            a.ui.dialog = Some(d);
            frame(ctx, a, vec![]);
        }
    }
    a.ui.dialog = None;
    (a.session.prefs.people_view, a.session.prefs.people_list, a.ui.person) = (view, list, person);
    a.session.module = module;
}

fn has(drawn: &[String], text: &str) -> bool {
    drawn.iter().any(|t| t == text)
}

/// Home: its groups and buttons; Meeting invites the person picked; Forward contact writes a
/// message with their card, nothing sent; Move takes them to another book; Categorize, Follow
/// up and Private mark them.
#[test]
fn people_home_tab_buttons_run_their_commands() {
    let (mut a, dir, ctx, uid) = people("ribbon-people-home", RibbonTab::Home);
    let drawn = texts(&ctx, &mut a);
    for shown in [
        "New contact",
        "Delete",
        "Meeting",
        "More",
        "Cards",
        "Move",
        "Edit",
        "Forward contact",
        "Categorize",
        "Follow up",
        "Private",
        "Search people",
        "Address book",
        "Communicate",
        "Current view",
        "Actions",
        "Share",
        "Tags",
        "Find",
    ] {
        assert!(has(&drawn, shown), "{shown} is on Home: {drawn:?}");
    }
    let email = a.session.find_person(&uid).and_then(|p| p.card.emails.first().map(|e| e.value.clone())).unwrap();
    click(&ctx, &mut a, "Meeting");
    let guests = match a.ui.dialog.take() {
        Some(Dialog::Event(f)) => Some((f.inviting, f.guests.clone())),
        _ => a.ui.event_windows.pop().map(|(_, f)| (f.inviting, f.guests.clone())),
    };
    assert!(guests.as_ref().is_some_and(|(inviting, g)| *inviting && g.contains(&email)), "{guests:?}");
    // Tags: a category, a flag (kept on this computer: the sample's book is), private.
    let category = a.session.prefs.categories.first().map(|c| c.name.clone()).unwrap();
    click(&ctx, &mut a, "Categorize");
    click(&ctx, &mut a, &category);
    assert!(a.session.find_person(&uid).is_some_and(|p| p.card.categories.contains(&category)));
    click(&ctx, &mut a, "Follow up");
    click(&ctx, &mut a, "Tomorrow");
    assert!(a.session.contact_flag(&uid).is_some_and(|f| !f.done && !f.due.is_empty()));
    click(&ctx, &mut a, "Private");
    assert!(a.session.find_person(&uid).is_some_and(|p| p.card.private));
    // Move: to a book made here.
    a.run("book.create", json!({"account": "sample", "name": "Golf club"}));
    click(&ctx, &mut a, "Move");
    click(&ctx, &mut a, "Golf club");
    let book = a.session.pim["sample"].books.iter().find(|b| b.name == "Golf club").map(|b| b.id.clone()).unwrap();
    assert_eq!(a.session.find_person(&uid).map(|p| p.book), Some(book));
    // Forward contact: their card on a new message, nothing sent.
    click(&ctx, &mut a, "Forward contact");
    assert!(a.session.all_composes().any(|c| c.attachments.iter().any(|f| f.name.ends_with(".vcf") && f.mime == "text/vcard")));
    let _ = std::fs::remove_dir_all(dir);
}

/// Folder: an address book made (its name asked), renamed, deleted after the question, its
/// properties; the account's own one never offered to rename or delete.
#[test]
fn people_folder_tab_makes_renames_and_deletes_books() {
    let (mut a, dir, ctx, uid) = people("ribbon-people-folder", RibbonTab::Folder);
    let drawn = texts(&ctx, &mut a);
    for shown in ["New address book", "Rename address book", "Delete address book", "Address book", "Address book properties", "Properties"] {
        assert!(has(&drawn, shown), "{shown} is on Folder: {drawn:?}");
    }
    click(&ctx, &mut a, "New address book");
    assert!(matches!(&a.ui.dialog, Some(Dialog::BookChange(f)) if f.ask == crate::pim_dialogs::BookAsk::New && f.account == "sample"));
    if let Some(Dialog::BookChange(f)) = &mut a.ui.dialog {
        f.name = "Golf".into();
    }
    click(&ctx, &mut a, "Create");
    let book = a.session.pim["sample"].books.iter().find(|b| b.name == "Golf").map(|b| b.id.clone()).expect("made");
    assert!(a.ui.dialog.is_none(), "done, closed");
    a.run("contact.move", json!({"uid": uid, "book": book}));
    click(&ctx, &mut a, "Rename address book");
    click(&ctx, &mut a, "Golf");
    assert!(matches!(&a.ui.dialog, Some(Dialog::BookChange(f)) if f.name == "Golf"));
    a.ui.dialog = None;
    // Deleted only once asked, the question saying what goes with it.
    click(&ctx, &mut a, "Delete address book");
    click(&ctx, &mut a, "Golf");
    assert!(
        matches!(&a.ui.dialog, Some(d @ Dialog::BookChange(f)) if d.is_alert() && matches!(f.ask, crate::pim_dialogs::BookAsk::Delete { contacts: 1, .. }))
    );
    assert!(a.session.pim["sample"].books.iter().any(|b| b.id == book), "not yet");
    click(&ctx, &mut a, "Delete");
    assert!(!a.session.pim["sample"].books.iter().any(|b| b.id == book) && a.session.find_person(&uid).is_none());
    // The account's own book: properties, never renamed or deleted.
    assert!(a.session.book_change("sample", Some(quatrelle_engine::model::pim::LOCAL)).is_err());
    click(&ctx, &mut a, "Address book properties");
    click(&ctx, &mut a, "Contacts");
    assert!(matches!(&a.ui.dialog, Some(Dialog::BookProperties { book, .. }) if book == quatrelle_engine::model::pim::LOCAL));
    let drawn = texts(&ctx, &mut a);
    assert!(has(&drawn, "Your own: new contacts go here") && has(&drawn, "Kept on this computer"), "{drawn:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// View: Company shows the List view under each company's heading, the other way round on
/// Reverse sort, by name again when picked again; Categories puts someone under each of theirs.
#[test]
fn people_view_tab_arranges_the_list_under_headings() {
    let (mut a, dir, ctx, uid) = people("ribbon-people-view", RibbonTab::View);
    let org = a.session.find_person(&uid).map(|p| p.card.org).unwrap();
    let drawn = texts(&ctx, &mut a);
    for shown in ["Categories", "Company", "Location", "Reverse sort", "Add columns", "Arrangement", "Folder pane", "Close all items"] {
        assert!(has(&drawn, shown), "{shown} is on View: {drawn:?}");
    }
    click(&ctx, &mut a, "Company");
    assert_eq!(
        (a.session.prefs.people_view, a.session.prefs.people_list.sort),
        (crate::people::PeopleView::Phone, Some(crate::people::Column::Company))
    );
    let n = a.session.people("").iter().filter(|p| p.card.org.eq_ignore_ascii_case(&org)).count();
    assert!(has(&texts(&ctx, &mut a), &format!("{org} ({n})")), "the company's heading");
    click(&ctx, &mut a, "Reverse sort");
    assert!(a.session.prefs.people_list.descending);
    click(&ctx, &mut a, "Company");
    assert_eq!(a.session.prefs.people_list.sort, None, "by name again");
    // Two categories: under both; none: first, under its own heading.
    a.run("contact.categorize", json!({"uid": uid, "category": "Golf"}));
    a.run("contact.categorize", json!({"uid": uid, "category": "Board"}));
    let everyone = a.session.people("");
    let list = crate::people::ListSettings { sort: Some(crate::people::Column::Categories), ..Default::default() };
    let rows = crate::people::views::arranged(&a.session, &everyone, &list);
    let heads: Vec<&str> = rows.iter().filter_map(|r| if let crate::people::views::Row::Head(h, _) = r { Some(h.as_str()) } else { None }).collect();
    assert_eq!(heads, ["No category", "Board", "Golf"], "{heads:?}");
    let shown = rows.iter().filter(|r| matches!(r, crate::people::views::Row::Person(p) if p.card.uid == uid)).count();
    assert_eq!(shown, 2, "under each of their categories");
    let _ = std::fs::remove_dir_all(dir);
}

/// Each of People's tabs fits a window 1320 and 1100 points wide, its last groups drawn compact.
#[test]
fn the_peoples_tabs_fit_a_narrow_window() {
    let (mut a, dir, ctx, _) = people("ribbon-people-fit", RibbonTab::Home);
    for tab in [RibbonTab::Home, RibbonTab::Folder, RibbonTab::View] {
        a.ui.tab = tab;
        for width in [1320.0, 1100.0] {
            for _ in 0..3 {
                frame_sized(&ctx, &mut a, vec![], egui::vec2(width, 800.0));
            }
            let f = crate::RibbonGroups::of(&a.ui, quatrelle_engine::Module::People, tab).cloned().unwrap_or_default();
            assert!(f.overflow <= 0.5, "{tab:?} at {width} px: {} px past the window", f.overflow);
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}
