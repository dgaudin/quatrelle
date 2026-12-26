// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The print styles: the list of messages and messages one after the other, the calendar's
//! Tri-fold, the second time zone on paper, and each style's own page setup.

use super::*;
use crate::{PageMark, PageSetup};

fn boxes(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).split("/MediaBox [").nth(1).and_then(|b| b.split(']').next()).unwrap_or_default().to_string()
}

/// The list prints as it's shown: its headings, its columns in their order, a row to each message;
/// the ones named alone when they are.
#[test]
fn the_list_of_messages_prints_as_it_is_shown() {
    let mut s = sample_session("print-list");
    let shown = s.rows().iter().filter(|r| matches!(r, crate::Row::Message { .. })).count();
    let (text, pages, _) = printed(&mut s, "messages.exportPdf", json!({}), "list-mail");
    assert!(pages >= 1);
    for words in ["From", "Subject", "Received", "Size", "Categories"] {
        assert!(has(&text, words), "{words}: {text}");
    }
    let first = s.list[0].clone();
    let start: String = first.subject.split(' ').next().unwrap().into();
    assert!(text.contains(&format!("({start}")), "{start}: {text}");
    // Each row has its size, or its date: as many as the list shows.
    let year = text.matches("2026-").count();
    assert!(year >= shown, "{year} dates for {shown} rows");
    // A column left out of the list is left out of the paper.
    s.prefs.hidden_columns.insert("size".into());
    let (text, _, _) = printed(&mut s, "messages.exportPdf", json!({}), "list-less");
    assert!(!has(&text, "Size") && has(&text, "Subject"));
    // One added is on it too, with what it says.
    s.run("view.column", &json!({"name": "folder", "on": true})).unwrap();
    let (text, _, _) = printed(&mut s, "messages.exportPdf", json!({}), "list-more");
    assert!(has(&text, "In folder") && has(&text, "Categories") && text.matches("(Inbox)").count() >= shown, "{text}");
    s.run("view.column", &json!({"name": "folder", "on": false})).unwrap();
    let (text, pages, _) = printed(&mut s, "messages.exportPdf", json!({"keys": [first.key.to_id()]}), "list-one");
    assert_eq!((pages, text.matches("2026-").count()), (1, 2), "the row's date, and the day it's printed under the page: {text}");
    // The words are the window's, a folder's name too.
    s.mail_words.print.word = |e| if e == "Subject" { "Betreff".into() } else { e.into() };
    s.mail_words.print.folder = |e| if e == "Inbox" { "Posteingang".into() } else { e.into() };
    let (text, _, _) = printed(&mut s, "messages.exportPdf", json!({}), "list-de");
    assert!(has(&text, "Betreff") && has(&text, "Posteingang") && !has(&text, "Subject"), "{text}");
    for bad in [json!({"style": "poster"}), json!({"keys": "all"})] {
        assert!(matches!(s.printout("messages.exportPdf", &bad), Err(CmdError::Params(_))), "{bad}");
    }
    done(s);
}

/// Several messages one after the other, each on a page of its own as it prints alone; one whose
/// text isn't here is counted, not left out in silence.
#[test]
fn messages_print_one_after_the_other() {
    let mut s = sample_session("print-memos");
    let keys: Vec<quatrelle_model::MessageKey> = s.list.iter().take(3).map(|m| m.key.clone()).collect();
    let (doc, left) = s.memos(&keys).unwrap();
    assert_eq!((doc.next.len(), left), (2, 0));
    s.run("list.open", &json!({"key": keys[1].to_id()})).unwrap();
    assert_eq!(
        (s.message_doc().unwrap().body, s.message_doc().unwrap().blocks),
        (doc.next[0].body.clone(), doc.next[0].blocks.clone()),
        "as it prints alone"
    );
    let ids: Vec<String> = keys.iter().map(|k| k.to_id()).collect();
    let (text, pages, _) = printed(&mut s, "messages.exportPdf", json!({"style": "memo", "keys": ids}), "memos");
    assert!(pages >= 3 && text.matches("(From:)").count() == 3, "{pages}");
    let mut gone = keys.clone();
    gone.push(quatrelle_model::MessageKey { uid: 999_999, ..keys[0].clone() });
    assert_eq!(s.memos(&gone).unwrap().1, 1);
    let v = json!({"style": "memo", "keys": gone.iter().map(|k| k.to_id()).collect::<Vec<_>>()});
    assert!(s.printout("messages.exportPdf", &v).is_err(), "a command says it");
    assert!(s.memos(&[]).is_err());
    done(s);
}

/// The Tri-fold calendar: on a page on its side, the day's hours, the tasks to do and the week.
#[test]
fn a_day_its_tasks_and_its_week_in_three_columns() {
    let mut s = sample_session("print-trifold");
    s.run("event.create", &json!({"summary": "Edit review", "start": "2026-12-08T10:00", "end": "2026-12-08T11:00"})).unwrap();
    s.run("event.create", &json!({"summary": "Wrap party", "start": "2026-12-11T19:00", "end": "2026-12-11T23:00"})).unwrap();
    s.run("task.create", &json!({"subject": "Book the room", "due": "2026-12-09"})).unwrap();
    let days = json!({"style": "trifold", "from": "2026-12-08", "to": "2026-12-09"});
    let doc = s.printout("calendar.exportPdf", &days).unwrap();
    let bytes = s.pdf_of(&doc).unwrap();
    assert_eq!(boxes(&bytes), "0 0 841.89 595.28", "on its side");
    let text = quatrelle_print::text_of(&bytes);
    let (_, pages, _) = printed(&mut s, "calendar.exportPdf", days, "trifold");
    assert_eq!(pages, 2, "a page to a day");
    assert!(has(&text, "Tuesday, 8 December 2026") && has(&text, "Edit review") && has(&text, "09:00"), "the day: {text}");
    assert!(has(&text, "Tasks") && text.contains("Book the room"), "the tasks");
    assert!(has(&text, "Fri 2026-12-11") && has(&text, "Wrap party"), "the week");
    done(s);
}

/// The second time zone's hours print beside those here, as the Day and Week views show them:
/// each the hour its clocks show then, half hours too.
#[test]
fn the_second_time_zone_is_on_paper_too() {
    let mut s = sample_session("print-zone");
    let day = json!({"style": "day", "from": "2026-12-08", "to": "2026-12-08"});
    let (text, _, _) = printed(&mut s, "calendar.exportPdf", day.clone(), "zone-none");
    assert!(!has(&text, "15:30"));
    s.run("calendar.secondZone", &json!({"zone": "Asia/Kolkata", "label": "Delhi"})).unwrap();
    for (style, name) in [("day", "zone-day"), ("week", "zone-week")] {
        let mut v = day.clone();
        v["style"] = json!(style);
        let (text, pages, _) = printed(&mut s, "calendar.exportPdf", v, name);
        assert_eq!(pages, 1);
        // Ten here (UTC) is half past three there.
        assert!(has(&text, "Delhi") && has(&text, "10:00") && has(&text, "15:30"), "{style}: {text}");
    }
    done(s);
}

/// Each style has its own page setup, kept with the settings: what prints, what Quick print sends
/// and what's saved as a PDF follow it.
#[test]
fn each_style_has_its_page_setup() {
    let mut s = sample_session("print-setup");
    s.accounts[0].config.name = "Zoe Park".into();
    let set = |s: &mut Session, v: Value| s.run("print.pageSetup", &v);
    let v = set(
        &mut s,
        json!({"style": "table", "paper": "letter", "landscape": true, "margins": {"left": 10}, "header": ["title", "none", {"text": "Draft"}]}),
    );
    assert_eq!(v.unwrap()["margins"], json!({"top": 20.0, "right": 20.0, "bottom": 20.0, "left": 10.0}));
    let list = s.pdf_of(&s.list_doc(None)).unwrap();
    assert_eq!(boxes(&list), "0 0 792.00 612.00");
    let text = quatrelle_print::text_of(&list);
    assert!(has(&text, "Draft") && has(&text, "Zoe Park"), "who prints it is under a list: {text}");
    let k = json!({"key": s.list[0].key.to_id()});
    s.run("list.open", &k).unwrap();
    assert_eq!(boxes(&s.message_pdf().unwrap()), "0 0 595.28 841.89", "a message has its own");
    // Kept with the settings, and read back.
    let kept = serde_json::to_value(&s.prefs).unwrap();
    assert_eq!(kept["printSetups"].as_object().map(|o| o.len()), Some(1));
    let back: crate::Prefs = serde_json::from_value(kept).unwrap();
    assert_eq!(back.print_setups, s.prefs.print_setups);
    assert_eq!(back.print_setups.of("table").header[2], PageMark::Text("Draft".into()));
    // Its own again.
    set(&mut s, json!({"style": "table", "reset": true})).unwrap();
    assert_eq!(s.prefs.print_setups.of("table"), PageSetup::first("table"));
    assert!(serde_json::to_value(&s.prefs).unwrap().get("printSetups").is_none());
    for bad in [
        json!({"style": "poster"}),
        json!({}),
        json!({"style": "memo", "paper": "a9"}),
        json!({"style": "memo", "margins": 1000}),
        json!({"style": "memo", "margins": {"top": -1}}),
        json!({"style": "memo", "header": ["page"]}),
        json!({"style": "memo", "footer": ["page", "none", "everything"]}),
        json!({"style": "memo", "landscape": "yes"}),
    ] {
        assert!(matches!(set(&mut s, bad.clone()), Err(CmdError::Params(_))), "{bad}");
        assert_eq!(s.prefs.print_setups.of("memo"), PageSetup::first("memo"), "nothing changed by half: {bad}");
    }
    done(s);
}
