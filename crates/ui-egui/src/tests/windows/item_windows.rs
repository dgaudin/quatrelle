// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: contacts, tasks and people's cards in windows of their own, as Outlook opens them:
//! several at once, the same one brought forward, titled by what they hold; Save saying when the
//! item was changed or deleted elsewhere instead of putting it back; a contact's picture going to
//! the form that asked; the dialogs they ask for waiting for the main window's; and where windows
//! are drawn inside the main one (the browser), the dialog or the pane as before.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use super::*;
use crate::Action;
use crate::app::WindowItem;
use crate::pim_dialogs::ContactForm;

/// A context that gives the windows of their own a window each, as the app on a desktop does.
fn desktop() -> egui::Context {
    let ctx = egui::Context::default();
    ctx.set_embed_viewports(false);
    ctx
}

/// The first `n` contacts of the sample that can be changed.
fn editable(a: &MailApp, n: usize) -> Vec<quatrelle_engine::model::vcard::Card> {
    let cards: Vec<_> = a.session.people("").into_iter().filter(|p| !a.session.person_read_only(&p.card.uid)).map(|p| p.card).take(n).collect();
    assert_eq!(cards.len(), n, "the sample has {n} contacts to change");
    cards
}

/// The contact's form in the window `w`.
fn form(a: &mut MailApp, w: u64) -> &mut ContactForm {
    match a.ui.item_windows.iter_mut().find(|x| x.id == w).map(|x| &mut x.item) {
        Some(WindowItem::Contact(f)) => f,
        _ => panic!("window {w} holds a contact"),
    }
}

/// The windows' numbers, in order.
fn windows(a: &MailApp) -> Vec<u64> {
    a.ui.item_windows.iter().map(|w| w.id).collect()
}

/// The texts among `shapes`, each group taken apart.
fn texts_of(shapes: impl IntoIterator<Item = egui::Shape>, out: &mut Vec<String>) {
    for s in shapes {
        match s {
            egui::Shape::Vec(v) => texts_of(v, out),
            egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
            _ => {}
        }
    }
}

/// Frames run as on a desktop, each window of its own drawn by a renderer as the app's: the
/// titles the windows were given, and the texts they drew. At the last frame, each window is
/// asked to close when `close` (its title bar's button).
fn drawn_apart(a: &mut MailApp, frames: usize, close: bool) -> (Vec<String>, Vec<String>) {
    drawn_apart_with(a, frames, close, false)
}

/// [`drawn_apart`], Tab pressed in each window at the first frame when `tab` (the cursor put in
/// its first box).
fn drawn_apart_with(a: &mut MailApp, frames: usize, close: bool, tab: bool) -> (Vec<String>, Vec<String>) {
    let titles = Rc::new(RefCell::new(Vec::new()));
    let texts = Rc::new(RefCell::new(Vec::new()));
    let closing = Rc::new(std::cell::Cell::new(false));
    let tabbing = Rc::new(std::cell::Cell::new(false));
    let (seen, drew, asked, pressed) = (titles.clone(), texts.clone(), closing.clone(), tabbing.clone());
    egui::Context::set_immediate_viewport_renderer(move |ctx, mut viewport| {
        seen.borrow_mut().extend(viewport.builder.title.clone());
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let info = egui::ViewportInfo { events: if asked.get() { vec![egui::ViewportEvent::Close] } else { Vec::new() }, ..Default::default() };
        let key = egui::Event::Key { key: egui::Key::Tab, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        let mut out = ctx.run_ui(
            RawInput {
                viewport_id: viewport.ids.this,
                viewports: std::iter::once((viewport.ids.this, info)).collect(),
                screen_rect: Some(screen),
                events: if pressed.get() { vec![key] } else { Vec::new() },
                ..Default::default()
            },
            |ui| {
                (viewport.viewport_ui_cb)(ui);
            },
        );
        out.textures_delta.clear();
        texts_of(out.shapes.into_iter().map(|c| c.shape), &mut drew.borrow_mut());
    });
    let ctx = desktop();
    for n in 0..frames {
        closing.set(close && n + 1 == frames);
        tabbing.set(tab && n == 0);
        frame(&ctx, a, vec![]);
    }
    (titles.take(), texts.take())
}

/// Outlook opens each contact in a window of its own: two opened give two windows, the main
/// window's dialog left as it was; the same contact opened again brings its window forward (no
/// second one, what's typed there kept); a form put in the main window's dialog directly goes to a
/// window too. Each window is titled by the contact's name. Where windows are drawn inside the
/// main one (the browser), the form stays the main window's dialog.
#[test]
fn contacts_open_in_windows_of_their_own_several_at_once() {
    let (mut a, dir) = app("item-windows-contacts");
    let ctx = desktop();
    frame(&ctx, &mut a, vec![]);
    let cards = editable(&a, 2);
    a.ui.dialog = Some(Dialog::add_account_with("zoe@studio.example", false));
    for c in &cards {
        a.act(Action::Dialog(Dialog::edit_contact(&c.uid, c)));
    }
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.ui.item_windows.len(), 2, "a window each");
    assert!(matches!(a.ui.dialog, Some(Dialog::AddAccount(_))), "the main window's dialog stays");
    let first = windows(&a)[0];
    form(&mut a, first).note = "typed here".into();
    a.act(Action::Dialog(Dialog::edit_contact(&cards[0].uid, &cards[0])));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(windows(&a).len(), 2, "the same contact's window, not a second one");
    assert_eq!(form(&mut a, first).note, "typed here", "what was typed there kept");
    a.ui.dialog = Some(Dialog::new_contact());
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.ui.item_windows.len(), 3, "a new contact in its window");
    assert!(a.ui.dialog.is_none());

    let names: Vec<String> = cards.iter().map(|c| c.display()).collect();
    let (titles, _) = drawn_apart(&mut a, 2, false);
    for name in &names {
        assert!(titles.iter().any(|t| *t == format!("{name} – Contact")), "{name}'s window titled: {titles:?}");
    }
    assert!(titles.iter().any(|t| t == "Untitled – Contact"), "{titles:?}");

    // Inside the main window: the main window's dialog, as before.
    let (mut b, dir_b) = app("item-windows-contacts-page");
    let page = egui::Context::default();
    frame(&page, &mut b, vec![]);
    b.act(Action::Dialog(Dialog::edit_contact(&cards[0].uid, &cards[0])));
    frame(&page, &mut b, vec![]);
    assert!(matches!(b.ui.dialog, Some(Dialog::Contact(_))), "a dialog in the page");
    assert!(b.ui.item_windows.is_empty());
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(dir_b);
}

/// Save in a contact's window writes the card and closes the window; refused, it says why and
/// stays. A card changed elsewhere since the window opened (a sync) isn't put back as it was:
/// Save says so once, and Save again keeps what's in the window. One deleted meanwhile isn't
/// made again: Save says it was deleted, the window stays to copy from. The main window's
/// dialog (the browser's) says the same.
#[test]
fn save_in_a_contacts_window_says_what_changed_elsewhere() {
    let (mut a, dir) = app("item-windows-save");
    let ctx = desktop();
    frame(&ctx, &mut a, vec![]);
    let cards = editable(&a, 3);
    for c in &cards {
        a.act(Action::Dialog(Dialog::edit_contact(&c.uid, c)));
    }
    frame(&ctx, &mut a, vec![]);
    let [saved, changed, deleted] = windows(&a)[..] else { panic!("three windows") };
    let card = |a: &MailApp, uid: &str| a.session.find_person(uid).map(|p| p.card);

    // Saved: written, its window closed, the others left open.
    form(&mut a, saved).org = "Saved Ltd".into();
    let p = form(&mut a, saved).params();
    a.act(Action::ForItem(saved, Box::new(Action::Submit("contact.update", p))));
    assert_eq!(card(&a, &cards[0].uid).map(|c| c.org), Some("Saved Ltd".into()));
    assert_eq!(windows(&a), vec![changed, deleted], "its window closed");

    // Changed elsewhere: said, not put back; Save again keeps the window's.
    let mut elsewhere = ContactForm::edit(&cards[1].uid, &cards[1]);
    elsewhere.org = "Changed elsewhere".into();
    a.run("contact.update", elsewhere.params());
    form(&mut a, changed).title = "Typed in the window".into();
    let p = form(&mut a, changed).params();
    a.act(Action::ForItem(changed, Box::new(Action::Submit("contact.update", p.clone()))));
    assert_eq!(card(&a, &cards[1].uid).map(|c| c.org), Some("Changed elsewhere".into()), "not put back");
    assert_eq!(form(&mut a, changed).error.as_deref(), Some("It was changed since you opened it. Save again to keep what's here instead."));
    assert!(windows(&a).contains(&changed), "the window stays");
    a.act(Action::ForItem(changed, Box::new(Action::Submit("contact.update", p))));
    let now = card(&a, &cards[1].uid).expect("the card");
    assert_eq!((now.title.as_str(), now.org.as_str()), ("Typed in the window", cards[1].org.as_str()), "the window's kept");
    assert!(!windows(&a).contains(&changed));

    // Deleted elsewhere: said, not made again, the window open.
    a.run("contact.delete", json!({"uid": cards[2].uid}));
    let p = form(&mut a, deleted).params();
    a.act(Action::ForItem(deleted, Box::new(Action::Submit("contact.update", p.clone()))));
    a.act(Action::ForItem(deleted, Box::new(Action::Submit("contact.update", p))));
    assert!(card(&a, &cards[2].uid).is_none(), "not made again");
    assert_eq!(form(&mut a, deleted).error.as_deref(), Some("It was deleted since you opened it. Copy what you need, then close it."));

    // The main window's dialog says the same.
    let (mut b, dir_b) = app("item-windows-save-page");
    let page = egui::Context::default();
    frame(&page, &mut b, vec![]);
    b.act(Action::Dialog(Dialog::edit_contact(&cards[1].uid, &cards[1])));
    let mut elsewhere = ContactForm::edit(&cards[1].uid, &cards[1]);
    elsewhere.org = "Changed elsewhere".into();
    b.run("contact.update", elsewhere.params());
    let Some(Dialog::Contact(f)) = b.ui.dialog.as_ref() else { panic!("the dialog") };
    let p = f.params();
    b.act(Action::Submit("contact.update", p));
    assert_eq!(b.session.find_person(&cards[1].uid).map(|p| p.card.org), Some("Changed elsewhere".into()), "not put back");
    assert!(matches!(&b.ui.dialog, Some(Dialog::Contact(f)) if f.error.as_deref().is_some_and(|e| e.starts_with("It was changed"))));
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(dir_b);
}

/// Services that answer the system's file dialog with `file`, and hold the pictures lane's work.
struct PicksFile {
    file: PathBuf,
    asked: bool,
    held: Arc<Mutex<Vec<crate::Work>>>,
}

impl crate::Services for PicksFile {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    fn open_path(&mut self, _: &std::path::Path) -> Result<(), String> {
        Ok(())
    }
    fn ask_file(&mut self, ask: crate::FileAsk) -> bool {
        self.asked = matches!(ask, crate::FileAsk::Pictures);
        self.asked
    }
    fn take_file_answer(&mut self) -> Option<Vec<PathBuf>> {
        std::mem::take(&mut self.asked).then(|| vec![self.file.clone()])
    }
    fn background(&mut self, lane: crate::Lane, work: crate::Work) -> Result<(), crate::Work> {
        if lane != crate::Lane::Pictures {
            return Err(work);
        }
        self.held.lock().unwrap().push(work);
        Ok(())
    }
    fn has_background(&self) -> bool {
        true
    }
}

/// The work held, run as the lane's thread would.
fn run_held(held: &Mutex<Vec<crate::Work>>) -> usize {
    let work: Vec<_> = std::mem::take(&mut *held.lock().unwrap());
    let n = work.len();
    for w in work {
        (w.run)();
    }
    n
}

/// A picture chosen in one contact's window goes to that window's form, with another contact's
/// window open beside it (and its header shows it); a window closed while its picture is read
/// stops the work, and no other form gets the answer.
#[test]
fn a_contacts_picture_goes_to_the_window_that_asked() {
    let (mut a, dir) = app("item-windows-picture");
    let file = dir.join("photo.png");
    let mut png = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(64, 32, image::Rgb([200, 80, 40])))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    std::fs::write(&file, &png).unwrap();
    let held = Arc::new(Mutex::new(Vec::new()));
    a.services = Box::new(PicksFile { file, asked: false, held: held.clone() });
    let ctx = desktop();
    frame(&ctx, &mut a, vec![]);
    for c in editable(&a, 2) {
        a.act(Action::Dialog(Dialog::edit_contact(&c.uid, &c)));
    }
    frame(&ctx, &mut a, vec![]);
    run_held(&held);
    let [left, right] = windows(&a)[..] else { panic!("two windows") };
    let had = |a: &mut MailApp, w: u64| form(a, w).photo.clone();
    let (left_had, right_had) = (had(&mut a, left), had(&mut a, right));

    // Asked in the right one: the file dialog answers, the work runs, the right form gets it.
    a.act(Action::ForItem(right, Box::new(Action::ContactPicture)));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(run_held(&held), 1, "read and decoded on the pictures lane");
    frame(&ctx, &mut a, vec![]);
    assert!(form(&mut a, right).photo_changed && form(&mut a, right).photo != right_had, "the window that asked has it");
    assert_eq!(had(&mut a, left), left_had, "not the other one");
    assert!(!form(&mut a, left).photo_changed);

    // Asked in the left one, which closes while the work waits: stopped, and nobody gets it.
    let right_now = had(&mut a, right);
    a.act(Action::ForItem(left, Box::new(Action::ContactPicture)));
    frame(&ctx, &mut a, vec![]);
    a.ui.item_windows.retain(|w| w.id != left);
    frame(&ctx, &mut a, vec![]);
    let work: Vec<_> = std::mem::take(&mut *held.lock().unwrap());
    assert!(work.iter().any(|w| w.cancelled.load(std::sync::atomic::Ordering::Relaxed)), "stopped with its window");
    for w in work {
        (w.run)();
    }
    frame(&ctx, &mut a, vec![]);
    assert_eq!(had(&mut a, right), right_now, "the other window doesn't get it");
    let _ = std::fs::remove_dir_all(dir);
}

/// A dialog asked for from a contact's window, while the main window has one open, waits for it
/// to close instead of taking its place; then it's shown, the contact's window still open with
/// what was typed in it.
#[test]
fn a_dialog_asked_from_an_items_window_waits_its_turn() {
    let (mut a, dir) = app("item-windows-waiting");
    let ctx = desktop();
    frame(&ctx, &mut a, vec![]);
    let c = editable(&a, 1).remove(0);
    a.act(Action::Dialog(Dialog::edit_contact(&c.uid, &c)));
    frame(&ctx, &mut a, vec![]);
    let w = windows(&a)[0];
    form(&mut a, w).note = "typed here".into();
    a.ui.dialog = Some(Dialog::add_account_with("zoe@studio.example", false));
    a.act(Action::ForItem(w, Box::new(Action::Dialog(Dialog::ConfirmDeleteContact { uid: c.uid.clone(), name: c.display() }))));
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(a.ui.dialog, Some(Dialog::AddAccount(_))), "the main window's dialog stays");
    a.ui.dialog = None;
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(a.ui.dialog, Some(Dialog::ConfirmDeleteContact { .. })), "then it's shown");
    assert_eq!(form(&mut a, w).note, "typed here", "the window left as it was");
    let _ = std::fs::remove_dir_all(dir);
}

/// A task made in the sample (`task.create`): its number.
fn task(a: &mut MailApp, subject: &str) -> String {
    let v = a.session.run("task.create", &json!({ "subject": subject })).expect("made");
    v["uid"].as_str().expect("its number").to_string()
}

/// The task's form in the window `w`, once drawn.
fn task_form(a: &mut MailApp, w: u64) -> &mut crate::tasks::TaskForm {
    match a.ui.item_windows.iter_mut().find(|x| x.id == w).map(|x| &mut x.item) {
        Some(WindowItem::Task { form: Some(f), .. }) => f,
        _ => panic!("window {w} holds a task's form"),
    }
}

/// Outlook opens a task in a window of its own: from its reminder or the To-Do bar
/// (`OpenTask`) and from a double click in Tasks (`TaskWindow`), the main window staying where
/// it is; the same task again brings its window forward. Each is titled "Subject – Task". What's
/// typed there and not saved yet (the box still being typed in) is saved as the window closes.
/// Inside the main window (the browser), a task shows in Tasks as before.
#[test]
fn tasks_open_in_windows_of_their_own() {
    let (mut a, dir) = app("item-windows-tasks");
    let ctx = desktop();
    frame(&ctx, &mut a, vec![]);
    let (one, two) = (task(&mut a, "Call the printer"), task(&mut a, "Book the room"));
    let module = a.session.module;
    a.act(Action::OpenTask(one.clone()));
    a.act(Action::TaskWindow(two.clone()));
    a.act(Action::OpenTask(one.clone()));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.ui.item_windows.len(), 2, "a window each, the first not twice");
    assert_eq!(a.session.module, module, "the main window stays where it is");
    let (titles, texts) = drawn_apart(&mut a, 2, false);
    for t in ["Call the printer – Task", "Book the room – Task"] {
        assert!(titles.iter().any(|x| x == t), "{t}: {titles:?}");
    }
    assert!(texts.iter().any(|x| x == "% Complete"), "its form drawn: {texts:?}");
    let first = windows(&a)[0];
    task_form(&mut a, first).subject = "Call the printer at nine".into();
    task_form(&mut a, first).notes = "Ask for the blue ink".into();
    drawn_apart(&mut a, 2, true);
    assert!(a.ui.item_windows.is_empty(), "closed");
    let saved = a.session.find_task(&one).expect("the task").task;
    assert_eq!((saved.subject.as_str(), saved.notes.as_str()), ("Call the printer at nine", "Ask for the blue ink"), "saved as it closed");

    // Inside the main window: Tasks, the task picked; a double click opens nothing more.
    let (mut b, dir_b) = app("item-windows-tasks-page");
    let page = egui::Context::default();
    frame(&page, &mut b, vec![]);
    let one = task(&mut b, "Call the printer");
    b.act(Action::TaskWindow(one.clone()));
    b.act(Action::OpenTask(one.clone()));
    frame(&page, &mut b, vec![]);
    assert!(b.ui.item_windows.is_empty());
    assert_eq!((b.session.module, b.ui.tasks.selected.as_deref()), (quatrelle_engine::Module::Tasks, Some(one.as_str())));
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(dir_b);
}

/// A task deleted elsewhere while its window is open (a sync, the list) leaves the window open,
/// saying so, with what was typed in it to copy; closed then, nothing is made again.
#[test]
fn a_task_deleted_while_its_window_is_open_says_so() {
    let (mut a, dir) = app("item-windows-task-deleted");
    let ctx = desktop();
    frame(&ctx, &mut a, vec![]);
    let uid = task(&mut a, "Call the printer");
    a.act(Action::TaskWindow(uid.clone()));
    drawn_apart(&mut a, 2, false);
    let w = windows(&a)[0];
    task_form(&mut a, w).notes = "Keep this".into();
    a.run("task.delete", json!({ "uid": uid }));
    let (_, texts) = drawn_apart(&mut a, 2, false);
    assert_eq!(windows(&a), vec![w], "the window stays");
    assert!(texts.iter().any(|x| x == "It was deleted since you opened it. Copy what you need, then close it."), "{texts:?}");
    assert!(texts.iter().any(|x| x == "Keep this"), "what was typed, to copy: {texts:?}");
    drawn_apart(&mut a, 2, true);
    assert!(a.ui.item_windows.is_empty());
    assert!(a.session.find_task(&uid).is_none(), "not made again");
    let _ = std::fs::remove_dir_all(dir);
}

/// Found in review: a task's window kept the text it was filled in with while a box had the
/// cursor, and wrote it over the task on closing (or leaving the box) whatever had changed it
/// since (a sync, the Tasks pane): a subject or notes changed elsewhere went back unseen. Only
/// what's typed in the window goes; typed there in what changed elsewhere too, the window says
/// so and stays, and closing it again keeps what it has.
#[test]
fn a_tasks_window_never_writes_back_what_changed_elsewhere() {
    let (mut a, dir) = app("item-windows-task-changed");
    let ctx = desktop();
    frame(&ctx, &mut a, vec![]);
    let uid = task(&mut a, "Call the printer");
    a.act(Action::TaskWindow(uid.clone()));
    drawn_apart_with(&mut a, 2, false, true);
    let w = windows(&a)[0];
    let subject = |a: &MailApp| a.session.find_task(&uid).expect("the task").task.subject;
    // Nothing typed, the cursor in the subject: changed elsewhere, then the window closed.
    a.run("task.update", json!({ "uid": uid, "subject": "Call the printer at ten" }));
    assert_eq!(task_form(&mut a, w).subject, "Call the printer", "not filled in again while the box has the cursor");
    drawn_apart(&mut a, 2, true);
    assert!(a.ui.item_windows.is_empty(), "closed");
    assert_eq!(subject(&a), "Call the printer at ten", "the change made elsewhere stays");
    // Typed in the window, and changed elsewhere meanwhile: said, the window stays; closed
    // again, what it has is kept.
    a.act(Action::TaskWindow(uid.clone()));
    drawn_apart_with(&mut a, 2, false, true);
    let w = windows(&a)[0];
    task_form(&mut a, w).subject = "Call the printer at nine".into();
    a.run("task.update", json!({ "uid": uid, "subject": "Call the printer at eleven" }));
    let (_, texts) = drawn_apart(&mut a, 2, true);
    assert_eq!(windows(&a), vec![w], "the window stays");
    assert_eq!(subject(&a), "Call the printer at eleven", "not written over");
    let said = "It was changed since you opened it. Close it again to keep what's here instead.";
    drawn_apart(&mut a, 1, false);
    let (_, texts_after) = drawn_apart(&mut a, 1, false);
    assert!(texts.iter().chain(&texts_after).any(|x| x == said), "{texts_after:?}");
    assert_eq!(task_form(&mut a, w).subject, "Call the printer at nine", "what was typed kept");
    drawn_apart(&mut a, 2, true);
    assert!(a.ui.item_windows.is_empty());
    assert_eq!(subject(&a), "Call the printer at nine", "kept, closed again");
    let _ = std::fs::remove_dir_all(dir);
}

/// Mara Quinn in an address book only read (an organisation's directory), as a sync brings her.
fn directory(a: &mut MailApp) -> String {
    use quatrelle_engine::model::pim::{BookInfo, StoredCard};
    use quatrelle_engine::model::vcard::{Card, Typed};
    let p = a.session.pim_mut("sample");
    p.books.push(BookInfo { id: "directory".into(), name: "Studio directory".into(), read_only: true, ..Default::default() });
    let card = Card {
        uid: "directory-mara".into(),
        given: "Mara".into(),
        family: "Quinn".into(),
        title: "Producer".into(),
        emails: vec![Typed { value: "mara.quinn@studio.example".into(), ..Default::default() }],
        ..Default::default()
    };
    p.cards.push(StoredCard { book: "directory".into(), card, ..Default::default() });
    assert!(a.session.person_read_only("directory-mara"));
    "directory-mara".into()
}

/// Someone in an address book only read opens as their card in a window of its own (a double
/// click in People, Open contact in the address book), as Outlook shows a directory's entry:
/// titled "Name – Contact", with their details and Email; opened again, the same window. One whose
/// contact can be changed opens as their contact's form instead. Gone from the book (a sync), the
/// card's window closes. Inside the main window, Open contact shows them in People as before, and
/// a double click opens nothing more.
#[test]
fn someones_card_opens_in_a_window_of_its_own() {
    let (mut a, dir) = app("item-windows-person");
    let zoe = directory(&mut a);
    let who = a.session.contact_ref(&zoe).unwrap();
    let ctx = desktop();
    frame(&ctx, &mut a, vec![]);
    let module = a.session.module;
    a.act(Action::PersonWindow { uid: zoe.clone(), people: true });
    a.act(Action::PersonWindow { uid: zoe.clone(), people: false });
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(&a.ui.item_windows[..], [w] if matches!(&w.item, WindowItem::Person(u) if *u == who)), "one card's window");
    assert_eq!(a.session.module, module, "the main window stays where it is");
    let (titles, texts) = drawn_apart(&mut a, 2, false);
    assert!(titles.iter().any(|t| t == "Mara Quinn – Contact"), "{titles:?}");
    for said in ["Mara Quinn", "Producer", "mara.quinn@studio.example", "In a shared address book: read-only"] {
        assert!(texts.iter().any(|t| t == said), "{said}: {texts:?}");
    }
    let c = editable(&a, 1).remove(0);
    a.act(Action::PersonWindow { uid: c.uid.clone(), people: true });
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.item_windows.iter().any(|w| w.contact().is_some_and(|f| f.uid == a.session.contact_ref(&c.uid))), "a contact's form");
    a.session.pim_mut("sample").cards.retain(|s| s.card.uid != zoe);
    drawn_apart(&mut a, 2, false);
    assert!(!a.ui.item_windows.iter().any(|w| matches!(w.item, WindowItem::Person(_))), "gone, its window closed");

    // Inside the main window: People, as before; a double click, nothing more.
    let (mut b, dir_b) = app("item-windows-person-page");
    let zoe = directory(&mut b);
    let page = egui::Context::default();
    frame(&page, &mut b, vec![]);
    let module = b.session.module;
    b.act(Action::PersonWindow { uid: zoe.clone(), people: false });
    assert_eq!(b.session.module, module);
    b.act(Action::PersonWindow { uid: zoe.clone(), people: true });
    frame(&page, &mut b, vec![]);
    assert!(b.ui.item_windows.is_empty());
    assert_eq!((b.session.module, &b.ui.person), (quatrelle_engine::Module::People, &b.session.contact_ref(&zoe)));
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(dir_b);
}

/// A double click at `at`, a frame drawn between its two clicks as the app draws one after the
/// first (the task picked shows its form beside the list).
fn double_click(ctx: &egui::Context, a: &mut MailApp, at: egui::Pos2, size: egui::Vec2) {
    let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    for _ in 0..20 {
        crate::tests::frame_sized(ctx, a, vec![], size);
    }
    crate::tests::frame_sized(ctx, a, vec![egui::Event::PointerMoved(at)], size);
    for n in 0..2 {
        crate::tests::frame_sized(ctx, a, vec![press(true)], size);
        crate::tests::frame_sized(ctx, a, vec![press(false)], size);
        if n == 0 {
            crate::tests::frame_sized(ctx, a, vec![], size);
        }
    }
    crate::tests::frame_sized(ctx, a, vec![], size);
}

/// In Tasks and People, a double click opens the task, or someone only read, in a window of its
/// own (before, it did nothing for either).
#[test]
fn a_double_click_opens_a_task_or_someone_only_read_in_its_window() {
    let (mut a, dir) = app("item-windows-double-click");
    let mara = directory(&mut a);
    let ctx = desktop();
    let size = egui::vec2(1400.0, 900.0);
    let uid = task(&mut a, "Water the plants");
    a.run("view.module", json!({ "name": "tasks" }));
    let at = crate::tests::settled_text_at(&ctx, &mut a, "Water the plants", size).expect("the task listed");
    double_click(&ctx, &mut a, at, size);
    assert!(a.ui.item_windows.iter().any(|w| matches!(&w.item, WindowItem::Task { uid: u, .. } if *u == uid)), "the task's window");
    // Closed, not to lie over the list (without a renderer, egui draws it in the main window).
    a.ui.item_windows.clear();
    a.run("view.module", json!({ "name": "people" }));
    let at = crate::tests::settled_text_at(&ctx, &mut a, "Mara Quinn", size).expect("Mara listed");
    double_click(&ctx, &mut a, at, size);
    assert!(
        a.ui.item_windows.iter().any(|w| matches!(&w.item, WindowItem::Person(u) if Some(u) == a.session.contact_ref(&mara).as_ref())),
        "her card's window"
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// A contact's window and someone's card in theirs look at the card where it is as they draw,
/// each frame: none is copied (a card's picture can be hundreds of kilobytes, copied for each
/// window open at every frame the main window draws).
#[test]
fn contact_and_card_windows_copy_no_card_as_they_draw() {
    let (mut a, dir) = app("item-windows-no-copies");
    let mara = directory(&mut a);
    let c = editable(&a, 1).remove(0);
    let ctx = desktop();
    frame(&ctx, &mut a, vec![]);
    a.act(Action::PersonWindow { uid: mara.clone(), people: false });
    a.act(Action::PersonWindow { uid: c.uid.clone(), people: false });
    frame(&ctx, &mut a, vec![]);
    assert!(
        a.ui.item_windows.iter().any(|w| matches!(&w.item, WindowItem::Person(u) if Some(u) == a.session.contact_ref(&mara).as_ref())),
        "her card's window"
    );
    assert!(a.ui.item_windows.iter().any(|w| w.contact().is_some_and(|f| f.uid == a.session.contact_ref(&c.uid))), "a contact's form");
    let (titles, _) = drawn_apart(&mut a, 2, false);
    assert!(titles.iter().any(|t| t == "Mara Quinn – Contact"), "{titles:?}");
    let before = a.session.person_copies();
    drawn_apart(&mut a, 5, false);
    assert_eq!(a.session.person_copies(), before, "no card copied to draw them");
    // Nor in People, the contact picked shown beside the list, its ribbon over it.
    a.ui.item_windows.clear();
    a.run("view.module", json!({ "name": "people" }));
    a.ui.person = Some(c.uid.clone());
    frame(&ctx, &mut a, vec![]);
    let name = c.display();
    assert!(crate::tests::settled_text_at(&ctx, &mut a, &name, egui::vec2(1400.0, 900.0)).is_some(), "{name} shown");
    let before = a.session.person_copies();
    for _ in 0..5 {
        frame(&ctx, &mut a, vec![]);
    }
    assert_eq!(a.session.person_copies(), before, "no card copied to draw People");
    let _ = std::fs::remove_dir_all(dir);
}

/// A task's window, the To-Do List's rows and the task picked beside them look at the task
/// where it is as they draw, each frame: none is copied.
#[test]
fn task_windows_and_rows_copy_no_task_as_they_draw() {
    let (mut a, dir) = app("item-windows-no-task-copies");
    let ctx = desktop();
    frame(&ctx, &mut a, vec![]);
    let one = task(&mut a, "Call the printer");
    a.act(Action::OpenTask(one.clone()));
    frame(&ctx, &mut a, vec![]);
    let (titles, texts) = drawn_apart(&mut a, 2, false);
    assert!(titles.iter().any(|t| t == "Call the printer – Task"), "{titles:?}");
    assert!(texts.iter().any(|x| x == "% Complete"), "its form drawn: {texts:?}");
    let before = a.session.task_copies();
    drawn_apart(&mut a, 5, false);
    assert_eq!(a.session.task_copies(), before, "no task copied to draw its window");
    // Nor in Tasks: the list's rows, and the task picked written on beside them.
    a.ui.item_windows.clear();
    a.run("view.module", json!({"name": "tasks"}));
    a.ui.tasks.selected = Some(one.clone());
    frame(&ctx, &mut a, vec![]);
    let text = crate::tests::settled_text_at(&ctx, &mut a, "Call the printer", egui::vec2(1400.0, 900.0));
    assert!(text.is_some(), "the task listed");
    assert_eq!(a.ui.tasks.selected.as_deref(), Some(one.as_str()), "still picked, its form beside the list");
    let before = a.session.task_copies();
    for _ in 0..5 {
        frame(&ctx, &mut a, vec![]);
    }
    assert_eq!(a.session.task_copies(), before, "no task copied to draw Tasks");
    let _ = std::fs::remove_dir_all(dir);
}
