// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: each answer to an invitation (on its card in the reading pane, in its own window, in
//! the meeting's window, in its menu in the calendar) offers how its organizer is told: with a
//! message written first, at once, or not at all.

use super::forwarding::invitation;
use super::from_window::{lowest, press_form_button, settle, two_invitations};
use super::*;
use crate::tests::pim::calendar_menu::{choose, day_view, right_click, shown};
use crate::tests::reading::header_actions::edit_subject::{Desktop, click_in, desktop, pass, told_in};

use quatrelle_engine::model::pim::MAX_ANSWER_NOTE;

const MIX: &str = "mix@sample.quatrelle";
const RILEY: &str = "riley@studio.example";
/// The ways each answer offers, in their order.
const WAYS: [&str; 3] = ["Add a message…", "Send only the answer", "Don't tell the organizer"];
/// Words with what iCalendar, XML and JSON set apart.
const WORDS: &str = "Late; sorry, <b>5 & 6</b> \\n \"ok\"";

/// The answers' messages in Sent: each one's text, then its invitation.
fn answers_sent(a: &MailApp) -> Vec<(String, String)> {
    let store = a.session.store.as_ref().unwrap();
    let sent = store.load_folder("sample", "Sent").unwrap();
    let mut out = Vec::new();
    for m in &sent.messages {
        let Some(raw) = store.read_body(&m.key) else { continue };
        let Some(parsed) = quatrelle_engine::mime::parse(&raw) else { continue };
        let Some(part) = parsed.attachments.iter().find(|p| p.mime.to_ascii_lowercase().starts_with("text/calendar")) else { continue };
        let ics = quatrelle_engine::mime::attachment_text(&raw, part.index).unwrap_or_default().replace("\r\n ", "");
        if ics.contains("METHOD:REPLY") {
            out.push((parsed.text.clone(), ics));
        }
    }
    out
}

/// The user's answer to `uid`, as the calendar has it.
fn answer(a: &MailApp, uid: &str) -> String {
    let (_, e) = a.session.find_event_in(Some("sample"), uid).expect("in the calendar");
    e.event.attendees.iter().find(|g| g.email == RILEY).map(|g| g.partstat.clone()).unwrap_or_default()
}

fn frames(ctx: &egui::Context, a: &mut MailApp, n: usize) {
    for _ in 0..n {
        frame(ctx, a, vec![]);
    }
}

/// The three ways, those told, one under the other.
fn ways_shown(told: &[(String, egui::Pos2)]) {
    let y: Vec<f32> = WAYS.iter().map(|w| lowest(told, w).unwrap_or_else(|| panic!("no {w}: {told:?}")).y).collect();
    assert!(y[0] < y[1] && y[1] < y[2], "in their order: {y:?}");
}

/// Each answer on the card in the reading pane opens the three ways; nothing goes before one is
/// chosen.
#[test]
fn the_card_offers_three_ways_for_each_answer() {
    for label in ["Accept", "Tentative", "Decline"] {
        let (mut a, dir, ctx) = invitation(&format!("answer-ways-{label}"));
        click_named(&ctx, &mut a, label);
        frames(&ctx, &mut a, 2);
        ways_shown(&mail_test_nodes(&ctx, &mut a));
        assert!(answers_sent(&a).is_empty(), "nothing chosen yet");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// With a message: the dialog takes what's typed at once, and the answer goes with it, in its
/// text and its invitation, whatever it holds; the dialog closes.
#[test]
fn a_message_typed_goes_with_the_cards_answer() {
    let (mut a, dir, ctx) = invitation("answer-note");
    click_named(&ctx, &mut a, "Tentative");
    frames(&ctx, &mut a, 2);
    click_named(&ctx, &mut a, WAYS[0]);
    frames(&ctx, &mut a, 3);
    assert!(answers_sent(&a).is_empty(), "nothing goes before it's written");
    frame(&ctx, &mut a, vec![Event::Text(WORDS.into())]);
    frames(&ctx, &mut a, 2);
    let Some(Dialog::AnswerNote(f)) = a.ui.dialog.as_ref() else { panic!("asked: {:?}", a.ui.dialog) };
    assert_eq!((f.answer, f.note.as_str(), f.uid.as_deref()), ("tentative", WORDS, None));
    click_named(&ctx, &mut a, "Send the answer");
    frames(&ctx, &mut a, 3);
    assert!(a.ui.dialog.is_none(), "sent: {:?}", a.ui.dialog);
    let sent = answers_sent(&a);
    let [(text, ics)] = &sent[..] else { panic!("one answer: {sent:?}") };
    assert!(text.contains(WORDS), "{text}");
    assert!(ics.contains("\r\nCOMMENT:Late\\; sorry\\, <b>5 & 6</b> \\\\n \"ok\"\r\n"), "{ics}");
    assert_eq!(answer(&a, MIX), "TENTATIVE");
    let _ = std::fs::remove_dir_all(dir);
}

/// Without telling the organizer: the calendar has the answer, nothing is sent; answered again
/// later from the calendar's menu, the same answer goes.
#[test]
fn an_answer_kept_quiet_on_the_card_is_sent_later() {
    let (mut a, dir, ctx) = invitation("answer-quiet");
    click_named(&ctx, &mut a, "Accept");
    frames(&ctx, &mut a, 2);
    click_named(&ctx, &mut a, WAYS[2]);
    frames(&ctx, &mut a, 3);
    assert_eq!(answer(&a, MIX), "ACCEPTED");
    assert!(answers_sent(&a).is_empty(), "{:?}", answers_sent(&a));
    let _ = std::fs::remove_dir_all(dir);

    let (mut a, dir, ctx) = day_view("answer-quiet-menu", 1);
    let mix = shown(&a, "Sound mix playback");
    right_click(&ctx, &mut a, &mix);
    choose(&ctx, &mut a, &["Accept", WAYS[2]]);
    assert_eq!((answer(&a, MIX).as_str(), answers_sent(&a).len()), ("ACCEPTED", 0));
    frames(&ctx, &mut a, 3);
    let mix = shown(&a, "Sound mix playback");
    right_click(&ctx, &mut a, &mix);
    choose(&ctx, &mut a, &["Accept", WAYS[1]]);
    assert_eq!((answer(&a, MIX).as_str(), answers_sent(&a).len()), ("ACCEPTED", 1));
    let _ = std::fs::remove_dir_all(dir);
}

/// The meeting's own window, its three ways open under `label`.
fn meeting_window(name: &str, label: &str) -> (MailApp, std::path::PathBuf, egui::Context, Rc<RefCell<Desktop>>, egui::ViewportId) {
    let (a, dir) = app(name);
    let (mut a, ctx, d, window) = window_of(a);
    ways_open(&ctx, &mut a, &d, window, label);
    (a, dir, ctx, d, window)
}

/// The three ways opened under `label`, in the meeting's window.
fn ways_open(ctx: &egui::Context, a: &mut MailApp, d: &Rc<RefCell<Desktop>>, window: egui::ViewportId, label: &str) {
    let drawn = settle(ctx, a, d);
    let at = lowest(&told_in(&drawn, window), label).unwrap_or_else(|| panic!("no {label} in the ribbon: {drawn:?}"));
    click_in(ctx, a, d, at);
    let drawn = settle(ctx, a, d);
    ways_shown(&told_in(&drawn, window));
}

/// The meeting's own window, open.
fn window_of(mut a: MailApp) -> (MailApp, egui::Context, Rc<RefCell<Desktop>>, egui::ViewportId) {
    let (ctx, d) = desktop();
    pass(&ctx, &mut a, vec![]);
    let start = a.session.find_event(MIX).map(|(_, e)| e.event.start).expect("the sound mix");
    a.ui.dialog = Dialog::open_event(&a.session, MIX, start);
    settle(&ctx, &mut a, &d);
    let w = a.ui.event_windows.last().map(|(w, _)| *w).expect("its window");
    let window = egui::ViewportId::from_hash_of(("event-window", w));
    (a, ctx, d, window)
}

/// One of the ways of the menu open in `window`, clicked.
fn choose_way(ctx: &egui::Context, a: &mut MailApp, d: &Rc<RefCell<Desktop>>, window: egui::ViewportId, way: &str) {
    let drawn = settle(ctx, a, d);
    let at = lowest(&told_in(&drawn, window), way).unwrap_or_else(|| panic!("no {way}: {drawn:?}"));
    click_in(ctx, a, d, at);
    settle(ctx, a, d);
}

/// The meeting's window: at once and without telling, its window closes, the calendar has the
/// answer, and the organizer is told of the first alone.
#[test]
fn the_meetings_window_offers_three_ways() {
    for (label, way, code, mails) in [("Accept", WAYS[1], "ACCEPTED", 1), ("Decline", WAYS[2], "DECLINED", 0), ("Tentative", WAYS[2], "TENTATIVE", 0)]
    {
        let (mut a, dir, ctx, d, window) = meeting_window(&format!("answer-window-{label}"), label);
        choose_way(&ctx, &mut a, &d, window, way);
        assert!(a.ui.event_windows.is_empty(), "answered: {:?}", a.ui.event_windows.first().map(|(_, f)| f.error.clone()));
        assert_eq!(answers_sent(&a).len(), mails, "{label}, {way}");
        if code != "DECLINED" {
            assert_eq!(answer(&a, MIX), code);
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Once answered, the window says the answer given and still offers the three, as Outlook does:
/// another one chosen takes its place, and goes to the organizer. The user's own meeting has none.
#[test]
fn the_meetings_window_keeps_the_answers_once_one_is_given() {
    let (mut a, dir) = app("answer-window-again");
    for (given, said, then, code) in [("accepted", "You accepted.", "Tentative", "TENTATIVE"), ("tentative", "You said maybe.", "Accept", "ACCEPTED")]
    {
        a.session.run("event.respond", &json!({"uid": MIX, "answer": given, "send": false})).unwrap();
        let before = answers_sent(&a).len();
        let (b, ctx, d, window) = window_of(a);
        a = b;
        let drawn = settle(&ctx, &mut a, &d);
        let told = told_in(&drawn, window);
        for label in ["Accept", "Tentative", "Decline"] {
            assert!(lowest(&told, label).is_some(), "{given}: no {label}: {told:?}");
        }
        assert!(d.borrow().said.iter().any(|t| t == said), "{given}: {:?}", d.borrow().said);
        ways_open(&ctx, &mut a, &d, window, then);
        choose_way(&ctx, &mut a, &d, window, WAYS[1]);
        assert!(a.ui.event_windows.is_empty(), "answered: its window closes");
        assert_eq!((answer(&a, MIX).as_str(), answers_sent(&a).len()), (code, before + 1));
    }
    let e = a.session.pim_mut("sample").events.iter_mut().find(|e| e.event.uid == MIX).unwrap();
    e.event.organizer.as_mut().unwrap().email = RILEY.into();
    let (mut a, ctx, d, window) = window_of(a);
    let drawn = settle(&ctx, &mut a, &d);
    let told = told_in(&drawn, window);
    assert!(lowest(&told, "Accept").is_none() && !d.borrow().said.iter().any(|t| t.starts_with("You ")), "{told:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// An answer the server refused, its words with it: the notice stays long enough to take them
/// back, copied, or in the answer's dialog again, as written; nothing goes by itself.
#[test]
fn a_refused_answers_words_are_offered_back() {
    let (mut a, dir, ctx) = day_view("answer-refused", 1);
    ctx.enable_accesskit();
    let calendar = a.session.find_event(MIX).map(|(_, e)| e.calendar.clone()).unwrap();
    let refused = quatrelle_engine::RefusedAnswer {
        account: "sample".into(),
        calendar,
        uid: MIX.into(),
        occurrence: None,
        summary: "Sound mix playback".into(),
        answer: "TENTATIVE".into(),
        note: WORDS.into(),
    };
    let say = |a: &mut MailApp, answer: Option<quatrelle_engine::RefusedAnswer>| {
        a.session.notice("refused", true);
        a.session.notices.last_mut().unwrap().answer = answer.map(Box::new);
    };
    say(&mut a, Some(refused.clone()));
    frames(&ctx, &mut a, 2);
    // Long past an ordinary notice's time.
    a.ui.toasts.iter_mut().for_each(|t| t.shown = t.shown.map(|at| at - 30.0));
    frames(&ctx, &mut a, 2);
    let size = egui::vec2(1280.0, 800.0);
    let offered = |a: &mut MailApp, label: &str| text_at(&frame_shapes(&ctx, a, vec![], size), label);
    let at = offered(&mut a, "Copy your message").expect("the words offered");
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let mut copied = Vec::new();
    for events in [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)], vec![]] {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
        let out = ctx.run_ui(RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| a.ui(ui));
        copied.extend(out.platform_output.commands.into_iter().filter_map(|c| match c {
            egui::OutputCommand::CopyText(t) => Some(t),
            _ => None,
        }));
    }
    assert_eq!(copied, [WORDS]);
    let at = offered(&mut a, "Answer again…").expect("the answer offered again");
    click_at(&ctx, &mut a, at, 1, size);
    frames(&ctx, &mut a, 3);
    let Some(Dialog::AnswerNote(f)) = a.ui.dialog.as_ref() else { panic!("the dialog again: {:?}", a.ui.dialog) };
    assert_eq!((f.uid.as_deref(), f.answer, f.note.as_str(), f.copy.account.as_str()), (Some(MIX), "tentative", WORDS, "sample"));
    assert!(answers_sent(&a).is_empty(), "nothing goes by itself");
    click_named(&ctx, &mut a, "Send the answer");
    frames(&ctx, &mut a, 3);
    assert_eq!((answer(&a, MIX).as_str(), answers_sent(&a).len()), ("TENTATIVE", 1));

    // One occurrence's: its words alone, as its own answer isn't given from that dialog.
    say(&mut a, Some(quatrelle_engine::RefusedAnswer { occurrence: Some(1), ..refused }));
    frames(&ctx, &mut a, 2);
    assert!(offered(&mut a, "Copy your message").is_some() && offered(&mut a, "Answer again…").is_none());
    let _ = std::fs::remove_dir_all(dir);
}

/// With a message, from the meeting's window: refused (no address to send it to), the words
/// stay, with why, the window too, and the calendar is as it was; then sent, both close.
#[test]
fn a_message_from_the_meetings_window_isnt_lost_when_refused() {
    let (mut a, dir, ctx, d, window) = meeting_window("answer-window-note", "Accept");
    choose_way(&ctx, &mut a, &d, window, WAYS[0]);
    let Some(Dialog::AnswerNote(f)) = a.ui.dialog.as_mut() else { panic!("asked: {:?}", a.ui.dialog) };
    assert_eq!((f.uid.as_deref(), f.answer), (Some(MIX), "accepted"));
    f.note = WORDS.into();
    let organizer = |a: &mut MailApp, email: &str| {
        let e = a.session.pim_mut("sample").events.iter_mut().find(|e| e.event.uid == MIX).unwrap();
        std::mem::replace(&mut e.event.organizer.as_mut().unwrap().email, email.into())
    };
    let ana = organizer(&mut a, "");
    press_form_button(&ctx, &mut a, &d, window, "Send the answer");
    let Some(Dialog::AnswerNote(f)) = a.ui.dialog.as_ref() else { panic!("stays open: {:?}", a.ui.dialog) };
    assert!(f.error.is_some() && f.note == WORDS, "{f:?}");
    assert_eq!((a.ui.event_windows.len(), answer(&a, MIX).as_str(), answers_sent(&a).len()), (1, "NEEDS-ACTION", 0));
    organizer(&mut a, &ana);
    press_form_button(&ctx, &mut a, &d, window, "Send the answer");
    assert!(a.ui.dialog.is_none() && a.ui.event_windows.is_empty(), "{:?} {:?}", a.ui.dialog, a.ui.event_windows.len());
    let sent = answers_sent(&a);
    assert!(sent.len() == 1 && sent[0].0.contains(WORDS), "{sent:?}");
    assert_eq!(answer(&a, MIX), "ACCEPTED");
    let _ = std::fs::remove_dir_all(dir);
}

/// From an invitation's own window, the message goes to its organizer; the reading pane's
/// invitation is left unanswered.
#[test]
fn a_message_from_an_invitations_window_is_for_its_organizer() {
    let (mut a, dir, ctx, d, _, window) = two_invitations("answer-mail-window");
    let drawn = settle(&ctx, &mut a, &d);
    let at = lowest(&told_in(&drawn, window), "Accept").expect("on the window's card");
    click_in(&ctx, &mut a, &d, at);
    choose_way(&ctx, &mut a, &d, window, WAYS[0]);
    match (&mut a.ui.window_dialog, &mut a.ui.dialog) {
        (Some((_, Dialog::AnswerNote(f))), _) | (_, Some(Dialog::AnswerNote(f))) => {
            assert_eq!(f.summary, "Lighting check");
            f.note = WORDS.into();
        }
        other => panic!("the dialog: {other:?}"),
    }
    press_form_button(&ctx, &mut a, &d, window, "Send the answer");
    let sent = answers_sent(&a);
    assert!(sent.len() == 1 && sent[0].0.contains(WORDS) && sent[0].1.contains("UID:lights@contoso.example"), "{sent:?}");
    assert_eq!((answer(&a, "lights@contoso.example").as_str(), answer(&a, MIX).as_str()), ("ACCEPTED", "NEEDS-ACTION"));
    let _ = std::fs::remove_dir_all(dir);
}

/// The invitation left while its message was being written: refused, never another one's answer.
/// What's typed past the limit isn't taken.
#[test]
fn a_message_is_never_sent_with_another_invitations_answer() {
    let (mut a, dir, ctx) = invitation("answer-left");
    click_named(&ctx, &mut a, "Accept");
    frames(&ctx, &mut a, 2);
    click_named(&ctx, &mut a, WAYS[0]);
    frames(&ctx, &mut a, 3);
    frame(&ctx, &mut a, vec![Event::Text("é".repeat(MAX_ANSWER_NOTE + 50))]);
    frames(&ctx, &mut a, 2);
    let Some(Dialog::AnswerNote(f)) = a.ui.dialog.as_ref() else { panic!("asked: {:?}", a.ui.dialog) };
    assert_eq!(f.note.chars().count(), MAX_ANSWER_NOTE);
    let open = a.session.reading.as_ref().map(|r| r.key.clone());
    let other = a.session.list.iter().find(|m| Some(&m.key) != open.as_ref()).map(|m| m.key.clone()).unwrap();
    a.run("list.open", json!({"key": other.to_id()}));
    frames(&ctx, &mut a, 3);
    click_named(&ctx, &mut a, "Send the answer");
    frames(&ctx, &mut a, 2);
    let Some(Dialog::AnswerNote(f)) = a.ui.dialog.as_ref() else { panic!("stays open: {:?}", a.ui.dialog) };
    assert!(f.error.is_some());
    assert_eq!((answers_sent(&a).len(), answer(&a, MIX).as_str()), (0, "NEEDS-ACTION"));
    let _ = std::fs::remove_dir_all(dir);
}
