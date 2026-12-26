// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The print page: what it opens on, the pages it shows, what's chosen on it.

use super::*;
use quatrelle_engine::CalStyle;

/// Ctrl+P on the message read shows its pages here, on the system's paper: nothing sent, saved or
/// opened yet. Escape goes back to the mail.
#[test]
fn ctrl_p_shows_the_message_as_it_prints() {
    let (mut a, dir, desk) = reading("print-ctrl-p");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    ctrl_p(&ctx, &mut a);
    let subject = a.session.list[0].subject.clone();
    let first = subject.split(' ').next().unwrap().to_string();
    let (text, size) = printed_text(&mut a);
    assert!(text.contains(&format!("({first}")), "{first}: {text}");
    assert_eq!(size, LETTER, "on the system's paper");
    let page = shown(&mut a);
    assert_eq!((page.at.clone(), page.what.style()), (Place::Main, "memo"));
    assert_eq!(page.printer.as_deref(), Some("Studio_Laser"), "the default printer");
    assert_eq!(page.preview.drawn_pages(), [0], "its page is drawn here");
    {
        let desk = desk.borrow();
        assert!(desk.sent.is_empty() && desk.windowed.is_empty() && desk.saves.is_empty() && desk.opened.is_empty(), "nothing goes anywhere");
        assert_eq!(desk.papers, 1, "the paper asked for once");
    }
    frame(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    settle(&ctx, &mut a);
    assert!(a.ui.print_page.is_none() && a.ui.backstage.is_none(), "back to the mail");
    let _ = std::fs::remove_dir_all(dir);
}

/// Review 1.8, Z4-4: the system's paper is read off the window's thread. Not known yet, the pages
/// are on A4; they're laid out again on it as soon as it is, then it's asked for no more.
#[test]
fn a_paper_known_late_lays_the_pages_out_again() {
    let (mut a, dir, desk) = reading("print-paper-late");
    desk.borrow_mut().paper_late = 2;
    desk.borrow_mut().printers = Printers::NoWay;
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.act(crate::Action::Print);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(printed_text(&mut a).1, "0 0 595.28 841.89", "A4 until it's known");
    settle(&ctx, &mut a);
    assert_eq!(printed_text(&mut a).1, LETTER);
    assert_eq!(desk.borrow().papers, 3, "asked for until it's known");
    let _ = std::fs::remove_dir_all(dir);
}

/// ⋯ › Print in the reading pane's header does as Ctrl+P; Quick print is beside it.
#[test]
fn more_actions_has_print_and_quick_print() {
    let (mut a, dir, _) = reading("print-more");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let before: Vec<egui::Rect> = nodes(&ctx, &mut a).into_iter().filter(|(l, _)| l == "Print").map(|(_, r)| r).collect();
    let more = nodes(&ctx, &mut a).into_iter().find(|(l, _)| l == "More actions").map(|(_, r)| r.center()).expect("⋯");
    press(&ctx, &mut a, more);
    let menu = nodes(&ctx, &mut a);
    assert!(menu.iter().any(|(l, _)| l == "Quick print"));
    let item = menu.into_iter().find(|(l, r)| l == "Print" && !before.contains(r)).map(|(_, r)| r.center()).expect("the menu's Print");
    press(&ctx, &mut a, item);
    settle(&ctx, &mut a);
    assert!(shown(&mut a).preview.pages().is_some());
    let _ = std::fs::remove_dir_all(dir);
}

/// A message being written keeps Ctrl+P as it was: no print page, the draft as it was.
#[test]
fn ctrl_p_in_a_draft_prints_nothing() {
    let (mut a, dir, _) = reading("print-draft");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.run("mail.reply", json!({}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let body = a.session.compose.as_ref().map(|c| c.body.clone()).expect("a reply being written");
    ctrl_p(&ctx, &mut a);
    assert!(a.ui.print_page.is_none());
    assert_eq!(a.session.compose.as_ref().map(|c| c.body.clone()), Some(body), "the draft as it was");
    let _ = std::fs::remove_dir_all(dir);
}

/// Calendar, People and Tasks open on what they show, in the view's style and days; another style
/// chosen lays the pages out again in it, on its own page setup.
#[test]
fn calendar_people_and_tasks_print_what_they_show() {
    let (mut a, dir, _) = reading("print-pim");
    let ctx = egui::Context::default();
    a.run("view.module", json!({"name": "calendar"}));
    a.run("calendar.view", json!({"mode": "week"}));
    frame(&ctx, &mut a, vec![]);
    ctrl_p(&ctx, &mut a);
    let days = a.session.cal_days();
    let day = quatrelle_engine::model::dates::day_string;
    let What::Calendar { from, to, style } = shown(&mut a).what.clone() else { panic!("the calendar") };
    assert_eq!((from, to, style), (day(days.0), day(days.1 - 1), CalStyle::Week), "as the view shows them");
    let (text, size) = printed_text(&mut a);
    assert!(text.contains("stand-up)"), "the week's events: {text}");
    assert_eq!(size, LETTER);
    if let What::Calendar { style, .. } = &mut shown(&mut a).what {
        *style = CalStyle::TriFold;
    }
    shown(&mut a).changed = true;
    settle(&ctx, &mut a);
    let (text, size) = printed_text(&mut a);
    assert_eq!(size, "0 0 792.00 612.00", "three columns on a page on its side");
    assert!(text.contains("(Tasks)"));
    // Days that aren't: said, nothing shown.
    if let What::Calendar { from, .. } = &mut shown(&mut a).what {
        *from = "tomorrow".into();
    }
    shown(&mut a).changed = true;
    settle(&ctx, &mut a);
    assert!(shown(&mut a).broken.is_some() && shown(&mut a).preview.shown.is_none());
    // People: everyone listed.
    a.ui.backstage = None;
    a.run("view.module", json!({"name": "people"}));
    settle(&ctx, &mut a);
    ctrl_p(&ctx, &mut a);
    assert!(matches!(&shown(&mut a).what, What::People { listed, .. } if !listed.is_empty()));
    assert!(printed_text(&mut a).0.contains("(Name)"));
    a.ui.backstage = None;
    a.run("task.create", json!({"subject": "Paint the fence"}));
    a.run("view.module", json!({"name": "tasks"}));
    settle(&ctx, &mut a);
    ctrl_p(&ctx, &mut a);
    assert!(printed_text(&mut a).0.contains("(Paint the fence)"));
    let _ = std::fs::remove_dir_all(dir);
}

/// The list in the Table style: the whole of it, or the messages selected; with several selected,
/// the Memo style has each of them. With nothing read, it opens on the list.
#[test]
fn the_list_and_several_messages() {
    let (mut a, dir, _) = reading("print-list");
    let ctx = egui::Context::default();
    a.run("list.selectAll", json!({}));
    let n = a.session.own_messages().len();
    assert!(n > 2);
    frame(&ctx, &mut a, vec![]);
    ctrl_p(&ctx, &mut a);
    let memos = printed_text(&mut a).0;
    assert_eq!(memos.matches("(From:)").count(), n, "each message selected");
    if let What::Mail { table, only_selected, selected, .. } = &mut shown(&mut a).what {
        assert_eq!(selected.len(), n);
        selected.truncate(2);
        (*table, *only_selected) = (true, true);
    }
    shown(&mut a).changed = true;
    settle(&ctx, &mut a);
    let two = printed_text(&mut a).0;
    assert!(two.contains("(Subject)") && !two.contains("(From:)"), "a table: {two}");
    if let What::Mail { only_selected, .. } = &mut shown(&mut a).what {
        *only_selected = false;
    }
    shown(&mut a).changed = true;
    settle(&ctx, &mut a);
    assert!(printed_text(&mut a).0.matches("2026-").count() > two.matches("2026-").count(), "the whole list has more rows");
    // Nothing read nor selected: the list.
    a.ui.backstage = None;
    settle(&ctx, &mut a);
    a.session.reading = None;
    a.session.selection.clear();
    a.act(crate::Action::Print);
    settle(&ctx, &mut a);
    assert!(matches!(&shown(&mut a).what, What::Mail { table: true, open: None, .. }));
    let _ = std::fs::remove_dir_all(dir);
}

/// A style's page setup changed on the page lays its pages out again, and is kept for the style.
#[test]
fn the_page_setup_is_followed_and_kept() {
    let (mut a, dir, _) = reading("print-setup");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    ctrl_p(&ctx, &mut a);
    a.run("print.pageSetup", json!({"style": "memo", "landscape": true, "paper": "a4", "footer": ["none", "none", {"text": "Draft"}]}));
    settle(&ctx, &mut a);
    let (text, size) = printed_text(&mut a);
    assert_eq!(size, "0 0 841.89 595.28");
    assert!(text.contains("(Draft)") && !text.contains("(1 / 1)"), "{text}");
    // The printer that doesn't take the region's paper has its own, unless one is chosen.
    a.run("print.pageSetup", json!({"style": "memo", "reset": true}));
    shown(&mut a).abilities = Some(Abilities { papers: vec!["a5"], paper: Some("a5"), ..Default::default() });
    shown(&mut a).changed = true;
    settle(&ctx, &mut a);
    assert_eq!(printed_text(&mut a).1, "0 0 419.53 595.28");
    let _ = std::fs::remove_dir_all(dir);
}

/// A document of hundreds of pages: only those on screen are drawn, and those out of sight are let
/// go past a bound, however far it's scrolled; the page typed is gone to.
#[test]
fn a_long_document_stays_within_its_bound() {
    use crate::panes::print::preview::{KEPT_MAX, Zoom};
    let (mut a, dir, _) = reading("print-long");
    let ctx = egui::Context::default();
    let long = "One more line of it\r\n".repeat(60_000);
    open_raw(&mut a, 900, format!("From: zoe@studio.example\r\nTo: me@studio.example\r\nSubject: Long\r\n\r\n{long}").as_bytes());
    a.act(crate::Action::Print);
    frame(&ctx, &mut a, vec![]);
    if let What::Mail { open: Some(m), .. } = &mut shown(&mut a).what {
        // As one the reading pane has gone on from.
        m.key.uid = 1;
    }
    shown(&mut a).changed = true;
    settle(&ctx, &mut a);
    assert_eq!(shown(&mut a).preview.pages(), Some(500), "the most a document has");
    assert!(shown(&mut a).preview.drawn_pages().len() <= 3, "{:?}", shown(&mut a).preview.drawn_pages());
    shown(&mut a).preview.set_zoom(Zoom::By(3.0));
    for n in (0..40).chain([499]) {
        shown(&mut a).preview.go_to(n);
        settle(&ctx, &mut a);
        let page = shown(&mut a);
        // What's on screen is kept whatever it takes: two pages, each 2,200 dots wide at most.
        assert!(page.preview.kept() <= KEPT_MAX + 2 * 2_200 * 2_900 * 4, "{} bytes at {n}", page.preview.kept());
    }
    assert!(shown(&mut a).preview.at() >= 498 && shown(&mut a).preview.drawn_pages().contains(&499));
    let _ = std::fs::remove_dir_all(dir);
}

/// A message's attachments printed with it: a picture, a text, each page of a PDF, a message; the
/// others named as not printed. Hostile ones are refused without harm.
#[test]
fn the_attachments_are_printed_too() {
    use crate::panes::print::attached::{Attached, Printed};
    let (mut a, dir, _) = reading("print-files");
    let ctx = egui::Context::default();
    let png = {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(40, 20, image::Rgb([200, 30, 30])).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    };
    let doc = quatrelle_engine::print::Doc { title: "Budget".into(), body: "line\n".repeat(120), ..Default::default() };
    let pdf = quatrelle_engine::print::pdf(&doc, None).unwrap();
    let mut mail = b"From: Ann <ann@news.example>\r\nSubject: Files\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=part-of-it\r\n\r\n--part-of-it\r\nContent-Type: text/plain\r\n\r\nHere they are\r\n".to_vec();
    let eml = b"From: Bo <bo@news.example>\r\nSubject: Inside\r\n\r\nThe message inside\r\n";
    for (name, mime, data) in [
        ("poster.png", "image/png", png.as_slice()),
        ("budget.pdf", "application/pdf", pdf.as_slice()),
        ("notes.txt", "text/plain", b"First note\nSecond note" as &[u8]),
        ("inside.eml", "application/octet-stream", eml),
        ("plan.docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document", b"PK"),
        ("page.html", "text/html", b"<img src='https://tracker.example/x.png'>"),
        ("broken.pdf", "application/pdf", b"%PDF-1.7 not one"),
        ("broken.png", "image/png", b"\x89PNG\r\n\x1a\nnot one"),
    ] {
        let head = format!(
            "--part-of-it\r\nContent-Type: {mime}; name=\"{name}\"\r\nContent-Disposition: attachment; filename=\"{name}\"\r\nContent-Transfer-Encoding: binary\r\n\r\n"
        );
        mail.extend_from_slice(head.as_bytes());
        mail.extend_from_slice(data);
        mail.extend_from_slice(b"\r\n");
    }
    mail.extend_from_slice(b"--part-of-it--\r\n");
    open_raw(&mut a, 9_990, &mail);
    frame(&ctx, &mut a, vec![]);
    ctrl_p(&ctx, &mut a);
    assert!(!printed_text(&mut a).0.contains("(First note)"), "not until asked");
    shown(&mut a).files = true;
    settle(&ctx, &mut a);
    settle(&ctx, &mut a);
    let Attached::Made(made) = &shown(&mut a).attached else { panic!("made") };
    let how: Vec<(&str, &Printed)> = made.files.iter().map(|(n, p)| (n.as_str(), p)).collect();
    assert_eq!(
        how,
        [
            ("poster.png", &Printed::Whole),
            ("budget.pdf", &Printed::Whole),
            ("notes.txt", &Printed::Whole),
            ("inside.eml", &Printed::Whole),
            ("plan.docx", &Printed::NotDrawn),
            ("page.html", &Printed::NotDrawn),
            ("broken.pdf", &Printed::Unreadable),
            ("broken.png", &Printed::Unreadable),
        ]
    );
    let (text, _) = printed_text(&mut a);
    assert!(text.contains("(First note)") && text.contains("(The message inside)") && text.contains("(poster.png)"), "{text}");
    let pdf = shown(&mut a).preview.shown.clone().unwrap();
    let raw = String::from_utf8_lossy(&pdf.pdf).into_owned();
    // The PDF attached went in as pictures of its pages: none of its own objects.
    assert!(raw.matches("/Subtype /Image").count() >= 4 && !text.contains("(Budget)"));
    assert_eq!(pdf.pages, 1 + 1 + 3 + 1 + 1, "the message, the picture, the PDF's three pages, the text, the message inside");
    // The list chosen instead: they aren't printed after it.
    if let What::Mail { table, .. } = &mut shown(&mut a).what {
        *table = true;
    }
    shown(&mut a).changed = true;
    settle(&ctx, &mut a);
    assert!(!printed_text(&mut a).0.contains("(First note)"));
    let _ = std::fs::remove_dir_all(dir);
}

/// Right to left, narrow, light and dark: the page is drawn, and a language written from the right
/// has its pages start there.
#[test]
fn narrow_and_from_the_right() {
    let (mut a, dir, _) = reading("print-narrow");
    let ctx = egui::Context::default();
    a.ui.language = "he".into();
    a.ui.dark = Some(true);
    let narrow = |ctx: &egui::Context, a: &mut MailApp| {
        for _ in 0..6 {
            let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(620.0, 700.0))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| a.ui(ui));
            out.textures_delta.clear();
        }
    };
    narrow(&ctx, &mut a);
    a.act(crate::Action::Print);
    narrow(&ctx, &mut a);
    let page = shown(&mut a);
    assert!(page.preview.pages().is_some() && !page.preview.drawn_pages().is_empty(), "drawn under the choices");
    crate::i18n::set_current(crate::i18n::Lang::EN);
    let _ = std::fs::remove_dir_all(dir);
}
