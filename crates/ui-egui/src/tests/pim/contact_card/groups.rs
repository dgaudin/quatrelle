// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: contact groups — made of the contacts picked, changed in their window, what changed
//! elsewhere not written over — and a message to one, which goes to nobody before they're shown.

use super::super::calendar_menu::right_click_at;
use super::*;
use crate::pim_dialogs::GroupForm;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);
const LOOK: &str = "You haven't seen the people of Team yet: they're in the field now. Look them over, then send again.";

fn uid(who: &str) -> String {
    format!("{who}@sample.quatrelle")
}

fn made(a: &mut MailApp, name: &str, members: &[&str]) -> String {
    a.session.run("group.create", &json!({"name": name, "members": members})).unwrap()["uid"].as_str().unwrap().to_string()
}

fn members(a: &mut MailApp, uid: &str) -> Vec<String> {
    a.session.group_people(uid).unwrap().rows.into_iter().map(|r| r.address).collect()
}

fn form(a: &mut MailApp) -> &mut GroupForm {
    match a.ui.dialog.as_mut() {
        Some(Dialog::Group(f)) => f,
        d => panic!("a contact group's window: {d:?}"),
    }
}

fn frames(ctx: &egui::Context, a: &mut MailApp, n: usize) {
    for _ in 0..n {
        frame(ctx, a, vec![]);
    }
}

fn click(ctx: &egui::Context, a: &mut MailApp, label: &str) {
    let at = settled_text_at(ctx, a, label, SIZE).unwrap_or_else(|| panic!("{label} drawn"));
    click_at(ctx, a, at, 1, SIZE);
    frames(ctx, a, 3);
}

/// Contacts picked with Ctrl and Shift, their right-click menu makes a group of them; Save
/// writes it, and it's the contact shown.
#[test]
fn a_group_is_made_of_the_contacts_picked() {
    let (mut a, dir) = app("group-of-picked");
    let ctx = egui::Context::default();
    a.run("view.module", json!({"name": "people"}));
    a.session.prefs.people_view = crate::people::PeopleView::People;
    frames(&ctx, &mut a, 4);
    let held = |ctx: &egui::Context, a: &mut MailApp, name: &str, modifiers: Modifiers| {
        let at = settled_text_at(ctx, a, name, SIZE).unwrap_or_else(|| panic!("{name} drawn"));
        for _ in 0..20 {
            frame(ctx, a, vec![]);
        }
        frame(ctx, a, vec![Event::PointerMoved(at), Event::ModifiersChanged(modifiers)]);
        for pressed in [true, false] {
            frame(ctx, a, vec![Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers }]);
        }
        frame(ctx, a, vec![Event::ModifiersChanged(Modifiers::NONE)]);
    };
    held(&ctx, &mut a, "Ana Exemple", Modifiers::NONE);
    held(&ctx, &mut a, "Zoe Park", Modifiers::COMMAND);
    let people = crate::people::shown(&a.session, &a.ui);
    let now = |a: &MailApp| -> Vec<String> {
        let picked = crate::people::picking::picked(&a.ui, &people);
        picked.iter().map(|who| people.iter().find(|p| p.who == *who).unwrap().card.uid.clone()).collect()
    };
    assert_eq!(now(&a), [uid("ana"), uid("zoe")]);
    held(&ctx, &mut a, "Zoe Park", Modifiers::COMMAND);
    assert_eq!(now(&a), [uid("ana")], "Ctrl again lets go");
    held(&ctx, &mut a, "Print Shop", Modifiers::SHIFT);
    assert_eq!(now(&a), [uid("ana"), uid("jun"), uid("print")], "Shift takes all those between");
    // A right-click on one of them keeps them; the menu makes the group.
    let at = settled_text_at(&ctx, &mut a, "Jun Watanabe", SIZE).expect("Jun in the list");
    let menu = right_click_at(&ctx, &mut a, at, SIZE);
    assert!(menu.iter().any(|t| t == "New contact group…"), "{menu:?}");
    click(&ctx, &mut a, "New contact group…");
    form(&mut a).name = "Mix".into();
    frames(&ctx, &mut a, 3);
    a.act(crate::Action::DialogOk);
    frames(&ctx, &mut a, 3);
    assert!(a.ui.dialog.is_none(), "saved: {:?}", a.ui.dialog);
    let group = a.ui.person.clone().expect("the group is shown");
    assert_eq!(members(&mut a, &group), ["ana@soundlab.example", "jun@studio.example", "orders@printshop.example"]);
    assert_eq!(now(&a), Vec::<String>::new(), "those picked are let go");
    let _ = std::fs::remove_dir_all(dir);
}

/// A group's window: a member taken out by its button, a person and another group added (its
/// people, once), the name and note changed; Cancel changes nothing.
#[test]
fn a_group_is_changed_in_its_window() {
    let (mut a, dir) = app("group-window");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let team = made(&mut a, "Team", &["Zoe Park <zoe@studio.example>", "Sam Okafor <sam@studio.example>"]);
    let mix = made(&mut a, "Mix", &["ana@soundlab.example", "zoe@studio.example"]);
    let open = |a: &mut MailApp| {
        let card = a.session.find_person(&team).unwrap().card.clone();
        a.act(crate::Action::Dialog(Dialog::edit_contact(&card.uid, &card)));
        frames(&ctx, a, 4);
    };
    open(&mut a);
    crate::tests::meetings::click_named(&ctx, &mut a, "Remove Sam Okafor");
    form(&mut a).name = "Studio".into();
    let cancel = settled_text_at(&ctx, &mut a, "Cancel", SIZE).unwrap();
    click_at(&ctx, &mut a, cancel, 1, SIZE);
    assert!(a.ui.dialog.is_none());
    assert_eq!(members(&mut a, &team), ["zoe@studio.example", "sam@studio.example"], "Cancel writes nothing");

    open(&mut a);
    crate::tests::meetings::click_named(&ctx, &mut a, "Remove Sam Okafor");
    assert!(text_at(&frame_shapes(&ctx, &mut a, vec![], SIZE), "Members: 1").is_some());
    let reference = quatrelle_engine::model::addr::group_ref(&a.session.kept_group(&mix).unwrap().who.item_id);
    let f = form(&mut a);
    (f.name, f.note, f.add) = ("Studio".into(), "Who mixes".into(), format!("Jun <jun@studio.example>; Mix <{reference}>"));
    frames(&ctx, &mut a, 2);
    a.act(crate::Action::DialogOk);
    frames(&ctx, &mut a, 4);
    assert!(a.ui.dialog.is_none(), "saved: {:?}", a.ui.dialog);
    assert_eq!(members(&mut a, &team), ["zoe@studio.example", "jun@studio.example", "ana@soundlab.example"]);
    let card = a.session.find_person(&team).unwrap().card.clone();
    assert_eq!((card.display().as_str(), card.note.as_str()), ("Studio", "Who mixes"));
    let _ = std::fs::remove_dir_all(dir);
}

/// Its window open while the group changes elsewhere: a member added there stays, a name changed
/// there and here is said before it's written over, and a group deleted isn't put back.
#[test]
fn a_change_made_elsewhere_isnt_written_over_by_the_window() {
    let (mut a, dir) = app("group-elsewhere");
    let ctx = egui::Context::default();
    let team = made(&mut a, "Team", &["zoe@studio.example"]);
    let card = a.session.find_person(&team).unwrap().card.clone();
    a.act(crate::Action::Dialog(Dialog::edit_contact(&card.uid, &card)));
    frames(&ctx, &mut a, 3);
    a.session.run("group.update", &json!({"uid": team, "note": "Theirs", "add": ["sam@studio.example"]})).unwrap();
    frames(&ctx, &mut a, 2);
    assert_eq!(form(&mut a).note, "Theirs", "the note not touched here is taken");
    form(&mut a).name = "Mine".into();
    a.session.run("group.update", &json!({"uid": team, "name": "Theirs"})).unwrap();
    frames(&ctx, &mut a, 2);
    a.act(crate::Action::DialogOk);
    frames(&ctx, &mut a, 2);
    assert!(form(&mut a).error.as_deref().is_some_and(|e| e.starts_with("It was changed since you opened it")), "said first");
    assert_eq!(a.session.find_person(&team).unwrap().card.display(), "Theirs", "not written over");
    a.act(crate::Action::DialogOk);
    frames(&ctx, &mut a, 2);
    assert!(a.ui.dialog.is_none(), "saved the second time: {:?}", a.ui.dialog);
    assert_eq!(a.session.find_person(&team).unwrap().card.display(), "Mine");
    assert_eq!(members(&mut a, &team), ["zoe@studio.example", "sam@studio.example"], "the member added there stays");
    let card = a.session.find_person(&team).unwrap().card.clone();
    a.act(crate::Action::Dialog(Dialog::edit_contact(&card.uid, &card)));
    frames(&ctx, &mut a, 2);
    a.session.run("contact.delete", &json!({"uid": team})).unwrap();
    form(&mut a).name = "Again".into();
    a.act(crate::Action::DialogOk);
    frames(&ctx, &mut a, 2);
    assert!(form(&mut a).error.as_deref().is_some_and(|e| e.starts_with("It was deleted since you opened it")));
    assert!(a.session.find_person(&team).is_none(), "not put back");
    let _ = std::fs::remove_dir_all(dir);
}

/// Picked, someone without an address isn't silently missing from the group.
#[test]
fn a_contact_without_an_address_is_named_not_dropped() {
    let (mut a, dir) = app("group-no-address");
    let bare = a.session.run("contact.create", &json!({"name": "Lou Sans"})).unwrap()["uid"].as_str().unwrap().to_string();
    let f = GroupForm::of(&a.session, &[bare, uid("zoe")]);
    assert_eq!(f.error.as_deref(), Some("Without an address, not added: Lou Sans"));
    assert_eq!(f.add.trim().trim_end_matches(';'), "Zoe Park <zoe@studio.example>");
    let _ = std::fs::remove_dir_all(dir);
}

/// A message to a group kept here: Send puts its people in the field and stops, whoever they
/// are now (one a server slipped in included); sent again, it goes to them.
#[test]
fn nobody_is_written_to_before_they_are_shown() {
    let (mut a, dir) = app("group-send");
    let ctx = egui::Context::default();
    let team = made(&mut a, "Team", &["zoe@studio.example"]);
    let reference = quatrelle_engine::model::addr::group_ref(&a.session.kept_group(&team).unwrap().who.item_id);
    a.run("mail.new", json!({}));
    a.run("compose.update", json!({"to": format!("Team <{reference}>; "), "subject": "Hello"}));
    frames(&ctx, &mut a, 2);
    a.session.run("group.update", &json!({"uid": team, "add": ["mallory@elsewhere.example"]})).unwrap();
    a.run("compose.send", json!({}));
    frames(&ctx, &mut a, 3);
    let c = a.session.compose.as_ref().expect("still being written");
    assert!(!c.sending, "nothing goes yet");
    assert!(c.to.contains("zoe@studio.example") && c.to.contains("mallory@elsewhere.example"), "{}", c.to);
    assert_eq!(a.ui.compose_alert.take().as_deref(), Some(LOOK));
    a.run("compose.send", json!({}));
    frames(&ctx, &mut a, 3);
    assert!(a.session.compose.as_ref().is_none_or(|c| c.sending), "sent once they were on screen: {:?}", a.ui.compose_alert);
    let _ = std::fs::remove_dir_all(dir);
}

/// A group whose name begins with an accent is among those of its letter, not after everyone.
#[test]
fn an_accented_name_is_under_its_letter() {
    let (mut a, dir) = app("group-accent");
    made(&mut a, "Équipe du film", &["zoe@studio.example"]);
    let names: Vec<String> = a.session.people("").iter().map(|p| p.card.display()).collect();
    let at = |n: &str| names.iter().position(|x| x == n).unwrap_or_else(|| panic!("{n}: {names:?}"));
    assert!(at("Ana Exemple") < at("Équipe du film") && at("Équipe du film") < at("Jun Watanabe"), "{names:?}");
    let ctx = egui::Context::default();
    a.run("view.module", json!({"name": "people"}));
    a.session.prefs.people_view = crate::people::PeopleView::People;
    frames(&ctx, &mut a, 4);
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    assert!(text_at(&shapes, "É").is_none() && text_at(&shapes, "E").is_some(), "its heading is E");
    let _ = std::fs::remove_dir_all(dir);
}

/// The window in every language's direction, light and dark, in a narrow window: its buttons and
/// members are drawn inside it.
#[test]
fn the_window_fits_narrow_and_right_to_left() {
    let (mut a, dir) = app("group-narrow");
    let ctx = egui::Context::default();
    let long = "A very long name of a member that no window of this width could ever show whole";
    let team = made(&mut a, "Team", &["zoe@studio.example", &format!("{long} <long.address.of.someone@studio.example>")]);
    for (language, dark, width) in [("en", false, 420.0), ("ar", true, 420.0), ("he", false, 900.0)] {
        a.ui.language = language.into();
        a.ui.dark = Some(dark);
        let card = a.session.find_person(&team).unwrap().card.clone();
        a.ui.dialog = Some(Dialog::edit_contact(&card.uid, &card));
        let size = egui::vec2(width, 700.0);
        for _ in 0..8 {
            frame_sized(&ctx, &mut a, vec![], size);
        }
        let shapes = frame_shapes(&ctx, &mut a, vec![], size);
        let at = text_at(&shapes, "zoe@studio.example").unwrap_or_else(|| panic!("{language}: the member drawn"));
        assert!(at.x > 0.0 && at.x < width, "{language}: {at:?}");
        let over = shapes.iter().any(|s| matches!(s, egui::Shape::Text(t) if t.galley.text() == long && t.pos.x + t.galley.size().x > width));
        assert!(!over, "{language}: cut short, not over the edge");
    }
    a.ui.language = "en".into();
    frames(&ctx, &mut a, 2);
    let _ = std::fs::remove_dir_all(dir);
}

/// The window, the group's card, and the ribbon, saved for someone to look at
/// (`QUATRELLE_GROUP=folder`): in English and French, light and dark, right to left, narrow.
#[test]
#[ignore = "writes pictures to look at"]
fn save_the_window_to_look_at() {
    use crate::tests::pictures::raster::Screen;
    let Some(folder) = std::env::var_os("QUATRELLE_GROUP").map(std::path::PathBuf::from) else { return };
    let shots = [
        ("en", false, 1280.0, "window"),
        ("fr", true, 1280.0, "new"),
        ("ar", false, 1000.0, "window"),
        ("fr", false, 460.0, "window"),
        ("fr", false, 1280.0, "card"),
    ];
    for (language, dark, width, what) in shots {
        let (mut a, dir) = app("group-look");
        let people = ["zoe@studio.example", "Sam Okafor <sam@studio.example>", "Ola Berg <ola@elsewhere.example>", "orders@printshop.example"];
        let team = made(&mut a, "Mix team", &people);
        a.session.run("group.update", &json!({"uid": team, "note": "Friday's mix"})).unwrap();
        (a.ui.language, a.ui.dark, a.ui.person) = (language.into(), Some(dark), Some(team.clone()));
        a.run("view.module", json!({"name": "people"}));
        a.session.prefs.people_view = crate::people::PeopleView::People;
        let card = a.session.find_person(&team).unwrap().card.clone();
        a.ui.dialog = match what {
            "window" => Some(Dialog::edit_contact(&card.uid, &card)),
            "new" => Some(Dialog::new_group(&a.session, &[uid("ana"), uid("jun"), team])),
            _ => None,
        };
        let ctx = egui::Context::default();
        let size = egui::vec2(width, 800.0);
        let mut screen = Screen::new(size, 1.0);
        for _ in 0..30 {
            screen.frame(&ctx, |ui| a.ui(ui));
        }
        let out = screen.frame(&ctx, |ui| a.ui(ui));
        let picture = screen.pixels(&ctx, out, egui::Rect::from_min_size(egui::Pos2::ZERO, size));
        picture.save_with_format(folder.join(format!("{language}-{what}-{width}.png")), image::ImageFormat::Png).unwrap();
        a.ui.language = "en".into();
        frame(&egui::Context::default(), &mut a, vec![]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
