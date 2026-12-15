// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Printing the message read (R26): Ctrl+P, or ⋯ › Print, hands its PDF to the system's print
//! window, nothing saved first; where there's no print window, or it fails, the PDF is saved and
//! opened in the viewer, as before, and the status bar says why. A message being written keeps
//! Ctrl+P as it was. Quick print goes to the default printer at once where the desktop can;
//! Calendar, People and Tasks ask what to print, then print the same way (upstream #329).

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use super::*;
use crate::PrintOutcome;

/// What the window asked of the desktop, shared with the test.
#[derive(Default)]
struct Asked {
    /// Documents handed to the print window: their title and bytes.
    printed: Vec<(String, Vec<u8>)>,
    /// How the print window answers, once the test says.
    answer: Option<PrintOutcome>,
    /// Names suggested by Save dialogs, and the answer waiting.
    saves: Vec<String>,
    saved: Option<Vec<PathBuf>>,
    /// Files opened in the viewer.
    opened: Vec<PathBuf>,
    /// Documents sent to the default printer at once (Quick print).
    printed_now: Vec<(String, Vec<u8>)>,
    /// How many times the system's paper was asked for.
    papers: usize,
    /// How many times it's asked for before it's known (it's read off the window's thread).
    paper_late: usize,
}

/// A desktop with a print window (`print`) or without, whose Save dialog answers in `dir`.
struct Printer {
    print: bool,
    /// Whether it can print at once (Quick print).
    now: bool,
    dir: PathBuf,
    asked: Rc<RefCell<Asked>>,
}

impl crate::Services for Printer {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    // A computer in the US.
    fn paper(&mut self) -> Option<quatrelle_engine::Paper> {
        let mut asked = self.asked.borrow_mut();
        asked.papers += 1;
        (asked.papers > asked.paper_late).then_some(quatrelle_engine::Paper::LETTER)
    }
    fn print(&mut self, title: &str, pdf: Vec<u8>) -> bool {
        if self.print {
            self.asked.borrow_mut().printed.push((title.to_string(), pdf));
        }
        self.print
    }
    fn print_now(&mut self, title: &str, pdf: Vec<u8>) -> bool {
        if self.now {
            self.asked.borrow_mut().printed_now.push((title.to_string(), pdf));
        }
        self.now
    }
    fn take_printed(&mut self) -> Option<PrintOutcome> {
        self.asked.borrow_mut().answer.take()
    }
    fn ask_file(&mut self, ask: crate::FileAsk) -> bool {
        let crate::FileAsk::Save(name) = ask else { return false };
        let mut asked = self.asked.borrow_mut();
        asked.saved = Some(vec![self.dir.join(&name)]);
        asked.saves.push(name);
        true
    }
    fn take_file_answer(&mut self) -> Option<Vec<PathBuf>> {
        self.asked.borrow_mut().saved.take()
    }
    fn open_path(&mut self, path: &std::path::Path) -> Result<(), String> {
        self.asked.borrow_mut().opened.push(path.to_path_buf());
        Ok(())
    }
}

/// The sample with its first message read, over a desktop with a print window or without.
fn reading(name: &str, print: bool) -> (MailApp, PathBuf, Rc<RefCell<Asked>>) {
    let (mut a, dir) = app(name);
    let asked = Rc::new(RefCell::new(Asked::default()));
    let saves = dir.join("saved");
    std::fs::create_dir_all(&saves).unwrap();
    a.services = Box::new(Printer { print, now: false, dir: saves, asked: asked.clone() });
    let k = a.session.list[0].key.clone();
    a.run("list.open", json!({"key": k.to_id()}));
    (a, dir, asked)
}

fn ctrl_p(ctx: &egui::Context, a: &mut MailApp) {
    frame(ctx, a, vec![key(Key::P, Modifiers::COMMAND)]);
    frame(ctx, a, vec![]);
}

fn last_notice(a: &MailApp) -> Option<(String, bool)> {
    a.session.notices.last().map(|n| (n.text.clone(), n.error))
}

/// Ctrl+P on the message read: its PDF (with its header, as Save as PDF writes it) goes to the
/// print window, nothing asked about saving; once printed, the status bar says so.
#[test]
fn ctrl_p_hands_the_message_read_to_the_print_window() {
    let (mut a, dir, asked) = reading("print-ctrl-p", true);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    ctrl_p(&ctx, &mut a);
    {
        let asked = asked.borrow();
        assert_eq!(asked.printed.len(), 1, "one document to print");
        let (title, pdf) = &asked.printed[0];
        assert!(pdf.len() > 100 && pdf.starts_with(b"%PDF"), "a PDF: {:?}", &pdf[..pdf.len().min(8)]);
        assert!(String::from_utf8_lossy(pdf).contains("/MediaBox [0 0 612.00 792.00]"), "on the system's paper");
        assert!(!title.trim().is_empty());
        assert!(asked.saves.is_empty() && asked.opened.is_empty(), "nothing saved, nothing opened");
    }
    // Pressed again while the print window is open: nothing more.
    ctrl_p(&ctx, &mut a);
    assert_eq!(asked.borrow().printed.len(), 1);
    asked.borrow_mut().answer = Some(PrintOutcome::Sent);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(last_notice(&a), Some(("Sent to the printer".to_string(), false)));
    // Done: Ctrl+P prints again.
    ctrl_p(&ctx, &mut a);
    assert_eq!(asked.borrow().printed.len(), 2);
    assert_eq!(asked.borrow().papers, 1, "the paper asked for once");
    let _ = std::fs::remove_dir_all(dir);
}

/// Review 1.8, Z4-4: the system's paper is read off the window's thread. Not known yet at the
/// first PDF, that one is on A4 and it's asked for again at the next, then no more.
#[test]
fn a_paper_not_known_yet_is_asked_for_again() {
    let (mut a, dir, asked) = reading("print-paper-late", true);
    asked.borrow_mut().paper_late = 1;
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    for _ in 0..3 {
        ctrl_p(&ctx, &mut a);
        asked.borrow_mut().answer = Some(PrintOutcome::Sent);
        frame(&ctx, &mut a, vec![]);
    }
    let asked = asked.borrow();
    let boxes: Vec<bool> = asked.printed.iter().map(|(_, pdf)| String::from_utf8_lossy(pdf).contains("/MediaBox [0 0 612.00 792.00]")).collect();
    assert_eq!(boxes, [false, true, true], "A4 until the paper is known, then Letter");
    assert_eq!(asked.papers, 2, "asked for until it's known");
    drop(asked);
    let _ = std::fs::remove_dir_all(dir);
}

/// ⋯ › Print in the reading pane's header does as Ctrl+P; Cancel in the print window says
/// nothing and saves nothing.
#[test]
fn more_actions_print_asks_the_print_window_and_cancel_says_nothing() {
    let (mut a, dir, asked) = reading("print-more", true);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let before: Vec<egui::Rect> = nodes(&ctx, &mut a).into_iter().filter(|(l, _)| l == "Print").map(|(_, r)| r).collect();
    let more = nodes(&ctx, &mut a).into_iter().find(|(l, _)| l == "More actions").map(|(_, r)| r.center()).expect("⋯");
    press(&ctx, &mut a, more);
    let item = nodes(&ctx, &mut a).into_iter().find(|(l, r)| l == "Print" && !before.contains(r)).map(|(_, r)| r.center()).expect("the menu's Print");
    press(&ctx, &mut a, item);
    assert_eq!(asked.borrow().printed.len(), 1, "to the print window");
    assert!(asked.borrow().printed[0].1.starts_with(b"%PDF"));
    let notices = a.session.notices.len();
    asked.borrow_mut().answer = Some(PrintOutcome::Cancelled);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert_eq!(a.session.notices.len(), notices, "Cancel says nothing: {:?}", last_notice(&a));
    assert!(asked.borrow().saves.is_empty() && asked.borrow().opened.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// Issue #468: a subject with a slash was printed and saved as a PDF under what followed its
/// last slash ("Budget 2026/27" as `27.pdf`); a title isn't a path, so its slashes are kept, as
/// `_`, as the other characters a file name can't have.
#[test]
fn a_subjects_slashes_stay_in_its_file_name() {
    let (mut a, dir, asked) = reading("print-slash", false);
    // A message with a slash in its subject, opened.
    let store = a.session.store.clone().unwrap();
    let mut inbox = store.load_folder("sample", "INBOX").unwrap();
    let key = quatrelle_engine::model::MessageKey { account: "sample".into(), folder: "INBOX".into(), validity: inbox.validity, uid: 9981 };
    let raw = b"From: Ann <ann@news.example>\r\nSubject: Budget 2026/27\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nHello\r\n".to_vec();
    inbox.messages.insert(0, quatrelle_engine::mime::summary_from_full(&raw, key.clone(), Default::default(), 0, NOW));
    store.save_folder("sample", "INBOX", &inbox).unwrap();
    store.write_body(&key, &raw).unwrap();
    a.session.apply(quatrelle_engine::model::Event::FolderChanged { account: "sample".into(), folder: "INBOX".into() });
    a.run("list.open", json!({"key": key.to_id()}));
    assert_eq!(a.message_file_name(), "Budget 2026_27", "Save as PDF and Save as .eml offer it");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    ctrl_p(&ctx, &mut a);
    let asked = asked.borrow();
    assert_eq!(asked.saves.len(), 1, "the fallback asked where to save");
    assert!(asked.saves[0].ends_with("Budget 2026_27.pdf"), "{:?}", asked.saves);
    drop(asked);
    let _ = std::fs::remove_dir_all(dir);
}

/// A message being written keeps Ctrl+P as it was: nothing printed (nor asked to save), the
/// draft as it was; and nor does it print from the Calendar.
#[test]
fn ctrl_p_in_a_draft_or_elsewhere_prints_nothing() {
    let (mut a, dir, asked) = reading("print-draft", true);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.run("mail.reply", json!({}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let body = a.session.compose.as_ref().map(|c| c.body.clone()).expect("a reply being written");
    ctrl_p(&ctx, &mut a);
    assert!(asked.borrow().printed.is_empty() && asked.borrow().saves.is_empty(), "nothing printed from a draft");
    assert_eq!(a.session.compose.as_ref().map(|c| c.body.clone()), Some(body), "the draft as it was");
    a.run("compose.close", json!({"save": false}));
    a.run("view.module", json!({"name": "calendar"}));
    frame(&ctx, &mut a, vec![]);
    ctrl_p(&ctx, &mut a);
    assert!(asked.borrow().printed.is_empty() && asked.borrow().saves.is_empty(), "nothing printed from the Calendar before it's asked what");
    assert!(matches!(&a.ui.dialog, Some(crate::Dialog::Print(_))), "the Calendar asks what to print");
    let _ = std::fs::remove_dir_all(dir);
}

/// Where there's no print window (another desktop, Windows, macOS), Ctrl+P does what Print did
/// before: the PDF saved where asked and opened in the viewer, and the status bar says why.
#[test]
fn without_a_print_window_the_pdf_opens_in_the_viewer() {
    let (mut a, dir, asked) = reading("print-none", false);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    ctrl_p(&ctx, &mut a);
    fallen_back(&a, &asked);
    let _ = std::fs::remove_dir_all(dir);
}

/// A print window that fails (the portal there but answering with an error) falls back the
/// same way, on the message it was asked for.
#[test]
fn a_print_window_that_fails_falls_back_on_the_viewer() {
    let (mut a, dir, asked) = reading("print-failed", true);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    ctrl_p(&ctx, &mut a);
    assert_eq!(asked.borrow().printed.len(), 1);
    assert!(asked.borrow().saves.is_empty());
    asked.borrow_mut().answer = Some(PrintOutcome::Failed("org.freedesktop.DBus.Error.ServiceUnknown".into()));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    fallen_back(&a, &asked);
    let _ = std::fs::remove_dir_all(dir);
}

/// The PDF saved where the Save dialog said, opened in the viewer, and why said.
fn fallen_back(a: &MailApp, asked: &Rc<RefCell<Asked>>) {
    let asked = asked.borrow();
    assert_eq!(asked.saves.len(), 1, "asked where to save");
    assert!(asked.saves[0].ends_with(".pdf"), "{:?}", asked.saves);
    assert_eq!(asked.opened.len(), 1, "opened in the viewer");
    let pdf = std::fs::read(&asked.opened[0]).expect("the PDF saved");
    assert!(pdf.starts_with(b"%PDF"));
    assert_eq!(last_notice(a), Some(("The system's print window isn't available: opened as a PDF, print it from the viewer".to_string(), false)));
}

/// What a screen reader is told of: each node's label and where it is.
fn nodes(ctx: &egui::Context, a: &mut MailApp) -> Vec<(String, egui::Rect)> {
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let tree = out.platform_output.accesskit_update.expect("AccessKit is on");
    tree.nodes
        .iter()
        .filter_map(|(_, n)| {
            let b = n.bounds()?;
            let label = n.label().or(n.value()).unwrap_or_default().to_string();
            Some((label, egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32))))
        })
        .collect()
}

fn press(ctx: &egui::Context, a: &mut MailApp, at: egui::Pos2) {
    let b = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    frame(ctx, a, vec![Event::PointerMoved(at)]);
    frame(ctx, a, vec![b(true)]);
    frame(ctx, a, vec![b(false)]);
    frame(ctx, a, vec![]);
}

/// Upstream issue #291: icons in a message (a calendar, a clock) printed as empty boxes: the
/// PDF's font hasn't them, and it had no other. The window's fallback fonts draw them, as on
/// screen: one is embedded only when the message has something for it.
#[test]
fn what_the_pdfs_font_lacks_is_drawn_with_the_windows_fallbacks() {
    let (mut a, _) = app("print-fallbacks");
    // egui's own text font, which has letters and not emoji: the same on every system.
    let defaults = egui::FontDefinitions::default();
    let text_font = defaults.font_data.get("Ubuntu-Light").map(|d| (*d.font).as_ref().to_vec()).expect("egui's text font");
    a.session.print_fonts = Some((text_font, None));
    assert!(!a.session.print_fallbacks.is_empty(), "the window gives its fallbacks");
    let open_saying = |a: &mut MailApp, uid: u32, text: &str| {
        let store = a.session.store.clone().unwrap();
        let mut inbox = store.load_folder("sample", "INBOX").unwrap();
        let key = quatrelle_engine::model::MessageKey { account: "sample".into(), folder: "INBOX".into(), validity: inbox.validity, uid };
        let raw =
            format!("From: Ann <ann@news.example>\r\nSubject: Summit\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{text}\r\n").into_bytes();
        inbox.messages.insert(0, quatrelle_engine::mime::summary_from_full(&raw, key.clone(), Default::default(), 0, NOW));
        store.save_folder("sample", "INBOX", &inbox).unwrap();
        store.write_body(&key, &raw).unwrap();
        a.session.apply(quatrelle_engine::model::Event::FolderChanged { account: "sample".into(), folder: "INBOX".into() });
        a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
        a.run("list.open", json!({"key": key.to_id()}));
    };
    // A font past the regular and bold ones (`/F1`, `/F2`) named on the pages: a fallback.
    let fallback_in_pdf = |a: &MailApp| {
        let pdf = String::from_utf8_lossy(&a.session.message_pdf().unwrap()).into_owned();
        (3..40).any(|n| pdf.contains(&format!("/F{n} ")))
    };
    open_saying(&mut a, 9983, "\u{1F4C5} Thursday \u{1F552} 10:00");
    assert!(fallback_in_pdf(&a), "a fallback is embedded and named");
    open_saying(&mut a, 9984, "Thursday 10:00");
    assert!(!fallback_in_pdf(&a), "none is, with nothing for it");
    // Without fallbacks, as before: none.
    a.session.print_fallbacks.clear();
    open_saying(&mut a, 9985, "\u{1F4C5} Thursday");
    assert!(!fallback_in_pdf(&a));
}

/// Quick print sends the message read to the default printer at once, nothing asked; where the
/// desktop can't, it asks as Print does; refused (no default printer), the print window asks.
#[test]
fn quick_print_goes_to_the_printer_at_once() {
    let (mut a, dir, asked) = reading("print-quick", true);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.act(crate::Action::QuickPrint);
    assert!(asked.borrow().printed_now.is_empty() && asked.borrow().printed.len() == 1, "no way at once: the print window");
    asked.borrow_mut().answer = Some(PrintOutcome::Cancelled);
    frame(&ctx, &mut a, vec![]);
    let asked = Rc::new(RefCell::new(Asked::default()));
    a.services = Box::new(Printer { print: true, now: true, dir: dir.clone(), asked: asked.clone() });
    a.act(crate::Action::QuickPrint);
    assert_eq!(asked.borrow().printed_now.len(), 1);
    assert!(asked.borrow().printed_now[0].1.starts_with(b"%PDF") && asked.borrow().printed.is_empty());
    asked.borrow_mut().answer = Some(PrintOutcome::Sent);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(last_notice(&a), Some(("Sent to the printer".to_string(), false)));
    a.act(crate::Action::QuickPrint);
    asked.borrow_mut().answer = Some(PrintOutcome::Failed("lp: Error - No default destination.".into()));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(asked.borrow().printed.len(), 1, "refused: the print window asks which printer");
    let _ = std::fs::remove_dir_all(dir);
}

/// File › Print in Calendar, People and Tasks: asked what (the calendar's style and days, as the
/// view shows them), then the PDF to the print window; without one, saved and opened.
#[test]
fn calendar_people_and_tasks_print_what_they_show() {
    let (mut a, dir, asked) = reading("print-pim", true);
    let ctx = egui::Context::default();
    a.run("view.module", json!({"name": "calendar"}));
    a.run("calendar.view", json!({"mode": "week"}));
    frame(&ctx, &mut a, vec![]);
    a.act(crate::Action::PrintAsk);
    let Some(crate::Dialog::Print(form)) = a.ui.dialog.clone() else { panic!("the print window: {:?}", a.ui.dialog) };
    assert_eq!(form.style, quatrelle_engine::CalStyle::Week, "as the view shows them");
    let (from, to) = a.session.cal_days();
    assert_eq!(form.from, quatrelle_engine::model::dates::day_string(from));
    assert_eq!(form.to, quatrelle_engine::model::dates::day_string(to - 1));
    frame(&ctx, &mut a, vec![]);
    a.ui.dialog = None;
    let style = quatrelle_engine::CalStyle::Week;
    a.act(crate::Action::PrintItem(crate::PrintWhat::Calendar { from: form.from.clone(), to: form.to.clone(), style }));
    {
        let asked = asked.borrow();
        assert_eq!(asked.printed.len(), 1);
        let (title, pdf) = &asked.printed[0];
        assert_eq!(title, "Calendar");
        assert!(quatrelle_engine::print::text_of(pdf).contains("stand-up)"), "the week's events");
    }
    asked.borrow_mut().answer = Some(PrintOutcome::Sent);
    frame(&ctx, &mut a, vec![]);
    // People: everyone listed.
    a.run("view.module", json!({"name": "people"}));
    frame(&ctx, &mut a, vec![]);
    a.act(crate::Action::PrintAsk);
    let Some(crate::Dialog::Print(form)) = a.ui.dialog.clone() else { panic!("the print window") };
    assert!(!form.listed.is_empty());
    a.ui.dialog = None;
    a.act(crate::Action::PrintItem(crate::PrintWhat::People(form.listed.clone())));
    assert_eq!(asked.borrow().printed.len(), 2);
    assert!(quatrelle_engine::print::text_of(&asked.borrow().printed[1].1).contains("(Name)"));
    asked.borrow_mut().answer = Some(PrintOutcome::Sent);
    frame(&ctx, &mut a, vec![]);
    // Tasks, on a desktop without a print window: saved where asked, opened in the viewer.
    let asked = Rc::new(RefCell::new(Asked::default()));
    let saves = dir.join("saved");
    a.services = Box::new(Printer { print: false, now: false, dir: saves.clone(), asked: asked.clone() });
    a.run("task.create", json!({"subject": "Paint the fence"}));
    a.run("view.module", json!({"name": "tasks"}));
    frame(&ctx, &mut a, vec![]);
    a.act(crate::Action::PrintItem(crate::PrintWhat::Tasks { list: String::new(), query: String::new(), completed: false }));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(asked.borrow().saves, vec!["Tasks.pdf".to_string()]);
    let saved = std::fs::read(saves.join("Tasks.pdf")).unwrap();
    assert!(quatrelle_engine::print::text_of(&saved).contains("(Paint the fence)"));
    assert_eq!(asked.borrow().opened, vec![saves.join("Tasks.pdf")]);
    let _ = std::fs::remove_dir_all(dir);
}

/// An event's form prints what it holds, unsaved, as Outlook prints an open form; nothing is
/// saved by it.
#[test]
fn an_open_form_prints_what_it_holds() {
    let (mut a, dir, asked) = reading("print-form", true);
    let mut f = crate::dialogs::pim_dialogs::EventForm::new(&a.session, Some(NOW));
    f.summary = "Plan the garden".into();
    f.location = "Room 4".into();
    let before = a.session.agenda(NOW - 86_400 * 30, NOW + 86_400 * 30).len();
    a.act(crate::Action::PrintItem(crate::PrintWhat::Form { name: f.summary.clone(), id: "event.exportPdf", params: f.params() }));
    {
        let asked = asked.borrow();
        assert_eq!(asked.printed.len(), 1);
        assert_eq!(asked.printed[0].0, "Plan the garden");
        let text = quatrelle_engine::print::text_of(&asked.printed[0].1);
        assert!(text.contains("(Plan the garden)") && text.contains("(Room 4)"), "{text}");
    }
    assert_eq!(a.session.agenda(NOW - 86_400 * 30, NOW + 86_400 * 30).len(), before, "nothing saved");
    // A title with slashes isn't a path: they stay, as `_` (issue #468), for a form as for a task.
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let made = a.session.run("task.create", &json!({"subject": "Budget 2026/27"})).unwrap();
    let uid = made["uid"].as_str().unwrap().to_string();
    let form = crate::PrintWhat::Form { name: "Plan 2026/27".into(), id: "event.exportPdf", params: f.params() };
    for what in [form, crate::PrintWhat::Task(uid)] {
        asked.borrow_mut().answer = Some(PrintOutcome::Sent);
        frame(&ctx, &mut a, vec![]);
        a.act(crate::Action::PrintItem(what));
    }
    let titles: Vec<String> = asked.borrow().printed.iter().skip(1).map(|p| p.0.clone()).collect();
    assert_eq!(titles, ["Plan 2026_27", "Budget 2026_27"]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Issue #323: with Print going to the system's print dialog, which shows no pages, Print
/// preview opens the message as it prints in the PDF viewer, whatever the system's printing
/// can do; it's beside Print in the message's ⋯ menu, and nothing is handed to the printer.
#[test]
fn print_preview_opens_it_as_it_prints_in_the_viewer() {
    let (mut a, dir, asked) = reading("print-preview", true);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    a.act(crate::Action::PrintPreview);
    let shown = {
        let asked = asked.borrow();
        assert!(asked.printed.is_empty() && asked.printed_now.is_empty(), "not handed to the printer");
        assert!(asked.saves.is_empty(), "nowhere asked to save");
        let shown = asked.opened.last().cloned().expect("opened in the viewer");
        assert!(std::fs::read(&shown).unwrap().starts_with(b"%PDF-"), "{shown:?}");
        shown
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&shown).unwrap().permissions().mode() & 0o777, 0o400, "handed over read-only: {shown:?}");
    }
    // The viewer may still have the last preview open (Windows won't write over it): the next
    // one goes to a numbered folder beside it, made for the occasion.
    let pdir = shown.parent().unwrap().to_path_buf();
    let name = shown.file_name().unwrap().to_owned();
    std::fs::remove_file(&shown).unwrap();
    std::fs::create_dir(&shown).unwrap();
    a.act(crate::Action::PrintPreview);
    let shown2 = {
        let asked = asked.borrow();
        asked.opened.last().cloned().expect("the next preview opened too")
    };
    assert_eq!(shown2, pdir.join("1").join(&name), "a numbered folder beside the occupied name: {shown2:?}");
    assert!(std::fs::read(&shown2).unwrap().starts_with(b"%PDF-"), "{shown2:?}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&shown2).unwrap().permissions().mode() & 0o777, 0o400, "read-only too: {shown2:?}");
        assert_eq!(std::fs::metadata(pdir.join("1")).unwrap().permissions().mode() & 0o777, 0o700, "the numbered folder is the user's alone");
    }
    std::fs::remove_file(&shown2).unwrap();
    std::fs::remove_dir(pdir.join("1")).unwrap();
    std::fs::remove_dir(&shown).unwrap();
    // Offered beside Print, in the message's ⋯ menu.
    let more = nodes(&ctx, &mut a).into_iter().find(|(l, _)| l == "More actions").map(|(_, r)| r.center()).expect("⋯");
    press(&ctx, &mut a, more);
    assert!(nodes(&ctx, &mut a).iter().any(|(l, _)| l == "Print preview"), "in the ⋯ menu");
    // And translated.
    crate::i18n::set_current(crate::i18n::Lang::from_code("de").unwrap());
    assert_ne!(crate::i18n::t("Print preview"), "Print preview");
    crate::i18n::set_current(crate::i18n::Lang::EN);
    let _ = std::fs::remove_dir_all(dir);
}

/// The same message previewed again, the viewer closed meanwhile: its PDF, Quatrelle's own and
/// handed over read-only, is written over where it was, not put in a numbered folder each time
/// (the twentieth was refused).
#[test]
fn a_print_preview_made_again_writes_over_the_last() {
    let (mut a, dir, asked) = reading("print-preview-again", true);
    // Another message than the test above previews, so that the two never share a file.
    let first_subject = a.session.list[0].subject.clone();
    let other = a.session.list.iter().find(|m| m.subject != first_subject && !m.subject.trim().is_empty()).map(|m| m.key.clone()).unwrap();
    a.run("list.open", json!({"key": other.to_id()}));
    let ctx = egui::Context::default();
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    a.act(crate::Action::PrintPreview);
    let first = asked.borrow().opened.last().cloned().expect("opened in the viewer");
    for _ in 0..3 {
        a.act(crate::Action::PrintPreview);
        let again = asked.borrow().opened.last().cloned().expect("opened again");
        assert_eq!(again, first, "written over where it was");
    }
    assert!(std::fs::read(&first).unwrap().starts_with(b"%PDF-"), "{first:?}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&first).unwrap().permissions().mode() & 0o777, 0o400, "still read-only: {first:?}");
    }
    // Windows: a viewer still holding the last (open to read, others let read only) can't have
    // it written over: the preview goes into a numbered folder beside it, and once the viewer
    // lets it go, the next is written where the first was again.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        assert!(std::fs::metadata(&first).unwrap().permissions().readonly(), "handed over read-only: {first:?}");
        const FILE_SHARE_READ: u32 = 1;
        let viewer = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&first).unwrap();
        a.act(crate::Action::PrintPreview);
        let beside = asked.borrow().opened.last().cloned().expect("opened while the viewer has the last");
        assert_eq!(beside.parent().and_then(|d| d.file_name()), Some(std::ffi::OsStr::new("1")), "{beside:?}");
        assert_eq!(beside.parent().and_then(|d| d.parent()), first.parent(), "beside the first: {beside:?}");
        assert_eq!(beside.file_name(), first.file_name());
        assert!(std::fs::read(&beside).unwrap().starts_with(b"%PDF-"), "{beside:?}");
        drop(viewer);
        a.act(crate::Action::PrintPreview);
        assert_eq!(asked.borrow().opened.last(), Some(&first), "the viewer closed: where it was again");
        std::fs::remove_file(&beside).unwrap();
    }
    std::fs::remove_file(&first).unwrap();
    let _ = std::fs::remove_dir_all(dir);
}
