// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: two contacts under one uid, each in an account's address book (one copied from a
//! server to another). What's picked, opened, changed, marked, moved or deleted is the one under
//! the pointer. Each account's is taken in turn: one of the two turns fails when the other's is.

use quatrelle_engine::model::vcard::{Card, Typed};

use super::super::calendar_menu::right_click_at;
use super::*;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);
const NAMES: [&str; 2] = ["Aaron Studio", "Aaron Lab"];

/// The sample's People, Aaron in its address book and in a second account's, under one uid: the
/// accounts, in the order of [`NAMES`].
fn twins(name: &str) -> (MailApp, std::path::PathBuf, egui::Context, [String; 2]) {
    let (mut a, dir) = app(name);
    let config = quatrelle_engine::model::AccountConfig { email: "aaron@lab.example".into(), ..Default::default() };
    let other = a.session.add_account(config, None).unwrap();
    let ids = ["sample".to_string(), other];
    for (at, id) in ids.iter().enumerate() {
        let emails = vec![Typed { value: ["aaron@studio.example", "aaron@lab.example"][at].into(), ..Default::default() }];
        let card = Card { uid: "aaron-1".into(), name: NAMES[at].into(), emails, ..Default::default() };
        a.session.create_card(Some(id), card).unwrap();
    }
    a.run("view.module", json!({"name": "people"}));
    a.session.prefs.people_view = crate::people::PeopleView::People;
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    for _ in 0..4 {
        frame(&ctx, &mut a, vec![]);
    }
    (a, dir, ctx, ids)
}

/// The card of the account `id`'s, as it is now.
fn theirs(a: &MailApp, id: &str) -> Option<Card> {
    a.session.pim[id].cards.iter().find(|c| c.card.name.starts_with("Aaron")).map(|c| c.card.clone())
}

fn click(ctx: &egui::Context, a: &mut MailApp, label: &str, times: usize) {
    let at = settled_text_at(ctx, a, label, SIZE).unwrap_or_else(|| panic!("{label} drawn"));
    click_at(ctx, a, at, times, SIZE);
    for _ in 0..3 {
        frame(ctx, a, vec![]);
    }
}

/// The names of those picked, as they're listed.
fn picked(a: &MailApp) -> Vec<String> {
    let people = crate::people::shown(&a.session, &a.ui);
    let picked = crate::people::picking::picked(&a.ui, &people);
    people.iter().filter(|p| picked.contains(&p.who)).map(|p| p.card.display()).collect()
}

/// A click picks one, and shows that one's card, with its account; its Delete button, once
/// answered, deletes it alone.
#[test]
fn the_contact_clicked_is_picked_shown_and_deleted_alone() {
    for at in [0, 1] {
        let (mut a, dir, ctx, ids) = twins(&format!("twins-pick-{at}"));
        let other = theirs(&a, &ids[1 - at]);
        click(&ctx, &mut a, NAMES[at], 1);
        assert_eq!(picked(&a), [NAMES[at]], "one row alone");
        let email = a.session.account(&ids[at]).unwrap().config.email.clone();
        assert!(settled_text_at(&ctx, &mut a, &format!("In the address book of {email}"), SIZE).is_some(), "{}'s card", NAMES[at]);
        let uid = a.ui.person.clone().unwrap();
        a.act(crate::Action::Dialog(Dialog::ConfirmDeleteContact { uid, name: NAMES[at].into() }));
        frame(&ctx, &mut a, vec![]);
        crate::tests::meetings::click_named(&ctx, &mut a, "Delete");
        frame(&ctx, &mut a, vec![]);
        assert_eq!((theirs(&a, &ids[at]), theirs(&a, &ids[1 - at])), (None, other), "{}", NAMES[at]);
        assert!(picked(&a).is_empty(), "the other isn't picked in its place");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Opened by a double click, each in a form of its own, and saved: the one opened is changed. Both
/// have their window at once.
#[test]
fn the_contact_opened_is_the_one_changed() {
    for at in [0, 1] {
        let (mut a, dir, ctx, ids) = twins(&format!("twins-form-{at}"));
        let other = theirs(&a, &ids[1 - at]);
        click(&ctx, &mut a, NAMES[at], 2);
        let Some(Dialog::Contact(f)) = a.ui.dialog.as_mut() else { panic!("their form: {:?}", a.ui.dialog) };
        assert_eq!(f.name, NAMES[at]);
        f.note = "Mixes on Fridays".into();
        let params = f.params();
        a.act(crate::Action::Submit("contact.update", params));
        assert!(a.ui.dialog.is_none(), "{:?}", a.ui.dialog);
        assert_eq!(theirs(&a, &ids[at]).unwrap().note, "Mixes on Fridays");
        assert_eq!(theirs(&a, &ids[1 - at]), other);
        // A window each.
        a.ui.own_windows = true;
        let people = crate::people::shown(&a.session, &a.ui);
        for p in people.iter().filter(|p| p.card.uid == "aaron-1") {
            a.act(crate::Action::PersonWindow { uid: p.who.clone(), people: false });
        }
        let names: Vec<&str> = a.ui.item_windows.iter().filter_map(|w| w.contact()).map(|f| f.name.as_str()).collect();
        assert!(NAMES.iter().all(|n| names.contains(n)) && names.len() == 2, "{names:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The ribbon marks and moves the one picked, which stays picked where it went.
#[test]
fn the_ribbon_acts_on_the_contact_picked() {
    for at in [0, 1] {
        let (mut a, dir, ctx, ids) = twins(&format!("twins-ribbon-{at}"));
        a.ui.tab = crate::RibbonTab::Home;
        let other = theirs(&a, &ids[1 - at]);
        let book = a.session.run("book.create", &json!({"account": ids[at], "name": "Golf club"})).unwrap()["book"].as_str().unwrap().to_string();
        click(&ctx, &mut a, NAMES[at], 1);
        click(&ctx, &mut a, "Private", 1);
        assert!(theirs(&a, &ids[at]).unwrap().private);
        let uid = a.ui.person.clone().unwrap();
        a.act(crate::Action::Dialog(Dialog::edit_contact(&uid, &theirs(&a, &ids[at]).unwrap())));
        a.act(crate::Action::Run("contact.move", crate::people::picking::about(&uid, json!({"account": ids[at], "book": book}))));
        assert!(a.session.pim[&ids[at]].cards.iter().any(|c| c.card.uid == "aaron-1" && c.book == book));
        assert_eq!(picked(&a), [NAMES[at]], "still the one picked");
        let Some(Dialog::Contact(f)) = a.ui.dialog.as_ref() else { panic!("their form") };
        let mut params = f.params();
        params["note"] = json!("After the move");
        a.act(crate::Action::Submit("contact.update", params));
        assert_eq!(theirs(&a, &ids[at]).unwrap().note, "After the move", "{:?}", a.ui.dialog);
        assert_eq!(theirs(&a, &ids[1 - at]), other);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Both picked, a contact group is made of the two, each by its own address.
#[test]
fn a_group_is_made_of_both() {
    let (mut a, dir, ctx, _) = twins("twins-group");
    click(&ctx, &mut a, NAMES[1], 1);
    let people = crate::people::shown(&a.session, &a.ui);
    let at = settled_text_at(&ctx, &mut a, NAMES[0], SIZE).unwrap();
    for pressed in [true, false] {
        let button = Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::SHIFT };
        frame(&ctx, &mut a, vec![Event::PointerMoved(at), Event::ModifiersChanged(Modifiers::SHIFT), button]);
    }
    frame(&ctx, &mut a, vec![Event::ModifiersChanged(Modifiers::NONE)]);
    assert_eq!(crate::people::picking::picked(&a.ui, &people).len(), 2);
    let menu = right_click_at(&ctx, &mut a, at, SIZE);
    assert!(menu.iter().any(|t| t == "New contact group…"), "{menu:?}");
    click(&ctx, &mut a, "New contact group…", 1);
    let Some(Dialog::Group(f)) = a.ui.dialog.as_ref() else { panic!("the group's window") };
    assert!(f.add.contains("aaron@studio.example") && f.add.contains("aaron@lab.example"), "{}", f.add);
    let _ = std::fs::remove_dir_all(dir);
}
