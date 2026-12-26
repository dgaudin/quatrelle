// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What's sent from the print page, and by Quick print.

use super::*;

/// Print sends the document shown to the printer chosen, as it was chosen; once it's there the
/// status bar says so and the page goes.
#[test]
fn print_sends_the_pages_shown_to_the_printer_chosen() {
    let (mut a, dir, desk) = reading("print-send");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    ctrl_p(&ctx, &mut a);
    {
        let page = shown(&mut a);
        page.choose("Photo");
        (page.copies, page.sides) = (3, Sides::LongEdge);
    }
    settle(&ctx, &mut a);
    let shown_pdf = shown(&mut a).preview.shown.clone().unwrap().pdf;
    ask(&ctx, &mut a, Ask::Print);
    {
        let desk = desk.borrow();
        let [job] = desk.sent.as_slice() else { panic!("{} jobs", desk.sent.len()) };
        assert_eq!(job.pdf, *shown_pdf, "the very document shown");
        assert_eq!((job.printer.as_deref(), job.copies, job.sides), (Some("Photo"), 3, Some(Sides::LongEdge)));
        assert_eq!((job.paper, job.landscape), (quatrelle_engine::Paper::LETTER, false));
        assert!(!job.title.trim().is_empty());
    }
    assert!(shown(&mut a).sending, "the page waits for it");
    // Asked again meanwhile: not sent twice.
    ask(&ctx, &mut a, Ask::Print);
    assert_eq!(desk.borrow().sent.len(), 1);
    desk.borrow_mut().answer = Some(PrintOutcome::Sent);
    settle(&ctx, &mut a);
    assert_eq!(last_notice(&a), Some(("Sent to the printer".to_string(), false)));
    assert!(a.ui.print_page.is_none() && a.ui.backstage.is_none(), "back to the mail");
    // The printer chosen is offered again; the copies start over.
    ctrl_p(&ctx, &mut a);
    let page = shown(&mut a);
    assert_eq!((page.printer.as_deref(), page.copies), (Some("Photo"), 1));
    let _ = std::fs::remove_dir_all(dir);
}

/// Ctrl+P, then Enter: printed, as in Outlook; the first Enter alone, with nothing chosen.
#[test]
fn enter_prints_once_the_pages_are_shown() {
    let (mut a, dir, desk) = reading("print-enter");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    ctrl_p(&ctx, &mut a);
    settle(&ctx, &mut a);
    assert!(desk.borrow().sent.is_empty());
    frame(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)]);
    settle(&ctx, &mut a);
    assert_eq!(desk.borrow().sent.len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

/// The pages asked for alone are in what's sent; more copies than the printer makes by itself are
/// written in it, each starting on a sheet of its own.
#[test]
fn some_pages_and_copies_the_printer_cant_make() {
    let (mut a, dir, desk) = reading("print-some");
    let ctx = egui::Context::default();
    let body: String = (0..150).map(|i| format!("Row {i}\r\n")).collect();
    open_raw(&mut a, 9_991, format!("From: Ann <ann@news.example>\r\nSubject: Rows\r\n\r\n{body}").as_bytes());
    desk.borrow_mut().abilities.copies = Some(1);
    frame(&ctx, &mut a, vec![]);
    ctrl_p(&ctx, &mut a);
    let total = shown(&mut a).preview.pages().unwrap();
    assert!(total >= 3);
    {
        let page = shown(&mut a);
        (page.some, page.ranges) = (true, "2".into());
        (page.copies, page.sides) = (2, Sides::ShortEdge);
    }
    ask(&ctx, &mut a, Ask::Print);
    {
        let desk = desk.borrow();
        let raw = String::from_utf8_lossy(&desk.sent[0].pdf).into_owned();
        assert!(raw.contains("/Count 4 "), "page 2 and the blank behind it, twice");
        let text = quatrelle_engine::print::text_of(&desk.sent[0].pdf);
        assert!(text.contains(&format!("(2 / {total})")) && !text.contains("(Row 0)"));
        assert_eq!(desk.sent[0].copies, 1);
    }
    desk.borrow_mut().answer = Some(PrintOutcome::Cancelled);
    settle(&ctx, &mut a);
    assert!(!shown(&mut a).sending && shown(&mut a).error.is_none(), "cancelled: nothing is said");
    // Pages that aren't: said, nothing sent.
    for wrong in ["99-100", "two", ""] {
        shown(&mut a).ranges = wrong.into();
        ask(&ctx, &mut a, Ask::Print);
        assert!(shown(&mut a).error.is_some(), "{wrong}");
        assert_eq!(desk.borrow().sent.len(), 1, "{wrong}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A printer that refuses says why on the page, which stays, to be tried again; one stopped is
/// stopped.
#[test]
fn a_refusal_is_said_on_the_page() {
    let (mut a, dir, desk) = reading("print-refused");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    ctrl_p(&ctx, &mut a);
    ask(&ctx, &mut a, Ask::Print);
    desk.borrow_mut().answer = Some(PrintOutcome::Failed("lp: Destination \"Studio\" is not accepting jobs.".into()));
    settle(&ctx, &mut a);
    let page = shown(&mut a);
    assert!(!page.sending && page.error.as_deref().is_some_and(|e| e.contains("not accepting jobs")), "{:?}", page.error);
    ask(&ctx, &mut a, Ask::Print);
    assert_eq!(desk.borrow().sent.len(), 2, "tried again");
    ask(&ctx, &mut a, Ask::Stop);
    assert_eq!(desk.borrow().stopped, 1);
    let _ = std::fs::remove_dir_all(dir);
}

/// The system's print window, a PDF saved (its title's slashes kept as `_`, issue #468) and one
/// opened in the viewer, written read-only: the same document each time.
#[test]
fn the_other_ways_have_the_same_document() {
    let (mut a, dir, desk) = reading("print-ways");
    let ctx = egui::Context::default();
    open_raw(&mut a, 9_981, b"From: Ann <ann@news.example>\r\nSubject: Budget 2026/27\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nHello\r\n");
    frame(&ctx, &mut a, vec![]);
    ctrl_p(&ctx, &mut a);
    let pdf = shown(&mut a).preview.shown.clone().unwrap().pdf;
    ask(&ctx, &mut a, Ask::Save);
    settle(&ctx, &mut a);
    assert_eq!(desk.borrow().saves, ["Budget 2026_27.pdf"]);
    assert_eq!(std::fs::read(dir.join("saved/Budget 2026_27.pdf")).unwrap(), *pdf);
    for _ in 0..3 {
        ask(&ctx, &mut a, Ask::View);
    }
    let opened = desk.borrow().opened.clone();
    assert_eq!(opened.len(), 3);
    assert!(opened.iter().all(|p| *p == opened[0]), "written over where it was: {opened:?}");
    assert_eq!(std::fs::read(&opened[0]).unwrap(), *pdf);
    assert!(std::fs::metadata(&opened[0]).unwrap().permissions().readonly());
    // The viewer still has it (Windows won't write over it): a numbered folder beside it.
    let folder = opened[0].parent().unwrap().to_path_buf();
    std::fs::remove_file(&opened[0]).unwrap_or_default();
    std::fs::create_dir(&opened[0]).unwrap();
    ask(&ctx, &mut a, Ask::View);
    let beside = desk.borrow().opened.last().cloned().unwrap();
    assert_eq!(beside, folder.join("1").join(opened[0].file_name().unwrap()));
    std::fs::remove_dir(&opened[0]).unwrap();
    std::fs::remove_dir_all(folder.join("1")).unwrap();
    ask(&ctx, &mut a, Ask::Window);
    assert_eq!(desk.borrow().windowed.len(), 1);
    assert_eq!(desk.borrow().windowed[0], ("Budget 2026_27".to_string(), pdf.to_vec()));
    desk.borrow_mut().answer = Some(PrintOutcome::Failed("no portal".into()));
    settle(&ctx, &mut a);
    assert!(shown(&mut a).error.is_some());
    let _ = std::fs::remove_dir_all(dir);
}

/// In the browser there's no printer: the page shows the pages, and hands them over as a PDF.
#[test]
fn in_the_browser_the_pages_are_downloaded() {
    let (mut a, dir, desk) = reading("print-browser");
    (desk.borrow_mut().printers, desk.borrow_mut().window, desk.borrow_mut().downloads) = (Printers::NoWay, false, true);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    ctrl_p(&ctx, &mut a);
    ask(&ctx, &mut a, Ask::Save);
    let desk = desk.borrow();
    assert_eq!(desk.downloaded.len(), 1);
    assert!(desk.downloaded[0].0.ends_with(".pdf") && desk.downloaded[0].1.starts_with(b"%PDF"));
    assert_eq!(last_notice(&a), Some(("Downloaded as a PDF: print it from the viewer".to_string(), false)));
    let _ = std::fs::remove_dir_all(dir);
}

/// Quick print sends the message read to the default printer at once, nothing asked; where there's
/// no way to one, the page opens; refused, the page opens and says why.
#[test]
fn quick_print_goes_to_the_printer_at_once() {
    let (mut a, dir, desk) = reading("print-quick");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.act(crate::Action::QuickPrint);
    settle(&ctx, &mut a);
    {
        let desk = desk.borrow();
        assert_eq!(desk.sent.len(), 1);
        assert_eq!((desk.sent[0].printer.clone(), desk.sent[0].copies, desk.sent[0].sides), (None, 1, None), "as the default printer is set");
        assert!(desk.sent[0].pdf.starts_with(b"%PDF"));
    }
    assert!(a.ui.print_page.is_none(), "nothing asked");
    desk.borrow_mut().answer = Some(PrintOutcome::Sent);
    settle(&ctx, &mut a);
    assert_eq!(last_notice(&a), Some(("Sent to the printer".to_string(), false)));
    a.act(crate::Action::QuickPrint);
    settle(&ctx, &mut a);
    desk.borrow_mut().answer = Some(PrintOutcome::Failed("lp: Error - No default destination.".into()));
    settle(&ctx, &mut a);
    assert!(shown(&mut a).error.as_deref().is_some_and(|e| e.contains("No default destination")), "{:?}", shown(&mut a).error);
    a.ui.backstage = None;
    settle(&ctx, &mut a);
    assert!(a.ui.print_page.is_none());
    desk.borrow_mut().printers = Printers::NoWay;
    a.act(crate::Action::QuickPrint);
    settle(&ctx, &mut a);
    assert_eq!(desk.borrow().sent.len(), 2, "no way to a printer");
    assert!(shown(&mut a).preview.pages().is_some(), "the page instead");
    let _ = std::fs::remove_dir_all(dir);
}

/// An event's form prints what it holds, unsaved, as Outlook prints an open form; nothing is saved
/// by it, and a title with slashes isn't a path.
#[test]
fn an_open_form_prints_what_it_holds() {
    let (mut a, dir, desk) = reading("print-form");
    let ctx = egui::Context::default();
    let mut f = crate::dialogs::pim_dialogs::EventForm::new(&a.session, Some(NOW));
    f.summary = "Plan 2026/27".into();
    f.location = "Room 4".into();
    settle(&ctx, &mut a);
    let before = a.session.agenda(NOW - 86_400 * 30, NOW + 86_400 * 30).len();
    a.act(crate::Action::PrintForm(crate::PrintForm { name: f.summary.clone(), id: "event.exportPdf", params: f.params() }));
    settle(&ctx, &mut a);
    let (text, _) = printed_text(&mut a);
    assert!(text.contains("(Plan 2026/27)") && text.contains("(Room 4)"), "{text}");
    ask(&ctx, &mut a, Ask::Print);
    assert_eq!(desk.borrow().sent[0].title, "Plan 2026_27");
    assert_eq!(a.session.agenda(NOW - 86_400 * 30, NOW + 86_400 * 30).len(), before, "nothing saved");
    let _ = std::fs::remove_dir_all(dir);
}
