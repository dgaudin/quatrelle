// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: contacts brought in from a CSV or cards, ignored columns, repeat import, and the
//! scoped exports, CSV and `.vcf`.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use super::*;
use crate::{Action, FileAsk};

const CSV: &str = "First Name,Last Name,E-mail Address,Legacy ID\r\nZoë,Łukasz,zoe@example.com,42\r\n";

fn utf16le(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xff, 0xfe];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

fn tall() -> egui::Vec2 {
    egui::vec2(1280.0, 1600.0)
}

fn click_label(ctx: &egui::Context, a: &mut MailApp, label: &str, size: egui::Vec2) {
    let at = settled_text_at(ctx, a, label, size).unwrap_or_else(|| panic!("the {label:?} button is drawn"));
    click_at(ctx, a, at, 1, size);
}

/// The system's file dialogs, asked now and answered on a later frame.
#[derive(Default)]
struct Desk {
    asked: Vec<FileAsk>,
    answer: Option<Vec<PathBuf>>,
}

struct DeskServices(Rc<RefCell<Desk>>);

impl crate::Services for DeskServices {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }

    fn open_path(&mut self, _: &std::path::Path) -> Result<(), String> {
        Err("refused".into())
    }

    fn ask_file(&mut self, ask: FileAsk) -> bool {
        self.0.borrow_mut().asked.push(ask);
        true
    }

    fn take_file_answer(&mut self) -> Option<Vec<PathBuf>> {
        self.0.borrow_mut().answer.take()
    }
}

fn desk(a: &mut MailApp) -> Rc<RefCell<Desk>> {
    let desk = Rc::new(RefCell::new(Desk::default()));
    a.services = Box::new(DeskServices(Rc::clone(&desk)));
    desk
}

fn answer(desk: &Rc<RefCell<Desk>>, path: PathBuf) {
    desk.borrow_mut().answer = Some(vec![path]);
}

#[test]
fn native_csv_import_confirms_ignored_columns_and_sees_a_repeat() {
    let (mut a, dir) = app("csv-native-import");
    let ctx = egui::Context::default();
    let desk = desk(&mut a);
    let path = dir.join("contacts.CSV");
    std::fs::write(&path, utf16le(CSV)).unwrap();
    let before = a.session.people("").len();

    a.act(Action::Backstage(crate::backstage::Page::Open));
    click_label(&ctx, &mut a, "Import contacts", tall());
    assert_eq!(desk.borrow().asked.as_slice(), &[FileAsk::Contacts]);
    assert!(a.ui.dialog.is_none(), "the system dialog is still open");
    answer(&desk, path.clone());
    frame(&ctx, &mut a, vec![]);
    {
        let Some(Dialog::AddFromFile(f)) = a.ui.dialog.as_ref() else {
            panic!("the contacts confirmation is open: {:?}", a.ui.dialog);
        };
        assert!(!f.calendar);
        assert_eq!((f.count, f.already, f.unreadable), (1, 0, 0));
        assert_eq!(f.ignored, ["Legacy ID"]);
        assert_eq!(f.path, path.display().to_string());
        assert!(f.picked.is_none());
    }
    assert_eq!(a.session.people("").len(), before, "opening adds nobody");
    let shapes = frame_shapes(&ctx, &mut a, vec![], egui::vec2(1280.0, 800.0));
    assert!(text_at(&shapes, "Ignored columns: Legacy ID").is_some(), "the ignored column is shown");

    click_label(&ctx, &mut a, "Add", egui::vec2(1280.0, 800.0));
    assert!(a.ui.dialog.is_none());
    assert_eq!(a.session.people("").len(), before + 1);
    let added = a.session.people("").into_iter().find(|person| person.card.given == "Zoë").expect("the UTF-16 contact");
    assert_eq!(added.card.family, "Łukasz");

    a.act(Action::ImportContacts);
    answer(&desk, path);
    frame(&ctx, &mut a, vec![]);
    let Some(Dialog::AddFromFile(f)) = a.ui.dialog.as_ref() else {
        panic!("the repeat asks again: {:?}", a.ui.dialog);
    };
    assert_eq!((f.count, f.already), (0, 1), "the same row is already there");
    assert_eq!(a.session.people("").len(), before + 1, "the repeat adds nobody");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn native_csv_export_keeps_the_buttons_scope_while_the_dialog_is_open() {
    let (mut a, dir) = app("csv-native-export");
    let ctx = egui::Context::default();
    let desk = desk(&mut a);
    let before = a.session.people("").len();
    a.run("view.people", json!({}));
    a.ui.people_query = "Zoe Park".into();
    a.ui.people_book = Some(("sample".into(), quatrelle_engine::model::pim::LOCAL.into()));

    a.act(Action::Backstage(crate::backstage::Page::Open));
    click_label(&ctx, &mut a, "Export contacts (CSV)", tall());
    assert!(matches!(desk.borrow().asked.as_slice(), [FileAsk::Save(name)] if name == "contacts.csv"));
    // The view changes while the system's Save dialog is open; the click's scope must not.
    a.ui.people_query = "Sam Okafor".into();
    a.ui.people_book = None;
    let path = dir.join("people.csv");
    answer(&desk, path.clone());
    frame(&ctx, &mut a, vec![]);

    assert_eq!(desk.borrow().asked.len(), 1, "the answer does not open another dialog");
    let bytes = std::fs::read(path).unwrap();
    assert!(bytes.starts_with(&[0xef, 0xbb, 0xbf]), "UTF-8 with its mark");
    let read = quatrelle_engine::model::vcard::csv::read(&bytes).expect("the export reads back");
    assert_eq!(read.cards.len(), 1, "only the clicked search and book: {:?}", read.cards);
    assert_eq!(read.cards.first().map(|card| card.display()), Some("Zoe Park".into()));
    assert!(!String::from_utf8_lossy(&bytes).contains("Sam Okafor"));
    assert_eq!(a.session.people("").len(), before, "export changes no contact");
    let _ = std::fs::remove_dir_all(dir);
}

/// A search left in People doesn't make a part pass for everyone when the File page is opened from
/// another view; an address book chosen there does count, and is said, before and after.
#[test]
fn an_export_says_how_many_and_a_search_left_behind_is_not_applied() {
    let (mut a, dir) = app("csv-left-behind");
    let ctx = egui::Context::default();
    let desk = desk(&mut a);
    let everyone = a.session.people("").len();
    assert!(everyone > 2);
    a.run("view.people", json!({}));
    a.ui.people_query = "Zoe Park".into();
    a.run("view.module", json!({"name": "mail"}));
    let export = |a: &mut MailApp, said: &str, button: &str, file: &str| {
        a.act(Action::Backstage(crate::backstage::Page::Open));
        let there = settled_text_at(&ctx, a, said, tall());
        let drawn = frame_shapes(&ctx, a, vec![], tall())
            .into_iter()
            .filter_map(|s| if let egui::Shape::Text(t) = s { Some(t.galley.text().to_string()) } else { None });
        assert!(there.is_some(), "{said:?} before it's written, in {:?}", drawn.filter(|t| t.starts_with("Contacts")).collect::<Vec<_>>());
        click_label(&ctx, a, button, tall());
        a.session.notices.clear();
        let path = dir.join(file);
        answer(&desk, path.clone());
        frame(&ctx, a, vec![]);
        let notice = a.session.notices.first().map(|n| n.text.clone()).unwrap_or_default();
        (notice.replace(&path.display().to_string(), file), std::fs::read(path).unwrap())
    };
    for (button, file) in [("Export contacts (CSV)", "all.csv"), ("Export contacts (.vcf)", "all.vcf")] {
        let (notice, _) = export(&mut a, &format!("Contacts to export: {everyone}."), button, file);
        assert_eq!(notice, format!("Contacts written to {file}: {everyone}."));
    }
    // The book chosen, one of two; the search when People is the view behind the page.
    let books = &mut a.session.pim_mut("sample").books;
    books.push(quatrelle_engine::model::pim::BookInfo { id: "club".into(), name: "Rowing club".into(), ..Default::default() });
    let ana = quatrelle_engine::model::vcard::Card { uid: "ana-8a".into(), name: "Ana 8a".into(), ..Default::default() };
    let ana = quatrelle_engine::model::pim::StoredCard { book: "club".into(), card: ana, ..Default::default() };
    a.session.pim_mut("sample").cards.push(ana);
    a.session.pim_revision += 1;
    a.ui.people_book = Some(("sample".into(), "club".into()));
    let club = "Only those of the address book Rowing club.";
    let (notice, bytes) = export(&mut a, &format!("Contacts to export: 1. {club}"), "Export contacts (CSV)", "club.csv");
    assert_eq!(notice, format!("Contacts written to club.csv: 1. {club}"));
    assert!(String::from_utf8_lossy(&bytes).contains("Ana 8a"));
    a.run("view.people", json!({}));
    a.ui.people_query = "8a".into();
    let both = format!("Only those the search “8a” finds. {club}");
    assert_eq!(
        export(&mut a, &format!("Contacts to export: 1. {both}"), "Export contacts (.vcf)", "club.vcf").0,
        format!("Contacts written to club.vcf: 1. {both}")
    );
    // A book that's gone is no reason to export nobody.
    a.ui.people_query.clear();
    a.ui.people_book = Some(("sample".into(), "gone".into()));
    let (notice, _) = export(&mut a, &format!("Contacts to export: {}.", everyone + 1), "Export contacts (CSV)", "gone.csv");
    assert_eq!(notice, format!("Contacts written to gone.csv: {}.", everyone + 1));
    let _ = std::fs::remove_dir_all(dir);
}

/// The export says what a CSV can't hold: a contact with a picture, and a contact group; and
/// says nothing more when it holds everything.
#[test]
fn an_export_says_what_it_leaves_out() {
    let (mut a, dir) = app("csv-left-out");
    let ctx = egui::Context::default();
    let desk = desk(&mut a);
    a.session.run("contact.create", &json!({"name": "Ana 5e1", "emails": ["ana@example.com"]})).unwrap();
    a.session.run("contact.create", &json!({"name": "Ben 5e1", "ims": ["ben@chat.example"]})).unwrap();
    a.session.run("group.create", &json!({"name": "Atelier 5e1", "members": ["ana@example.com"]})).unwrap();
    frame(&ctx, &mut a, vec![]);
    let export = |a: &mut MailApp, query: &str| {
        a.session.notices.clear();
        a.act(Action::ExportContactsCsv(crate::ContactsScope { query: query.into(), book: None }));
        answer(&desk, dir.join("people.csv"));
        frame(&ctx, a, vec![]);
        a.session.notices.iter().map(|n| n.text.clone()).collect::<Vec<_>>()
    };
    let said = export(&mut a, "5e1");
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said[0].starts_with("Contacts written to ") && said[0].contains("people.csv: 2. Only those the search “5e1” finds."), "{said:?}");
    assert!(said[1].contains("can hold") && said[1].contains(": 1. ") && said[1].ends_with("Contact groups left out: 1."), "{said:?}");
    assert!(said[1].contains(".vcf"), "and where everything is kept: {said:?}");
    assert_eq!(export(&mut a, "Ana 5e1").len(), 1, "saved, and nothing left out");
    let _ = std::fs::remove_dir_all(dir);
}

/// The same people as one file of cards: asked where, saved with everything, and read back by
/// the same Import; a group that can't be whole is said.
#[test]
fn a_card_file_goes_out_and_comes_back() {
    let (mut a, dir) = app("vcf-out-and-back");
    let ctx = egui::Context::default();
    let desk = desk(&mut a);
    a.session.run("contact.create", &json!({"name": "Ana 6f2", "emails": ["ana6f2@example.com"], "ims": ["ana@chat.example"]})).unwrap();
    let bare = a.session.run("contact.create", &json!({"name": "Ben 6f2", "phones": ["02 40"]})).unwrap();
    a.session.run("group.create", &json!({"name": "Atelier 6f2", "members": ["cleo@example.com"]})).unwrap();
    a.run("view.people", json!({}));
    a.ui.people_query = "6f2".into();
    a.act(Action::Backstage(crate::backstage::Page::Open));
    click_label(&ctx, &mut a, "Export contacts (.vcf)", tall());
    assert!(matches!(desk.borrow().asked.as_slice(), [FileAsk::Save(name)] if name == "contacts.vcf"));
    let path = dir.join("people.vcf");
    answer(&desk, path.clone());
    a.session.notices.clear();
    frame(&ctx, &mut a, vec![]);
    let said: Vec<_> = a.session.notices.iter().map(|n| n.text.clone()).collect();
    assert!(said.len() == 1 && said[0].contains("people.vcf: 3. "), "how many went out, the group too, and nothing is left out: {said:?}");

    a.session.run("contact.delete", &json!({"uid": bare["uid"]})).unwrap();
    a.act(Action::ImportContacts);
    answer(&desk, path);
    frame(&ctx, &mut a, vec![]);
    let Some(Dialog::AddFromFile(f)) = a.ui.dialog.as_ref() else { panic!("asked first: {:?}", a.ui.dialog) };
    assert_eq!((f.count, f.already, f.unreadable), (1, 2, 0));
    click_label(&ctx, &mut a, "Add", egui::vec2(1280.0, 800.0));
    assert_eq!(a.session.people("6f2").len(), 3);
    let _ = std::fs::remove_dir_all(dir);
}

/// In the browser, the same file is downloaded, and one picked is read.
#[test]
fn the_browser_downloads_and_reads_a_card_file() {
    let store = Store::memory();
    sample::seed_if_empty(&store, NOW).unwrap();
    let session = Session::open(Some(store), Clock::new(NOW, 0));
    let mut web = WebLike::default();
    let card = "BEGIN:VCARD\r\nFN:Ina 6f3\r\nEMAIL:ina6f3@example.com\r\nIMPP:xmpp:ina@chat.example\r\nEND:VCARD\r\n";
    web.picked.push(("contacts".into(), "one.vcf".into(), card.as_bytes().to_vec()));
    let downloads = Rc::clone(&web.csv_downloads);
    let mut a = MailApp::new(session, Box::new(NullBackend), Box::new(web));
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    click_label(&ctx, &mut a, "Add", egui::vec2(1280.0, 800.0));
    assert_eq!(a.session.people("6f3").len(), 1);
    a.act(Action::ExportContactsVcf(crate::ContactsScope { query: "6f3".into(), book: None }));
    let got = downloads.borrow().clone();
    assert_eq!(got.first().map(|(name, _)| name.as_str()), Some("contacts.vcf"));
    let back = quatrelle_engine::model::vcard::parse(&String::from_utf8_lossy(&got[0].1));
    assert_eq!((back.len(), back[0].name.as_str(), back[0].ims.len()), (1, "Ina 6f3", 1));
}

/// A file with more people than go in at once says to open it again.
#[test]
fn a_big_file_says_to_open_it_again() {
    let (mut a, dir) = app("csv-big");
    let ctx = egui::Context::default();
    let mut text = String::from("Display Name,E-mail Address\r\n");
    for n in 0..=quatrelle_engine::MAX_FILE_CARDS {
        text.push_str(&format!("Bulk {n},bulk{n}@example.com\r\n"));
    }
    let path = dir.join("big.csv");
    std::fs::write(&path, text).unwrap();
    a.open_handed(&path.display().to_string());
    let size = egui::vec2(1280.0, 800.0);
    assert!(settled_text_at(&ctx, &mut a, "Open the file again afterwards to add them.", size).is_some());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn browser_csv_import_keeps_bytes_and_export_downloads_the_displayed_scope() {
    let store = Store::memory();
    sample::seed_if_empty(&store, NOW).unwrap();
    let session = Session::open(Some(store), Clock::new(NOW, 0));
    let web = WebLike { csv_picked: utf16le(CSV), ..Default::default() };
    let (asked, downloads) = (Rc::clone(&web.asked), Rc::clone(&web.csv_downloads));
    let mut a = MailApp::new(session, Box::new(NullBackend), Box::new(web));
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let before = a.session.people("").len();

    a.act(Action::ImportContacts);
    assert_eq!(asked.borrow().as_slice(), ["contacts"]);
    assert!(a.ui.dialog.is_none(), "the browser answers on a later frame");
    frame(&ctx, &mut a, vec![]);
    {
        let Some(Dialog::AddFromFile(f)) = a.ui.dialog.as_ref() else {
            panic!("the picked CSV asks: {:?}", a.ui.dialog);
        };
        assert_eq!(f.count, 1);
        assert_eq!(f.ignored, ["Legacy ID"]);
        assert_eq!(f.path, "");
        assert_eq!(f.picked.as_deref(), Some(utf16le(CSV).as_slice()));
    }
    assert_eq!(a.session.people("").len(), before, "the picked preview adds nobody");
    click_label(&ctx, &mut a, "Add", egui::vec2(1280.0, 800.0));
    assert_eq!(a.session.people("").len(), before + 1);
    assert!(a.session.people("").iter().any(|person| person.card.given == "Zoë" && person.card.family == "Łukasz"));

    a.run("view.people", json!({}));
    a.ui.people_query = "Łukasz".into();
    a.ui.people_book = Some(("sample".into(), quatrelle_engine::model::pim::LOCAL.into()));
    a.act(Action::Backstage(crate::backstage::Page::Open));
    click_label(&ctx, &mut a, "Export contacts (CSV)", tall());
    let got = downloads.borrow().clone();
    assert_eq!(got.len(), 1, "one browser download, with no native Save dialog: {:?}", got.iter().map(|(name, _)| name).collect::<Vec<_>>());
    assert_eq!(got.first().map(|(name, _)| name.as_str()), Some("contacts.csv"));
    let bytes = got.first().map(|(_, bytes)| bytes.as_slice()).unwrap_or_default();
    let read = quatrelle_engine::model::vcard::csv::read(bytes).expect("the downloaded CSV reads back");
    assert_eq!(read.cards.len(), 1);
    assert_eq!(read.cards.first().map(|card| card.display()), Some("Zoë Łukasz".into()));
    assert_eq!(asked.borrow().as_slice(), ["contacts"], "export asks for no file");
    let said = a.session.notices.last().map(|notice| notice.text.clone()).unwrap_or_default();
    assert!(said.starts_with("Contacts written to contacts.csv: 1. Only those the search “Łukasz” finds. Only those of the address book "), "{said}");
}

#[test]
fn a_second_browser_pick_cannot_replace_the_open_confirmation() {
    let store = Store::memory();
    sample::seed_if_empty(&store, NOW).unwrap();
    let session = Session::open(Some(store), Clock::new(NOW, 0));
    let first = utf16le(CSV);
    let mut web = WebLike::default();
    web.picked.push(("contacts".into(), "first.csv".into(), first.clone()));
    web.picked.push(("contacts".into(), "second.csv".into(), b"Display Name,E-mail Address\r\nSecond Person,second@example.com\r\n".to_vec()));
    let mut a = MailApp::new(session, Box::new(NullBackend), Box::new(web));
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    {
        let Some(Dialog::AddFromFile(f)) = a.ui.dialog.as_ref() else {
            panic!("the first confirmation stays open: {:?}", a.ui.dialog);
        };
        assert_eq!(f.name, "first.csv");
        assert_eq!(f.picked.as_deref(), Some(first.as_slice()));
    }
    assert_eq!(a.session.notices.last().map(|notice| notice.text.as_str()), Some("Finish or close the dialog open in the main window first."));
    click_label(&ctx, &mut a, "Add", egui::vec2(1280.0, 800.0));
    assert!(a.session.people("").iter().any(|person| person.card.given == "Zoë"));
    assert!(!a.session.people("").iter().any(|person| person.card.display() == "Second Person"), "the second pick was not added");
}

#[test]
fn ignored_columns_are_bounded_and_cannot_reverse_the_confirmation() {
    let mut columns = vec![json!("Legacy\u{202e}\nID"), json!("x".repeat(200))];
    columns.extend((0..300).map(|n| json!(format!("Column {n}"))));
    let held = crate::dialogs::FileHolds::from_answer(&json!({"ignored": columns}));
    assert_eq!(held.ignored.len(), 256);
    assert_eq!(held.ignored.first().map(String::as_str), Some("LegacyID"));
    assert_eq!(held.ignored.get(1).map(|column| column.chars().count()), Some(160));
}

#[test]
fn browser_csv_size_cap_is_checked_before_it_is_read() {
    let store = Store::memory();
    sample::seed_if_empty(&store, NOW).unwrap();
    let session = Session::open(Some(store), Clock::new(NOW, 0));
    let mut web = WebLike::default();
    web.picked.push(("contacts-too-big".into(), "huge.csv".into(), Vec::new()));
    let mut a = MailApp::new(session, Box::new(NullBackend), Box::new(web));
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    let before = a.session.people("").len();
    assert!(a.ui.dialog.is_none());
    assert_eq!(a.session.notices.last().map(|notice| notice.text.as_str()), Some("This file is too big to import"));

    a.open_picked_contacts("huge.csv".into(), vec![0; quatrelle_engine::model::vcard::csv::MAX_INPUT_BYTES + 1]);
    assert!(a.ui.dialog.is_none(), "an over-cap pick is refused before it is read");
    assert_eq!(a.session.people("").len(), before);
    assert_eq!(a.session.notices.last().map(|notice| notice.text.as_str()), Some("This file is too big to import"));
}

/// Paint the two new screens for a person to inspect (`QUATRELLE_CSV_SHOTS` names their folder).
#[test]
#[ignore = "writes pictures to look at"]
fn save_csv_screens_to_look_at() {
    use crate::tests::pictures::raster::Screen;

    fn save(ctx: &egui::Context, screen: &mut Screen, a: &mut MailApp, size: egui::Vec2, path: PathBuf) {
        for _ in 0..30 {
            screen.frame(ctx, |ui| a.ui(ui));
        }
        let out = screen.frame(ctx, |ui| a.ui(ui));
        let image = screen.pixels(ctx, out, egui::Rect::from_min_size(egui::Pos2::ZERO, size));
        image.save_with_format(path, image::ImageFormat::Png).unwrap();
    }

    let Some(folder) = std::env::var_os("QUATRELLE_CSV_SHOTS").map(PathBuf::from) else { return };
    std::fs::create_dir_all(&folder).unwrap();
    let (mut a, dir) = app("csv-screens");
    let ctx = egui::Context::default();
    let size = egui::vec2(1280.0, 800.0);
    let mut screen = Screen::new(size, 1.0);
    a.ui.dark = Some(false);
    // The searched part of one address book: what an export says before it's written.
    a.run("view.people", json!({}));
    a.ui.people_query = "Zoe".into();
    a.ui.people_book = Some(("sample".into(), quatrelle_engine::model::pim::LOCAL.into()));
    a.act(Action::Backstage(crate::backstage::Page::Open));
    save(&ctx, &mut screen, &mut a, size, folder.join("open-export.png"));

    a.ui.backstage = None;
    let path = dir.join("contacts.csv");
    std::fs::write(&path, CSV.as_bytes()).unwrap();
    a.open_handed(&path.display().to_string());
    save(&ctx, &mut screen, &mut a, size, folder.join("import-confirmation.png"));
    let _ = std::fs::remove_dir_all(dir);
}
