// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the review of the print page found (1.15): nothing goes to a printer nobody chose, nor any
//! page but those shown; what may have been printed is said; the window's thread reads no pile of
//! messages; a message that came encrypted doesn't tell the queue its subject.

use super::*;

/// The desktop's printing thread holds what it's given, from here on; [`let_go`] does it.
fn hold(desk: &Rc<RefCell<Desk>>) {
    desk.borrow_mut().held = Some(Vec::new());
}

/// What the printing thread held, done; how many there were.
fn let_go(desk: &Rc<RefCell<Desk>>) -> usize {
    let held = desk.borrow_mut().held.as_mut().map(std::mem::take).unwrap_or_default();
    let n = held.len();
    held.into_iter().for_each(|w| (w.run)());
    n
}

/// Everything held done, and what that leads to, until the page is up to date.
fn catch_up(ctx: &egui::Context, a: &mut MailApp, desk: &Rc<RefCell<Desk>>) {
    for _ in 0..12 {
        frame(ctx, a, vec![]);
        let_go(desk);
    }
    frame(ctx, a, vec![]);
    assert!(shown(a).up_to_date());
}

fn enter(ctx: &egui::Context, a: &mut MailApp) {
    frame(ctx, a, vec![key(Key::Enter, Modifiers::NONE)]);
    settle(ctx, a);
}

fn only(id: &str, default: bool) -> Printers {
    Printers::Found(vec![Printer { id: id.into(), default }])
}

/// M1: a printer that announced itself on the network, alone in the list, was picked, asked what it
/// can do, and given the message by Ctrl+P then Enter. Nothing is picked but the system's default
/// one, or the last one picked by hand: until then Print can't be pressed, and the page says why.
#[test]
fn a_printer_nobody_chose_is_neither_picked_nor_asked() {
    let (mut a, dir, desk) = reading("print-stranger");
    desk.borrow_mut().printers = only("Stranger", false);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    // Quick print has no default printer to go to: the page opens, and says so.
    a.act(crate::Action::QuickPrint);
    settle(&ctx, &mut a);
    assert!(shown(&mut a).error.as_deref().is_some_and(|e| e.contains("no default printer")), "{:?}", shown(&mut a).error);
    a.ui.backstage = None;
    settle(&ctx, &mut a);
    ctrl_p(&ctx, &mut a);
    assert_eq!(shown(&mut a).printer, None);
    enter(&ctx, &mut a);
    assert!(nodes(&ctx, &mut a).iter().any(|(l, _)| l == "No printer is chosen: pick the one to print on"));
    ask(&ctx, &mut a, Ask::Print);
    assert!(shown(&mut a).error.is_some());
    assert!(desk.borrow().sent.is_empty() && desk.borrow().asked.is_empty(), "{:?}", desk.borrow().asked);
    // Picked by hand: asked, printed on, and offered again.
    shown(&mut a).choose("Stranger");
    settle(&ctx, &mut a);
    assert_eq!(desk.borrow().asked, ["Stranger"]);
    enter(&ctx, &mut a);
    assert_eq!(desk.borrow().sent.len(), 1);
    desk.borrow_mut().answer = Some(PrintOutcome::Sent);
    settle(&ctx, &mut a);
    ctrl_p(&ctx, &mut a);
    assert_eq!(shown(&mut a).printer.as_deref(), Some("Stranger"));
    // Gone from the list: none is taken in its place.
    desk.borrow_mut().printers = only("Other", false);
    ask(&ctx, &mut a, Ask::Printers);
    assert_eq!((shown(&mut a).printer.clone(), desk.borrow().sent.len()), (None, 1));
    let _ = std::fs::remove_dir_all(dir);
}

/// The default printer, printed on without being picked, isn't taken for a choice: another made the
/// default is the one offered next.
#[test]
fn the_default_printer_isnt_a_choice_kept() {
    let (mut a, dir, desk) = reading("print-default");
    desk.borrow_mut().printers = only("Studio", true);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    ctrl_p(&ctx, &mut a);
    ask(&ctx, &mut a, Ask::Print);
    assert_eq!(desk.borrow().sent[0].printer.as_deref(), Some("Studio"));
    desk.borrow_mut().answer = Some(PrintOutcome::Sent);
    settle(&ctx, &mut a);
    let two = |id: &str, default| Printer { id: id.into(), default };
    desk.borrow_mut().printers = Printers::Found(vec![two("Studio", false), two("Desk", true)]);
    ctrl_p(&ctx, &mut a);
    assert_eq!(shown(&mut a).printer.as_deref(), Some("Desk"));
    // One that couldn't be asked for: said, not "no printer".
    desk.borrow_mut().printers = Printers::Unknown;
    ask(&ctx, &mut a, Ask::Printers);
    ask(&ctx, &mut a, Ask::Print);
    assert_eq!(desk.borrow().sent.len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

/// M2: while the pages were laid out again, Print sent the document from before the choice. It sends
/// what's shown, once that's what was asked for; Enter prints again then.
#[test]
fn only_what_the_preview_shows_is_sent() {
    let (mut a, dir, desk) = reading("print-stale");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    ctrl_p(&ctx, &mut a);
    let before = shown(&mut a).preview.shown.clone().unwrap().pdf;
    hold(&desk);
    if let What::Mail { table, .. } = &mut shown(&mut a).what {
        *table = true;
    }
    shown(&mut a).changed = true;
    settle(&ctx, &mut a);
    assert!(!shown(&mut a).up_to_date(), "being laid out");
    ask(&ctx, &mut a, Ask::Print);
    assert!(shown(&mut a).error.is_some() && !shown(&mut a).sending);
    enter(&ctx, &mut a);
    for other in [Ask::Window, Ask::Save, Ask::View] {
        ask(&ctx, &mut a, other);
    }
    {
        let desk = desk.borrow();
        assert!(desk.sent.is_empty() && desk.windowed.is_empty() && desk.saves.is_empty() && desk.opened.is_empty(), "not the one before");
    }
    catch_up(&ctx, &mut a, &desk);
    enter(&ctx, &mut a);
    catch_up(&ctx, &mut a, &desk);
    {
        let desk = desk.borrow();
        let [job] = desk.sent.as_slice() else { panic!("{} jobs", desk.sent.len()) };
        assert!(job.pdf != *before && quatrelle_engine::print::text_of(&job.pdf).contains("(Subject)"), "the list, as shown");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// M2: the attachments asked for, still being made ready, the message went without them; no longer
/// asked for, it went with them. A document that couldn't be made again leaves nothing to send.
#[test]
fn the_attachments_asked_for_are_waited_for() {
    let (mut a, dir, desk) = reading("print-stale-files");
    let ctx = egui::Context::default();
    let mail = b"From: Ann <ann@news.example>\r\nSubject: Files\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=part-of-it\r\n\r\n--part-of-it\r\nContent-Type: text/plain\r\n\r\nHere they are\r\n--part-of-it\r\nContent-Type: text/plain; name=\"notes.txt\"\r\nContent-Disposition: attachment; filename=\"notes.txt\"\r\n\r\nFirst note\r\n--part-of-it--\r\n";
    open_raw(&mut a, 9_992, mail);
    frame(&ctx, &mut a, vec![]);
    ctrl_p(&ctx, &mut a);
    hold(&desk);
    shown(&mut a).files = true;
    shown(&mut a).changed = true;
    // The message laid out again without them: they aren't there yet.
    settle(&ctx, &mut a);
    assert_eq!(let_go(&desk), 2, "the attachments and the message");
    hold(&desk);
    assert!(!shown(&mut a).up_to_date());
    ask(&ctx, &mut a, Ask::Print);
    assert!(desk.borrow().sent.is_empty());
    catch_up(&ctx, &mut a, &desk);
    // No longer: not the one with them.
    shown(&mut a).files = false;
    shown(&mut a).changed = true;
    ask(&ctx, &mut a, Ask::Print);
    assert!(desk.borrow().sent.is_empty());
    shown(&mut a).files = true;
    shown(&mut a).changed = true;
    catch_up(&ctx, &mut a, &desk);
    ask(&ctx, &mut a, Ask::Print);
    assert!(quatrelle_engine::print::text_of(&desk.borrow().sent[0].pdf).contains("(First note)"));
    desk.borrow_mut().answer = Some(PrintOutcome::Cancelled);
    settle(&ctx, &mut a);
    // What lays it out broke down (its work dropped): nothing is left to send.
    shown(&mut a).changed = true;
    settle(&ctx, &mut a);
    hold(&desk);
    settle(&ctx, &mut a);
    assert!(shown(&mut a).broken.is_some() && shown(&mut a).preview.shown.is_none());
    ask(&ctx, &mut a, Ask::Print);
    assert_eq!(desk.borrow().sent.len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

/// B3: several messages were read on the window's thread, again at each change of the page setup and
/// at each sending. They're read once, on the printing thread.
#[test]
fn several_messages_are_read_once_off_the_windows_thread() {
    let (mut a, dir, desk) = reading("print-off-thread");
    let ctx = egui::Context::default();
    a.run("list.selectAll", json!({}));
    settle(&ctx, &mut a);
    hold(&desk);
    let reads = |a: &MailApp| a.session.store.as_ref().map_or(0, |s| s.reads());
    let none = reads(&a);
    ctrl_p(&ctx, &mut a);
    assert_eq!((reads(&a), shown(&mut a).preview.pages()), (none, None), "nothing read here");
    catch_up(&ctx, &mut a, &desk);
    let once = reads(&a);
    assert!(once > none && shown(&mut a).preview.pages().is_some());
    a.run("print.pageSetup", json!({"style": "memo", "landscape": true}));
    settle(&ctx, &mut a);
    catch_up(&ctx, &mut a, &desk);
    assert_eq!(printed_text(&mut a).1, "0 0 792.00 612.00");
    (shown(&mut a).some, shown(&mut a).ranges) = (true, "2".into());
    ask(&ctx, &mut a, Ask::Print);
    catch_up(&ctx, &mut a, &desk);
    assert_eq!((desk.borrow().sent.len(), reads(&a)), (1, once), "not read again");
    let _ = std::fs::remove_dir_all(dir);
}

/// B4: Print was refused in the calendar, the contacts and the tasks while the message read was still
/// coming; in Mail it still is.
#[test]
fn the_other_modules_print_while_a_message_comes() {
    let (mut a, dir, _) = reading("print-still-coming");
    let ctx = egui::Context::default();
    settle(&ctx, &mut a);
    a.session.reading.as_mut().unwrap().text_first = true;
    a.act(crate::Action::Print);
    assert!(a.ui.print_page.is_none(), "the message isn't whole");
    for module in ["calendar", "people", "tasks"] {
        a.run("view.module", json!({"name": module}));
        a.act(crate::Action::Print);
        assert!(a.ui.print_page.take().is_some(), "{module}");
        a.ui.backstage = None;
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// B5: what was given up, or broke, on its way is said to be perhaps printed, not to have failed; a
/// server's words are shown on a line, cleaned and cut (B8).
#[test]
fn what_may_have_been_printed_is_said() {
    let (mut a, dir, desk) = reading("print-perhaps");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    ctrl_p(&ctx, &mut a);
    ask(&ctx, &mut a, Ask::Print);
    desk.borrow_mut().answer = Some(PrintOutcome::Perhaps("cancelled as it went".into()));
    settle(&ctx, &mut a);
    let page = shown(&mut a);
    assert!(!page.sending);
    assert_eq!(page.error.as_deref(), Some("It may have been printed: look at the printer's queue before you try again"));
    ask(&ctx, &mut a, Ask::Print);
    let hostile = format!("queue \u{202E}fdp.exe\u{7}\n\n{}", "z".repeat(5_000));
    desk.borrow_mut().answer = Some(PrintOutcome::Failed(hostile));
    settle(&ctx, &mut a);
    let said = shown(&mut a).error.clone().unwrap();
    assert!(said.contains("queue fdp.exe z") && said.chars().count() < 340 && !said.contains(['\u{202E}', '\u{7}', '\n']), "{said}");
    a.ui.backstage = None;
    settle(&ctx, &mut a);
    a.act(crate::Action::QuickPrint);
    settle(&ctx, &mut a);
    desk.borrow_mut().answer = Some(PrintOutcome::Perhaps("the print thread stopped".into()));
    settle(&ctx, &mut a);
    assert!(a.ui.print_page.is_none(), "not offered again at once");
    assert!(last_notice(&a).is_some_and(|(said, error)| error && said.contains("may have been printed")));
    let _ = std::fs::remove_dir_all(dir);
}

/// B7: closing while a document goes to the printer waits for it (the app, a moment at most), its
/// pages still being made too; not for the system's print window, which the user answers.
#[test]
fn closing_waits_for_what_goes_to_the_printer() {
    let (mut a, dir, desk) = reading("print-closing");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    assert!(!a.printing_closing(), "nothing to wait for");
    hold(&desk);
    a.act(crate::Action::QuickPrint);
    assert!(a.printing_closing() && desk.borrow().sent.is_empty(), "its pages are being made");
    let_go(&desk);
    assert!(a.printing_closing());
    assert_eq!(desk.borrow().sent.len(), 1, "given to the printer all the same");
    assert!(a.printing_closing());
    desk.borrow_mut().answer = Some(PrintOutcome::Sent);
    assert!(!a.printing_closing());
    desk.borrow_mut().held = None;
    ctrl_p(&ctx, &mut a);
    ask(&ctx, &mut a, Ask::Window);
    assert_eq!(desk.borrow().windowed.len(), 1);
    assert!(!a.printing_closing());
    let _ = std::fs::remove_dir_all(dir);
}

/// B9: the subject of a message that came encrypted was the print job's name, read by anyone who sees
/// the queue. The file saved keeps it: the user's own.
#[test]
fn an_encrypted_message_doesnt_tell_the_queue_its_subject() {
    use quatrelle_engine::{Lock, Security};
    let (mut a, dir, desk) = reading("print-encrypted");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let subject = a.session.list[0].subject.clone();
    a.session.reading.as_mut().unwrap().security = Some(Security { lock: Some(Lock::Open { authenticated: true }), ..Default::default() });
    a.act(crate::Action::QuickPrint);
    settle(&ctx, &mut a);
    desk.borrow_mut().answer = Some(PrintOutcome::Sent);
    settle(&ctx, &mut a);
    ctrl_p(&ctx, &mut a);
    ask(&ctx, &mut a, Ask::Save);
    settle(&ctx, &mut a);
    ask(&ctx, &mut a, Ask::Window);
    desk.borrow_mut().answer = Some(PrintOutcome::Cancelled);
    settle(&ctx, &mut a);
    ask(&ctx, &mut a, Ask::Print);
    let desk = desk.borrow();
    let titles: Vec<&str> = desk.sent.iter().map(|j| j.title.as_str()).chain(desk.windowed.iter().map(|(t, _)| t.as_str())).collect();
    assert_eq!(titles, ["Quatrelle"; 3]);
    assert!(desk.saves[0].contains(subject.rsplit(' ').next().unwrap()), "{:?}", desk.saves);
    let _ = std::fs::remove_dir_all(dir);
}

/// B10: more copies than one document holds went out fewer, nothing said: nothing is sent, and that's
/// said. A message longer than a document isn't sent unseen; its page says what's missing.
#[test]
fn past_the_bounds_nothing_is_half_printed() {
    let (mut a, dir, desk) = reading("print-bounds");
    let ctx = egui::Context::default();
    desk.borrow_mut().abilities.copies = Some(1);
    let body: String = (0..400).map(|i| format!("Row {i}\r\n")).collect();
    open_raw(&mut a, 9_993, format!("From: Ann <ann@news.example>\r\nSubject: Rows\r\n\r\n{body}").as_bytes());
    frame(&ctx, &mut a, vec![]);
    ctrl_p(&ctx, &mut a);
    assert!(shown(&mut a).preview.pages().is_some_and(|n| n > 5) && !shown(&mut a).cut);
    shown(&mut a).copies = 999;
    ask(&ctx, &mut a, Ask::Print);
    assert!(shown(&mut a).error.as_deref().is_some_and(|e| e.contains("more pages than one document holds")), "{:?}", shown(&mut a).error);
    assert!(desk.borrow().sent.is_empty() && !shown(&mut a).sending);
    a.ui.backstage = None;
    settle(&ctx, &mut a);
    let long = "Row\r\n".repeat(40_000);
    open_raw(&mut a, 9_994, format!("From: Ann <ann@news.example>\r\nSubject: Long\r\n\r\n{long}").as_bytes());
    a.act(crate::Action::QuickPrint);
    settle(&ctx, &mut a);
    assert!(desk.borrow().sent.is_empty(), "not half of it, unseen");
    assert!(shown(&mut a).cut && shown(&mut a).error.as_deref().is_some_and(|e| e.contains("more than 500 pages")), "{:?}", shown(&mut a).error);
    let _ = std::fs::remove_dir_all(dir);
}
