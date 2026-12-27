// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the account and the address book an import goes to, picked in its question.

use quatrelle_engine::model::pim::{BookInfo, LOCAL, Pim};

use super::*;
use crate::Action;
use crate::dialogs::{FileHolds, FilePlace};

const CSV: &str = "First Name,Last Name,E-mail Address\r\nZoë,Łukasz,zoe.lukasz@example.com\r\n";
const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);

/// A second account with a book of its own and one it can only read; its id.
fn second(a: &mut MailApp) -> String {
    let config = quatrelle_engine::model::AccountConfig { email: "riley@home.example".into(), ..Default::default() };
    let id = a.session.add_account(config, None).unwrap();
    let mut p = Pim::default();
    let book = |id: &str, name: &str, read_only| BookInfo { id: id.into(), name: name.into(), read_only, ..Default::default() };
    p.books = vec![book(LOCAL, "Contacts", false), book("club", "Club", false), book("theirs", "Theirs", true)];
    a.session.pim.insert(id.clone(), p);
    id
}

fn asked(a: &MailApp) -> &FileHolds {
    match a.ui.dialog.as_ref() {
        Some(Dialog::AddFromFile(f)) => f,
        d => panic!("the question is open: {d:?}"),
    }
}

/// The question about the file, its list opened, and `name` clicked in it.
fn pick(ctx: &egui::Context, a: &mut MailApp, shown: &str, name: &str) {
    for label in [shown, name] {
        let at = settled_text_at(ctx, a, label, SIZE).unwrap_or_else(|| panic!("{label:?} is drawn"));
        click_at(ctx, a, at, 1, SIZE);
    }
}

#[test]
fn an_import_goes_to_the_account_picked() {
    let (mut a, dir) = app("import-into");
    let ctx = egui::Context::default();
    let home = second(&mut a);
    let path = dir.join("contacts.csv");
    std::fs::write(&path, CSV).unwrap();
    a.open_handed(&path.to_string_lossy());
    assert_eq!(asked(&a).to, FilePlace { account: "sample".into(), place: LOCAL.into() });
    let email = a.session.account("sample").unwrap().config.email.clone();
    let before = a.session.pim["sample"].cards.len();

    assert!(settled_text_at(&ctx, &mut a, "Address book", SIZE).is_some(), "what the list is");
    pick(&ctx, &mut a, &format!("Contacts ({email})"), "Club (riley@home.example)");
    assert_eq!(asked(&a).to, FilePlace { account: home.clone(), place: "club".into() });
    assert_eq!((asked(&a).count, asked(&a).into.as_str()), (1, "Club"));
    let at = settled_text_at(&ctx, &mut a, "Add", SIZE).unwrap();
    click_at(&ctx, &mut a, at, 1, SIZE);
    assert!(a.ui.dialog.is_none());
    assert_eq!(a.session.pim["sample"].cards.len(), before, "nobody in the first account");
    let there: Vec<_> = a.session.pim[&home].cards.iter().map(|c| (c.card.given.as_str(), c.book.as_str())).collect();
    assert_eq!(there, [("Zoë", "club")]);

    // Everyone there already: another account can still be picked.
    a.act(Action::FileInto(FilePlace::default()));
    assert!(a.ui.dialog.is_none(), "nothing asked, nothing opened");
    a.open_handed(&path.to_string_lossy());
    a.act(Action::FileInto(FilePlace { account: home.clone(), place: "club".into() }));
    assert_eq!((asked(&a).count, asked(&a).already), (0, 1));
    pick(&ctx, &mut a, "Club (riley@home.example)", &format!("Contacts ({email})"));
    assert_eq!((asked(&a).count, asked(&a).already, asked(&a).to.account.as_str()), (1, 0, "sample"));
    let _ = std::fs::remove_dir_all(dir);
}

/// One shared to be read only isn't offered, and one that went away leaves the question as it was.
#[test]
fn a_book_that_cant_be_written_isnt_offered_and_one_gone_changes_nothing() {
    let (mut a, dir) = app("import-into-refused");
    let ctx = egui::Context::default();
    let home = second(&mut a);
    let path = dir.join("contacts.csv");
    std::fs::write(&path, CSV).unwrap();
    a.open_handed(&path.to_string_lossy());
    let email = a.session.account("sample").unwrap().config.email.clone();
    let at = settled_text_at(&ctx, &mut a, &format!("Contacts ({email})"), SIZE).unwrap();
    click_at(&ctx, &mut a, at, 1, SIZE);
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    assert!(text_at(&shapes, "Club (riley@home.example)").is_some());
    assert!(!format!("{shapes:?}").contains("Theirs"), "one to be read only");
    let was = asked(&a).clone();
    for place in ["theirs", "nowhere"] {
        a.act(Action::FileInto(FilePlace { account: home.clone(), place: place.into() }));
        assert_eq!(asked(&a), &was, "{place}");
        assert!(a.session.notices.pop().is_some_and(|n| n.error), "{place}: said");
    }
    // A file picked in a browser keeps its bytes through it, refused or not.
    a.ui.dialog = None;
    a.open_picked_contacts("contacts.csv".into(), CSV.as_bytes().to_vec());
    a.act(Action::FileInto(FilePlace { account: home.clone(), place: "nowhere".into() }));
    assert!(asked(&a).picked.is_some() && asked(&a).to.account == "sample");
    a.act(Action::FileInto(FilePlace { account: home.clone(), place: "club".into() }));
    assert!(asked(&a).picked.is_some() && asked(&a).to.place == "club");
    let _ = std::fs::remove_dir_all(dir);
}

/// Imported from People with an address book chosen there, it starts out with that one.
#[test]
fn an_import_starts_with_the_address_book_chosen_in_people() {
    let (mut a, dir) = app("import-into-people");
    let home = second(&mut a);
    a.ui.people_book = Some((home.clone(), "club".into()));
    a.open_picked_contacts("contacts.csv".into(), CSV.as_bytes().to_vec());
    assert_eq!(asked(&a).to, FilePlace { account: home.clone(), place: "club".into() });
    a.ui.dialog = None;
    a.ui.people_book = Some((home, "theirs".into()));
    a.open_picked_contacts("contacts.csv".into(), CSV.as_bytes().to_vec());
    assert_eq!(asked(&a).to.account, "sample", "one that can't be added to");
    let _ = std::fs::remove_dir_all(dir);
}
