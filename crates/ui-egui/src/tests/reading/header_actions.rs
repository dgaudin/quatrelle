// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The reading pane's header as Outlook's: Reply | Reply all | Forward as one group, Assistant
//! and ⋯ beside it, at the sender's right in a wide pane; on a line of their own under the
//! header in a narrower one, their icons alone when even that is too narrow. Print and Save went
//! into ⋯, the assistant's three into Assistant.

use super::*;

pub(in crate::tests) mod edit_subject;

/// The sample's first message open in a window `width` wide, with a language model set or not;
/// the sender's name as the header writes it.
fn opened(name: &str, width: f32, llm: bool) -> (MailApp, std::path::PathBuf, egui::Vec2, String) {
    let (mut a, dir) = app(name);
    if llm {
        a.run("assistant.settings", json!({"url": "http://localhost:11434/v1", "model": "llama3"}));
    }
    let k = a.session.list.first().map(|m| m.key.clone()).unwrap();
    a.run("list.open", json!({"key": k.to_id()}));
    let sender = a.session.reading.as_ref().and_then(|r| r.parsed.as_ref()).map(|p| p.from.display().to_string()).unwrap_or_default();
    (a, dir, egui::vec2(width, 800.0), sender)
}

/// A name in Cc cut by the end of the line is underlined under the pointer where its words are,
/// on each of its lines: it was underlined under the whole width of the next line, and not at
/// all under its first part.
#[test]
fn a_name_cut_by_the_line_is_underlined_under_its_words_only() {
    const NAMES: [&str; 6] = [
        "Alexandra Montgomery-Fairweather",
        "Bartholomew Castellanos-Whitfield",
        "Constance Abernathy-Pemberton",
        "Dorothea Vanderbilt-Ashworth",
        "Evangeline Kowalczyk-Brightwater",
        "Fitzgerald Okonkwo-Harrington",
    ];
    let dir = std::env::temp_dir().join(format!("quatrelle-ui-cut-names-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    sample::seed_if_empty(&store, NOW).unwrap();
    let cc = NAMES.iter().enumerate().map(|(i, n)| format!("{n} <p{i}@studio.example>")).collect::<Vec<_>>().join(", ");
    let raw = format!(
        "From: Studio Shop <shop@studio.example>\r\nTo: Riley Moreno <riley@studio.example>\r\nCc: {cc}\r\nSubject: Cut names\r\n\
         Date: Wed, 22 Oct 2026 10:00:00 +0200\r\nMessage-ID: <cut-names@studio.example>\r\nMIME-Version: 1.0\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\r\nHello\r\n"
    );
    let account = quatrelle_engine::sample::SAMPLE_ACCOUNT;
    let mut fs = store.load_folder(account, "INBOX").unwrap();
    let uid = fs.uid_next.max(1);
    let key = MessageKey { account: account.into(), folder: "INBOX".into(), validity: fs.validity.max(1), uid };
    store.write_body(&key, raw.as_bytes()).unwrap();
    let flags = quatrelle_engine::model::Flags { seen: true, ..Default::default() };
    fs.messages.push(quatrelle_engine::mime::summary_from_full(raw.as_bytes(), key.clone(), flags, raw.len() as u32, NOW));
    fs.uid_next = uid + 1;
    store.save_folder(account, "INBOX", &fs).unwrap();
    let s = Session::open(Some(store), Clock::new(NOW, 0));
    let mut a = MailApp::new(s, Box::new(NullBackend), Box::new(NullServices(NOW)));
    a.run("list.open", json!({"key": key.to_id()}));
    let ctx = egui::Context::default();
    // A width where one of the names is cut by the end of its line.
    let cut = (0..80).map(|i| 1500.0 - 10.0 * i as f32).find_map(|w| {
        let size = egui::vec2(w, 800.0);
        settled_text_at(&ctx, &mut a, "Cut names", size)?;
        frame_shapes(&ctx, &mut a, vec![], size).into_iter().find_map(|s| match s {
            egui::Shape::Text(t) if NAMES.contains(&t.galley.text()) && t.galley.rows.iter().filter(|r| !r.glyphs.is_empty()).count() == 2 => {
                Some((size, t.pos, t.galley))
            }
            _ => None,
        })
    });
    let (size, pos, galley) = cut.expect("a width where a name is cut by the end of its line");
    let rows: Vec<egui::Rect> =
        galley.rows.iter().filter(|r| !r.glyphs.is_empty()).map(|r| r.rect_without_leading_space().translate(pos.to_vec2())).collect();
    let first = rows.first().copied().expect("the name's first line");
    frame_sized(&ctx, &mut a, vec![Event::PointerMoved(first.center())], size);
    let shapes = frame_shapes(&ctx, &mut a, vec![], size);
    let (top, bottom) = (rows.iter().map(|r| r.top()).fold(f32::MAX, f32::min), rows.iter().map(|r| r.bottom()).fold(f32::MIN, f32::max));
    let (left, right) = (rows.iter().map(|r| r.left()).fold(f32::MAX, f32::min), rows.iter().map(|r| r.right()).fold(f32::MIN, f32::max));
    let lines: Vec<[egui::Pos2; 2]> = shapes
        .iter()
        .filter_map(|s| match s {
            egui::Shape::LineSegment { points, .. }
                if (points[0].y - points[1].y).abs() < 0.5
                    && points[0].y > top
                    && points[0].y < bottom + 3.0
                    && points[0].x.min(points[1].x) < right
                    && points[0].x.max(points[1].x) > left =>
            {
                Some(*points)
            }
            _ => None,
        })
        .collect();
    assert!(!lines.is_empty(), "the name is underlined under the pointer");
    for [p, q] in &lines {
        let (l, r) = (p.x.min(q.x), p.x.max(q.x));
        assert!(
            rows.iter().any(|row| (row.bottom() - p.y).abs() < 3.0 && l >= row.left() - 1.0 && r <= row.right() + 1.0),
            "an underline from {l} to {r} at {} is under the name's words ({rows:?})",
            p.y
        );
    }
    for row in &rows {
        assert!(lines.iter().any(|[p, _]| (row.bottom() - p.y).abs() < 3.0), "each of the name's lines is underlined: {row:?} in {lines:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_reply_group_sits_at_the_senders_right_in_a_wide_pane() {
    let (mut a, dir, size, sender) = opened("head-wide", 2000.0, true);
    let ctx = egui::Context::default();
    let group = settled_text_at(&ctx, &mut a, "Reply all", size).expect("the reply group");
    let shapes = frame_shapes(&ctx, &mut a, vec![], size);
    let from = text_at(&shapes, &sender).expect("the sender");
    assert!((group.y - from.y).abs() < 12.0 && group.x > from.x + 200.0, "at the sender's right: {group:?} {from:?}");
    let assistant = text_at(&shapes, "Assistant").expect("Assistant beside the group");
    assert!((assistant.y - group.y).abs() < 2.0 && assistant.x > group.x);
    for gone in ["Print", "Save", "Summarize"] {
        assert!(text_at(&shapes, gone).is_none(), "{gone} is in a menu now");
    }
    click_at(&ctx, &mut a, assistant, 1, size);
    assert!(settled_text_at(&ctx, &mut a, "Summarize", size).is_some(), "Assistant's menu");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_reply_group_goes_under_the_header_when_the_pane_is_narrower() {
    let (mut a, dir, size, sender) = opened("head-narrow", 1280.0, true);
    let ctx = egui::Context::default();
    let group = settled_text_at(&ctx, &mut a, "Reply all", size).expect("the reply group, with its words");
    let from = text_at(&frame_shapes(&ctx, &mut a, vec![], size), &sender).expect("the sender");
    assert!(group.y > from.y + 30.0, "under the header: {group:?} {from:?}");
    let _ = std::fs::remove_dir_all(dir);
}

const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);

/// The text a frame drew, on every layer (a card and its menu are popups).
fn texts(shapes: &[egui::Shape]) -> Vec<String> {
    shapes
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

/// A right click at `at`, and the frames that settle the popups.
fn right_click(ctx: &egui::Context, a: &mut MailApp, at: egui::Pos2) {
    for _ in 0..20 {
        frame_sized(ctx, a, vec![], SIZE);
    }
    frame_sized(ctx, a, vec![Event::PointerMoved(at)], SIZE);
    let button = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
    frame_sized(ctx, a, vec![button(true)], SIZE);
    frame_sized(ctx, a, vec![button(false)], SIZE);
    for _ in 0..10 {
        frame_sized(ctx, a, vec![], SIZE);
    }
}

/// The sample's first message open, its sender in an address book with a company: the app, the
/// folder, the sender's name, and the contact's uid.
fn opened_for_card(name: &str) -> (MailApp, std::path::PathBuf, String, String) {
    let (mut a, dir) = app(name);
    let key = a.session.list.first().expect("a message").key.clone();
    a.run("list.open", json!({"key": key.to_id()}));
    let from = a.session.reading.as_ref().and_then(|r| r.parsed.as_ref()).map(|p| p.from.clone()).expect("the sender");
    let made = a
        .session
        .run("contact.create", &json!({"name": from.display(), "emails": [from.email.clone()], "org": "Studio Lantern", "title": "Producer"}))
        .expect("the contact");
    let uid = made["uid"].as_str().expect("its uid").to_string();
    (a, dir, from.display().to_string(), uid)
}

#[test]
fn a_right_click_shows_the_contact_card_and_its_actions() {
    let (mut a, dir, sender, _) = opened_for_card("contact-card-menu");
    let ctx = egui::Context::default();
    let at = settled_text_at(&ctx, &mut a, &sender, SIZE).expect("the sender");
    right_click(&ctx, &mut a, at);
    let shown = texts(&frame_shapes(&ctx, &mut a, vec![], SIZE));
    assert!(shown.iter().any(|t| t == "Send email"), "the card's action: {shown:?}");
    assert!(shown.iter().any(|t| t == "Open in People"), "the contact's People action: {shown:?}");
    assert!(shown.iter().any(|t| t == "Open business card"), "the business card action: {shown:?}");
    assert!(shown.iter().any(|t| t == "Copy address"), "the menu's action: {shown:?}");
    assert!(shown.iter().any(|t| t == "Show more"), "the arrow's words: {shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_arrow_unfolds_the_contact_card() {
    let (mut a, dir, sender, _) = opened_for_card("contact-card-unfold");
    let ctx = egui::Context::default();
    let at = settled_text_at(&ctx, &mut a, &sender, SIZE).expect("the sender");
    right_click(&ctx, &mut a, at);
    let more = settled_text_at(&ctx, &mut a, "Show more", SIZE).expect("the card's arrow");
    click_at(&ctx, &mut a, more, 1, SIZE);
    let shown = texts(&frame_shapes(&ctx, &mut a, vec![], SIZE));
    assert!(shown.iter().any(|t| t == "Organisation"), "the work section: {shown:?}");
    assert!(shown.iter().any(|t| t == "Company: Studio Lantern"), "the company: {shown:?}");
    assert!(shown.iter().any(|t| t == "Show less"), "the arrow turned: {shown:?}");
    // It folds back.
    let less = settled_text_at(&ctx, &mut a, "Show less", SIZE).expect("the arrow again");
    click_at(&ctx, &mut a, less, 1, SIZE);
    let shown = texts(&frame_shapes(&ctx, &mut a, vec![], SIZE));
    assert!(!shown.iter().any(|t| t == "Organisation"), "folded again: {shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn open_in_people_shows_the_persons_card() {
    let (mut a, dir, _, uid) = opened_for_card("contact-card-people");
    a.act(crate::Action::OpenPerson { uid: uid.clone(), cards: false });
    assert_eq!(a.session.module, quatrelle_engine::Module::People);
    assert!(a.ui.person.is_some() && a.ui.person == a.session.contact_ref(&uid));
    assert_eq!(a.session.prefs.people_view, crate::panes::people::PeopleView::People);
    a.act(crate::Action::OpenPerson { uid: uid.clone(), cards: true });
    assert_eq!(a.session.prefs.people_view, crate::panes::people::PeopleView::Cards);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_click_shows_the_contact_card() {
    let (mut a, dir, sender, _) = opened_for_card("contact-card-click");
    let ctx = egui::Context::default();
    let at = settled_text_at(&ctx, &mut a, &sender, SIZE).expect("the sender");
    click_at(&ctx, &mut a, at, 1, SIZE);
    let shown = texts(&frame_shapes(&ctx, &mut a, vec![], SIZE));
    assert!(shown.iter().any(|t| t == "Send email"), "the card: {shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A backend that keeps the jobs the app hands it, to see what a click asked for.
type Handed = std::rc::Rc<std::cell::RefCell<Vec<quatrelle_engine::model::Job>>>;

struct Recorder(Handed);

impl crate::Backend for Recorder {
    fn submit(&mut self, job: quatrelle_engine::model::Job) {
        self.0.borrow_mut().push(job);
    }

    fn poll(&mut self) -> Vec<MailEvent> {
        Vec::new()
    }
}

/// Where a screen reader tells the control named `label` to be (the ⋯ pill draws no text); the
/// last of them, when a popup is open on top.
fn node_at(ctx: &egui::Context, a: &mut MailApp, size: egui::Vec2, label: &str) -> Option<egui::Pos2> {
    // The last frame's position: the header's action row moves while the pane settles (a row
    // beside the sender, or under it when it has no room), and a click needs where it ended up.
    let mut found = None;
    for _ in 0..10 {
        let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| a.ui(ui));
        out.textures_delta.clear();
        if let Some(at) = out.platform_output.accesskit_update.and_then(|tree| {
            tree.nodes
                .iter()
                .filter_map(|(_, n)| {
                    let name = n.label().or(n.value())?.to_string();
                    let at = n.bounds().map(|b| egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32));
                    Some((name, at))
                })
                .filter(|(n, _)| n == label)
                .filter_map(|(_, at)| at)
                .next_back()
        }) {
            found = Some(at);
        }
    }
    found
}

/// Every place a screen reader tells the control named `label` to be (the last is the one on
/// top: a popup's entry over the ribbon's button).
fn nodes_all(ctx: &egui::Context, a: &mut MailApp, size: egui::Vec2, label: &str) -> Vec<egui::Pos2> {
    for _ in 0..10 {
        let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| a.ui(ui));
        out.textures_delta.clear();
        if let Some(tree) = out.platform_output.accesskit_update {
            let all: Vec<egui::Pos2> = tree
                .nodes
                .iter()
                .filter_map(|(_, n)| {
                    let name = n.label().or(n.value())?.to_string();
                    let at = n.bounds().map(|b| egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32));
                    Some((name, at))
                })
                .filter(|(n, _)| n == label)
                .filter_map(|(_, at)| at)
                .collect();
            if !all.is_empty() {
                return all;
            }
        }
    }
    Vec::new()
}

/// Outlook's translate, where Outlook puts it: the reading pane's ⋯ menu and the Assistant
/// menu, and the Home ribbon's Find group's big button — greyed out without a language model in
/// Options (the Assistant menu itself doesn't exist then), and while an answer to a question
/// is still waited for; with a model and a message open, each asks the model for the message
/// being read.
#[test]
fn translate_is_in_the_more_menu_the_assistant_menu_and_the_ribbons_find_group() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let asked = |handed: &Handed| handed.borrow().iter().any(|j| matches!(j, quatrelle_engine::model::Job::AskLlm { .. }));
    let asked_id = |handed: &Handed| {
        handed.borrow().iter().find_map(|j| match j {
            quatrelle_engine::model::Job::AskLlm { id, .. } => Some(*id),
            _ => None,
        })
    };
    // With a model set in Options: ⋯ › Translate the message asks the model.
    let (mut a, dir, size, _) = opened("translate-more", 2000.0, true);
    let handed = Handed::default();
    a.backend = Box::new(Recorder(handed.clone()));
    a.session.take_jobs();
    handed.borrow_mut().clear();
    let more = node_at(&ctx, &mut a, size, "More actions").expect("the ⋯ pill");
    click_at(&ctx, &mut a, more, 1, size);
    let item = node_at(&ctx, &mut a, size, "Translate the message").expect("⋯ › Translate the message");
    click_at(&ctx, &mut a, item, 1, size);
    let first = asked_id(&handed).expect("the model is asked");
    // While the answer is still out, the ribbon's button is greyed: clicking it asks nothing and
    // doesn't replace the question.
    handed.borrow_mut().clear();
    let t = settled_text_at(&ctx, &mut a, "Translate", size).expect("the ribbon's Translate, in the Find group");
    click_at(&ctx, &mut a, t, 1, size);
    assert!(!asked(&handed), "greyed while an answer is waited for: nothing is asked");
    assert_eq!(a.session.assistant.as_ref().map(|x| x.id), Some(first), "the question is kept");
    // The answer comes: the ribbon's button asks again.
    a.session.apply(quatrelle_engine::model::Event::LlmAnswered { id: first, text: "Voici le message.".into(), error: None });
    click_at(&ctx, &mut a, t, 1, size);
    let second = asked_id(&handed).expect("the ribbon's Translate asks once the answer came");
    // The Assistant menu's own entry (the popup's node, on top of the ribbon's button) — not
    // greyed once that question's answer has come: it asks.
    a.session.apply(quatrelle_engine::model::Event::LlmAnswered { id: second, text: "Hello.".into(), error: None });
    handed.borrow_mut().clear();
    let assistant = settled_text_at(&ctx, &mut a, "Assistant", size).expect("Assistant beside the group");
    click_at(&ctx, &mut a, assistant, 1, size);
    // The menu's own Translate: a second node of that name, on top of the ribbon's button.
    let entries = nodes_all(&ctx, &mut a, size, "Translate");
    assert!(entries.len() >= 2, "the Assistant menu's Translate besides the ribbon's: {entries:?}");
    click_at(&ctx, &mut a, *entries.last().unwrap(), 1, size);
    assert!(asked(&handed), "the Assistant menu's Translate asks");
    let _ = std::fs::remove_dir_all(dir);
    // Without a model: ⋯ still offers it, greyed — clicking it asks nothing; the ribbon's too.
    // (The Assistant menu doesn't exist without a model.)
    let (mut a, dir, size, _) = opened("translate-greyed", 2000.0, false);
    let handed = Handed::default();
    a.backend = Box::new(Recorder(handed.clone()));
    a.session.take_jobs();
    handed.borrow_mut().clear();
    let more = node_at(&ctx, &mut a, size, "More actions").expect("the ⋯ pill");
    click_at(&ctx, &mut a, more, 1, size);
    let item = node_at(&ctx, &mut a, size, "Translate the message").expect("⋯ still offers it, greyed");
    click_at(&ctx, &mut a, item, 1, size);
    assert!(!asked(&handed), "greyed out: nothing is asked");
    let t = settled_text_at(&ctx, &mut a, "Translate", size).expect("the ribbon still draws it, greyed");
    click_at(&ctx, &mut a, t, 1, size);
    assert!(!asked(&handed), "the ribbon's is greyed too");
    let _ = std::fs::remove_dir_all(dir);
}

/// The ribbon's Translate is greyed out without a message open (a model set in Options alone
/// doesn't enable it): clicking it asks nothing.
#[test]
fn the_ribbons_translate_is_greyed_without_a_message_open() {
    let (mut a, dir) = app("translate-no-message");
    let handed = Handed::default();
    a.backend = Box::new(Recorder(handed.clone()));
    a.run("assistant.settings", json!({"url": "http://localhost:11434/v1", "model": "llama3"}));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let size = egui::vec2(2000.0, 800.0);
    let t = settled_text_at(&ctx, &mut a, "Translate", size).expect("the ribbon's Translate is drawn");
    click_at(&ctx, &mut a, t, 1, size);
    assert!(handed.borrow().iter().all(|j| !matches!(j, quatrelle_engine::model::Job::AskLlm { .. })), "greyed: nothing is asked");
    let _ = std::fs::remove_dir_all(dir);
}

/// A message made into an event or a task of the user's own from the reading pane's ⋯ menu:
/// its subject and text go in, the task due on the day its follow-up flag is.
#[test]
fn a_message_makes_an_event_or_a_task_from_the_more_menu() {
    let (mut a, dir, size, _) = opened("more-event-task", 1600.0, false);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let k = a.session.list.iter().find(|m| m.subject.contains("winter group show")).map(|m| m.key.clone()).unwrap();
    a.run("list.open", json!({ "key": k.to_id() }));
    let due = quatrelle_engine::model::dates::today(&a.session.clock) + 3;
    a.session.follow_up_selection(Some(due), false).unwrap();
    // ⋯ has Create task and Create event.
    let more = node_at(&ctx, &mut a, size, "More actions").expect("the ⋯ pill");
    click_at(&ctx, &mut a, more, 1, size);
    let task_item = node_at(&ctx, &mut a, size, "Create task").expect("⋯ › Create task");
    assert!(node_at(&ctx, &mut a, size, "Create event").is_some(), "⋯ › Create event");
    // Create task: the message's subject the title, its text the notes, the flag's day the due.
    click_at(&ctx, &mut a, task_item, 1, size);
    let uid = a.ui.tasks.selected.clone().expect("the task made is shown in Tasks");
    let made = a.session.find_task(&uid).expect("the task").task;
    assert_eq!(made.subject, "Open call: winter group show");
    assert!(made.notes.contains("Dear artists"), "{}", made.notes);
    assert_eq!(made.due, Some(due), "the follow-up flag's day");
    // Create event: its subject the event's, its text the description, no one invited. (The
    // menu's item shares the task item's click wiring, proven above; the form it opens:)
    let parsed = a.session.reading.as_ref().and_then(|r| r.parsed.clone()).expect("read");
    a.act(crate::Action::Dialog(crate::Dialog::event_from(&a.session, &parsed)));
    let Some(crate::Dialog::Event(f)) = &a.ui.dialog else { panic!("an event's form: {:?}", a.ui.dialog.is_some()) };
    assert_eq!((f.summary.as_str(), f.guests.as_str()), ("Open call: winter group show", ""), "no one invited");
    assert!(f.description.contains("Dear artists"), "{}", f.description);
    let _ = std::fs::remove_dir_all(dir);
}

/// A long To folds to what fits on one line with "+N more" (upstream #430); the link unfolds all
/// the names with "Show fewer", which folds it back.
#[test]
fn a_long_to_folds_to_one_line_and_unfolds() {
    let dir = std::env::temp_dir().join(format!("quatrelle-ui-fold-to-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    sample::seed_if_empty(&store, NOW).unwrap();
    let to = (0..38).map(|i| format!("Person Number {i:02} Longname <p{i:02}@studio.example>")).collect::<Vec<_>>().join(", ");
    let raw = format!(
        "From: Studio Shop <shop@studio.example>\r\nTo: {to}\r\nSubject: Many recipients\r\n\
         Date: Wed, 22 Oct 2026 10:00:00 +0200\r\nMessage-ID: <many@studio.example>\r\nMIME-Version: 1.0\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\r\nHello\r\n"
    );
    let account = quatrelle_engine::sample::SAMPLE_ACCOUNT;
    let mut fs = store.load_folder(account, "INBOX").unwrap();
    let uid = fs.uid_next.max(1);
    let key = MessageKey { account: account.into(), folder: "INBOX".into(), validity: fs.validity.max(1), uid };
    store.write_body(&key, raw.as_bytes()).unwrap();
    let flags = quatrelle_engine::model::Flags { seen: true, ..Default::default() };
    fs.messages.push(quatrelle_engine::mime::summary_from_full(raw.as_bytes(), key.clone(), flags, raw.len() as u32, NOW));
    fs.uid_next = uid + 1;
    store.save_folder(account, "INBOX", &fs).unwrap();
    let s = Session::open(Some(store), Clock::new(NOW, 0));
    let mut a = MailApp::new(s, Box::new(NullBackend), Box::new(NullServices(NOW)));
    a.session.apply(MailEvent::FolderChanged { account: account.into(), folder: "INBOX".into() });
    a.run("folder.open", json!({"account": account, "folder": "INBOX"}));
    a.run("list.open", json!({"key": key.to_id()}));
    let ctx = egui::Context::default();
    let size = egui::vec2(1200.0, 1600.0);
    let texts = |a: &mut MailApp| {
        frame_shapes(&ctx, a, vec![], size)
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    // Folded: one line of names and "+N more", not all 38 (a few frames, until it's drawn).
    let mut t = Vec::new();
    for _ in 0..10 {
        t = texts(&mut a);
    }
    let more = t.iter().find(|x| x.starts_with('+') && x.contains("more")).unwrap_or_else(|| panic!("{t:?}"));
    let shown = t.iter().filter(|x| x.starts_with("Person Number")).count();
    assert!((1..38).contains(&shown), "shown={shown} more={more}");
    // Unfold: click "+N more".
    let at = frame_shapes(&ctx, &mut a, vec![], size)
        .into_iter()
        .find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text() == more.as_str() => Some(t.pos),
            _ => None,
        })
        .unwrap();
    click_at(&ctx, &mut a, at, 1, size);
    let t = texts(&mut a);
    let shown_after = t.iter().filter(|x| x.starts_with("Person Number")).count();
    assert!(shown_after > shown, "unfolded: {shown} -> {shown_after}");
    assert!(t.iter().any(|x| x == "Show fewer"), "{t:?}");
    // Fold back.
    let at = frame_shapes(&ctx, &mut a, vec![], size)
        .into_iter()
        .find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text() == "Show fewer" => Some(t.pos),
            _ => None,
        })
        .unwrap();
    click_at(&ctx, &mut a, at, 1, size);
    let t = texts(&mut a);
    assert!(t.iter().any(|x| x.starts_with('+') && x.contains("more")) && t.iter().filter(|x| x.starts_with("Person Number")).count() < 38, "{t:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
