// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: Calendar, People and Tasks on paper (upstream issue #329). The PDFs are
//! written without fonts, so their text reads as it is (Helvetica's `(Location) Tj`).

use super::*;
use quatrelle_model::ical::CalEvent;
use quatrelle_model::pim::{LOCAL, StoredEvent};

mod bodies;
mod styles;

/// A command's PDF: its text and its number of pages.
fn printed(s: &mut Session, id: &str, mut v: Value, name: &str) -> (String, usize, usize) {
    let path = std::env::temp_dir().join(format!("quatrelle-print-{name}-{}.pdf", std::process::id()));
    v["path"] = json!(path.to_string_lossy());
    s.run(id, &v).unwrap_or_else(|e| panic!("{id}: {e:?}"));
    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    let count = String::from_utf8_lossy(&bytes).split("/Count ").nth(1).and_then(|r| r.split_whitespace().next()?.parse().ok()).unwrap_or(0);
    (quatrelle_print::text_of(&bytes), count, bytes.len())
}

/// Whether the text draws these words on their own (a header's name with its colon).
fn has(text: &str, words: &str) -> bool {
    text.contains(&format!("({words})")) || text.contains(&format!("({words}:)"))
}

#[test]
fn an_event_prints_its_details_as_its_form_has_them() {
    let mut s = sample_session("print-event");
    let uid = s
        .run(
            "event.create",
            &json!({"summary": "Colour grading", "start": "2026-12-08T10:00", "end": "2026-12-08T12:30", "location": "Suite B",
                "attendees": "Zoe Park <zoe@studio.example>", "description": "Bring the reels."}),
        )
        .unwrap()["uid"]
        .as_str()
        .unwrap()
        .to_string();
    let (text, pages, _) = printed(&mut s, "event.exportPdf", json!({"uid": uid}), "event");
    for words in ["Colour grading", "Starts", "Ends", "Location", "Suite B", "Bring the reels."] {
        assert!(has(&text, words), "{words}: {text}");
    }
    assert!(text.contains("Zoe Park <zoe@studio.example> \\267 No answer yet") || text.contains("Zoe Park <zoe@studio.example>"), "{text}");
    assert_eq!(pages, 1);
    // What the open form shows, unsaved, is what prints; the event stays as it was.
    let (text, _, _) = printed(&mut s, "event.exportPdf", json!({"uid": uid, "summary": "Colour grading, take two"}), "event-form");
    assert!(has(&text, "Colour grading, take two"), "{text}");
    assert_eq!(s.find_event(&uid).unwrap().1.event.summary, "Colour grading");
    // The words are the window's.
    s.mail_words.print.word = |e| if e == "Location" { "Ort".into() } else { e.into() };
    let (text, _, _) = printed(&mut s, "event.exportPdf", json!({"uid": uid}), "event-de");
    assert!(has(&text, "Ort") && !has(&text, "Location"), "{text}");
    assert!(s.run("event.exportPdf", &json!({"uid": "nobody", "path": "/nonexistent/x.pdf"})).is_err());
    done(s);
}

#[test]
fn a_contact_and_the_people_print() {
    let mut s = sample_session("print-people");
    let uid = s
        .run(
            "contact.create",
            &json!({"name": "Ana Exemple", "emails": ["ana@studio.example"], "org": "Studio Exemple", "title": "Producer",
                "phones": [{"value": "+1 555 0100", "kind": "cell"}]}),
        )
        .unwrap()["uid"]
        .as_str()
        .unwrap()
        .to_string();
    let (text, pages, _) = printed(&mut s, "contact.exportPdf", json!({"uid": uid}), "contact");
    for words in ["Ana Exemple", "Company", "Studio Exemple", "Job title", "Producer", "ana@studio.example", "Mobile", "+1 555 0100"] {
        assert!(has(&text, words), "{words}: {text}");
    }
    assert_eq!(pages, 1);
    // Every detail the form has (upstream #324), each with its word.
    let more = json!({"uid": uid, "nickname": "Ani", "department": "Story", "profession": "Writer", "webPages": ["https://ana.example"],
        "ims": ["ana@chat.example"], "anniversary": "2010-06-05", "categories": ["Film", "VIP"]});
    let (text, _, _) = printed(&mut s, "contact.exportPdf", more, "contact-more");
    for words in [
        "Nickname",
        "Ani",
        "Department",
        "Story",
        "Profession",
        "Writer",
        "Web page",
        "https://ana.example",
        "Instant messaging",
        "ana@chat.example",
        "Anniversary",
        "Categories",
        "Film, VIP",
    ] {
        assert!(has(&text, words), "{words}: {text}");
    }
    let (text, pages, _) = printed(&mut s, "people.exportPdf", json!({"uids": [uid]}), "one");
    assert!(has(&text, "Ana Exemple") && has(&text, "Name") && has(&text, "Company"), "{text}");
    assert_eq!(pages, 1);
    // Many people go on over pages, under the list's headings on each.
    for i in 0..300 {
        s.run("contact.create", &json!({"name": format!("Person {i:03}"), "emails": [format!("p{i}@studio.example")]})).unwrap();
    }
    let (text, pages, _) = printed(&mut s, "people.exportPdf", json!({}), "all");
    assert!(pages > 3, "{pages}");
    assert_eq!(text.matches("(Name)").count(), pages, "the headings on each page");
    assert!(has(&text, "Person 000") && has(&text, "Person 299"));
    done(s);
}

#[test]
fn a_task_and_the_tasks_print() {
    let mut s = sample_session("print-tasks");
    let uid = s.run("task.create", &json!({"subject": "Paint the fence", "due": "2026-12-11", "importance": "high", "notes": "Two coats."})).unwrap()
        ["uid"]
        .as_str()
        .unwrap()
        .to_string();
    let done_uid = s.run("task.create", &json!({"subject": "Buy brushes"})).unwrap()["uid"].as_str().unwrap().to_string();
    s.run("task.complete", &json!({"uid": done_uid})).unwrap();
    let (text, pages, _) = printed(&mut s, "task.exportPdf", json!({"uid": uid}), "task");
    for words in ["Paint the fence", "Due date", "Fri 2026-12-11", "Status", "Not Started", "Priority", "High", "Two coats."] {
        assert!(has(&text, words), "{words}: {text}");
    }
    assert_eq!(pages, 1);
    let (text, pages, _) = printed(&mut s, "tasks.exportPdf", json!({}), "tasks");
    assert!(has(&text, "Tasks") && has(&text, "Subject") && has(&text, "Paint the fence"), "{text}");
    assert!(!has(&text, "Buy brushes"), "the completed one only when asked: {text}");
    assert_eq!(pages, 1);
    let (text, _, _) = printed(&mut s, "tasks.exportPdf", json!({"completed": true}), "tasks-all");
    assert!(has(&text, "Buy brushes") && has(&text, "Completed"), "{text}");
    done(s);
}

#[test]
fn the_calendar_prints_a_day_a_week_or_a_month_to_a_page() {
    let mut s = sample_session("print-calendar");
    s.run("event.create", &json!({"summary": "Edit review", "start": "2026-12-08T10:00", "end": "2026-12-08T11:00", "location": "Room 2"})).unwrap();
    s.run("event.create", &json!({"summary": "Wrap party", "start": "2026-12-18", "allDay": true})).unwrap();
    let print = |s: &mut Session, v: Value, name: &str| printed(s, "calendar.exportPdf", v, name);
    let (text, pages, _) = print(&mut s, json!({"style": "day", "from": "2026-12-07", "to": "2026-12-09"}), "days");
    assert_eq!(pages, 3, "a day to a page");
    assert!(has(&text, "Tuesday, 8 December 2026") && has(&text, "10:00") && has(&text, "Edit review"), "{text}");
    // With its hours down the side, the working hours at least, the event at its own.
    assert!(has(&text, "08:00") && has(&text, "16:00") && !has(&text, "07:00"), "{text}");
    assert!(text.contains("(10:00 \\226 11:00 \\267 Room 2)"), "its times and place under its title: {text}");
    // An hour an event falls in is shown too.
    s.run("event.create", &json!({"summary": "Early run", "start": "2026-12-09T06:30", "end": "2026-12-09T07:15"})).unwrap();
    let (text, _, _) = print(&mut s, json!({"style": "day", "from": "2026-12-09", "to": "2026-12-09"}), "early");
    assert!(has(&text, "06:00") && !has(&text, "05:00") && has(&text, "Early run"), "{text}");
    let (text, pages, _) = print(&mut s, json!({"style": "week", "from": "2026-12-07", "to": "2026-12-13"}), "week");
    assert_eq!(pages, 1);
    assert!(has(&text, "Tue") && has(&text, "2026-12-08") && has(&text, "Edit review"), "{text}");
    let (_, pages, _) = print(&mut s, json!({"style": "week", "from": "2026-12-07", "to": "2026-12-20"}), "weeks");
    assert_eq!(pages, 2, "a week to a page");
    let (text, pages, _) = print(&mut s, json!({"style": "month", "from": "2026-12-01", "to": "2026-12-31"}), "month");
    assert_eq!(pages, 1);
    assert!(has(&text, "December 2026") && has(&text, "Edit review") && has(&text, "Wrap party"), "{text}");
    let (text, pages, _) = print(&mut s, json!({"style": "month", "from": "2026-11-20", "to": "2026-12-10"}), "months");
    assert_eq!(pages, 2, "each month touched, whole");
    assert!(has(&text, "November 2026 \\226 December 2026") || has(&text, "November 2026"), "{text}");
    let (text, pages, _) = print(&mut s, json!({"style": "list", "from": "2026-12-01", "to": "2026-12-31"}), "list");
    assert!((1..=2).contains(&pages), "{pages}");
    assert!(has(&text, "Tuesday, 8 December 2026") && has(&text, "Room 2") && has(&text, "All day"), "{text}");
    // Without a style or days: the view's, its days.
    s.run("calendar.view", &json!({"mode": "day"})).unwrap();
    s.run("calendar.goto", &json!({"date": "2026-12-08"})).unwrap();
    let (text, pages, _) = print(&mut s, json!({}), "view");
    assert_eq!(pages, 1);
    assert!(has(&text, "Tuesday, 8 December 2026") && has(&text, "Edit review"), "{text}");
    for bad in [
        json!({"from": "2026-12-09", "to": "2026-12-08"}),
        json!({"from": "2026-01-01", "to": "2027-06-01"}),
        json!({"style": "poster"}),
        json!({"from": "tomorrow"}),
    ] {
        let mut v = bad.clone();
        v["path"] = json!("/nonexistent/x.pdf");
        assert!(matches!(s.run("calendar.exportPdf", &v), Err(CmdError::Params(_))), "{bad}");
    }
    done(s);
}

/// Ten thousand events on one day and ten thousand over the year print quickly, on a bounded
/// number of pages: each box says how many it leaves out.
#[test]
fn ten_thousand_events_print_in_bounds() {
    let mut s = sample_session("print-many");
    let day = crate::parse_local("2026-12-08", &s.clock).map(|(t, _)| s.clock.utc(t)).unwrap();
    let p = s.pim_mut("sample");
    for i in 0..10_000i64 {
        let start = day + 9 * 3600 + i % 600;
        let e = CalEvent { uid: format!("same-day-{i}"), summary: format!("Busy {i}"), start, end: start + 1800, ..Default::default() };
        p.events.push(StoredEvent { calendar: LOCAL.into(), event: e, ..Default::default() });
        let start = day + (i - 5_000) * 3_000;
        let e = CalEvent { uid: format!("year-{i}"), summary: "x".repeat(5_000), start, end: start + 600, ..Default::default() };
        p.events.push(StoredEvent { calendar: LOCAL.into(), event: e, ..Default::default() });
    }
    let started = std::time::Instant::now();
    let (text, pages, size) = printed(&mut s, "calendar.exportPdf", json!({"style": "day", "from": "2026-12-08", "to": "2026-12-08"}), "many-day");
    assert_eq!(pages, 1);
    assert!(text.contains(" more)"), "the box counts what it leaves out");
    assert!(size < 2 << 20, "{size}");
    let (_, pages, size) = printed(&mut s, "calendar.exportPdf", json!({"style": "month", "from": "2026-11-01", "to": "2026-12-31"}), "many-month");
    assert_eq!(pages, 2);
    assert!(size < 4 << 20, "{size}");
    let (_, pages, size) = printed(&mut s, "calendar.exportPdf", json!({"style": "list", "from": "2026-06-01", "to": "2027-05-31"}), "many-list");
    assert!(pages <= 500, "{pages}");
    assert!(size < 64 << 20, "{size}");
    let (_, pages, _) = printed(&mut s, "calendar.exportPdf", json!({"style": "week", "from": "2026-06-01", "to": "2027-05-31"}), "many-week");
    assert!(pages <= 53, "{pages}");
    assert!(started.elapsed().as_secs() < 120, "{:?}", started.elapsed());
    done(s);
}

/// PDFs were A4 whatever the paper: in the US, on Letter, the printer scaled them down. They're
/// laid out on the paper the window says, a message's too.
#[test]
fn pdfs_are_on_the_papers_size() {
    let mut s = sample_session("print-paper");
    let letter = "/MediaBox [0 0 612.00 792.00]";
    let a4 = "/MediaBox [0 0 595.28 841.89]";
    let calendar = |s: &Session| {
        let (from, to) = s.cal_days();
        String::from_utf8_lossy(&s.pdf_of(&s.calendar_doc(from, to, crate::CalStyle::Week)).unwrap()).into_owned()
    };
    assert!(calendar(&s).contains(a4), "A4 unless the window says");
    s.print_paper = crate::Paper::LETTER;
    assert!(calendar(&s).contains(letter));
    let people = s.people_doc(&[]);
    assert!(String::from_utf8_lossy(&s.pdf_of(&people).unwrap()).contains(letter), "a list too");
    let k = json!({"key": s.list[0].key.to_id()});
    s.run("list.open", &k).unwrap();
    assert!(String::from_utf8_lossy(&s.message_pdf().unwrap()).contains(letter), "a message's too");
}

/// Events that overlap share their column among themselves alone: a morning meeting keeps the
/// whole column when three overlap in the afternoon; an event shorter than it's drawn is taken
/// as long as it's drawn; one that starts as another ends doesn't overlap it.
#[test]
fn overlapping_events_share_their_group_s_lanes() {
    let at = |summary: &str, start: i64, end: i64| crate::AgendaItem { summary: summary.into(), start, end, ..Default::default() };
    let h = 3600;
    let day = [
        at("Breakfast", 8 * h, 9 * h),
        at("Review", 13 * h, 15 * h),
        at("Call", 13 * h + 1800, 14 * h),
        at("Lunch walk", 14 * h, 14 * h + 60),
        at("Tea", 15 * h, 16 * h),
        at("Ping", 16 * h, 16 * h + 60),
        at("Late call", 16 * h + 600, 17 * h),
    ];
    let todays: Vec<&crate::AgendaItem> = day.iter().collect();
    let laid: Vec<(&str, usize, usize)> =
        crate::side_by_side(&todays, 20 * 60).into_iter().map(|(i, lane, lanes)| (i.summary.as_str(), lane, lanes)).collect();
    assert_eq!(
        laid,
        vec![
            ("Breakfast", 0, 1),
            ("Review", 0, 2),
            ("Call", 1, 2),
            ("Lunch walk", 1, 2),
            ("Tea", 0, 1),
            // A minute long, drawn as twenty: the call ten minutes later goes beside it.
            ("Ping", 0, 2),
            ("Late call", 1, 2),
        ]
    );
    assert!(crate::side_by_side(&[], 0).is_empty());
}
