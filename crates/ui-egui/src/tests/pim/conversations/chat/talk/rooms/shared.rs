// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the column of what was shared in a conversation: asked for as it opens, the newest of
//! each kind, one kind a page at a time, what each line does, and the pane too narrow for both.
//! With `QUATRELLE_FRAME_PNG` set to a folder, it is painted there, light, dark and in Arabic.

use quatrelle_engine::model::pim::talk::{PreviewAnswer, SHARED_KEPT, SharedAnswer, SharedKind};
use quatrelle_engine::model::pim::teams::{ChatText, Run, SharedPreview};

use super::super::super::super::pictures::png;
use super::*;
use crate::panes::conversations::writing::voice::Taking;
use crate::panes::talk::shared;

/// A pane with no room for the column beside the messages.
const NARROW: egui::Vec2 = egui::vec2(980.0, 700.0);
const WIDE: egui::Vec2 = egui::vec2(SIZE.0 as f32, SIZE.1 as f32);

fn file(id: i64, name: &str, shape: Option<(u32, u32)>) -> Attachment {
    Attachment::Shared {
        id: id.to_string(),
        name: name.into(),
        path: Some(format!("/Talk/{name}")),
        link: Some(format!("https://cloud.example/f/{id}")),
        size: Some(2048),
        mime: None,
        preview: shape.map(|(width, height)| SharedPreview { width, height }),
        audio: false,
        voice: false,
        no_save: false,
    }
}

fn ana() -> Sender {
    Sender::User { id: "ana2".into(), name: "Ana Exemple".into(), identity_type: None, tenant_id: None }
}

fn with(id: i64, attachment: Attachment) -> ChatMessage {
    ChatMessage { attachments: vec![attachment], body: ChatText::default(), ..from("r1", id, ana(), "") }
}

fn link(id: i64, words_before: &str, address: &str) -> ChatMessage {
    let run = Run { text: address.into(), link: Some(address.into()), ..Default::default() };
    ChatMessage { body: para(vec![words(words_before), run]), ..from("r1", id, ana(), "") }
}

/// What was asked of the server so far: each ask's number, kind and page.
fn asks(jobs: &Shared<Job>) -> Vec<(u64, Option<SharedKind>, Option<i64>)> {
    let of = |j: &Job| match j {
        Job::Talk { job: talk::Job::Shared { ask, kind, before, .. } } => Some((*ask, *kind, *before)),
        _ => None,
    };
    jobs.borrow().iter().filter_map(of).collect()
}

/// The last ask answered.
fn answer(a: &mut MailApp, jobs: &Shared<Job>, result: Result<SharedAnswer, String>) {
    let (ask, kind, _) = *asks(jobs).last().expect("something was asked");
    a.session.apply(talk_event(talk::Event::SharedCame { account: "sample".into(), room: "r1".into(), ask, kind, result }));
}

/// How many files were asked for.
fn downloads(jobs: &Shared<Job>) -> usize {
    jobs.borrow().iter().filter(|j| matches!(j, Job::Talk { job: talk::Job::Download { .. } })).count()
}

/// A bit of every kind.
fn some() -> SharedAnswer {
    SharedAnswer {
        kinds: vec![
            (SharedKind::Media, (0..8).map(|n| with(90 - n, file(90 - n, &format!("photo-{n}.png"), Some((400, 300))))).collect()),
            (SharedKind::File, (0..5).map(|n| with(80 - n, file(80 - n, &format!("plan-{n}.pdf"), None))).collect()),
            (SharedKind::Link, vec![link(70, "The agenda is at ", "https://studio.example/agenda")]),
            (SharedKind::Location, vec![from("r1", 60, ana(), "Studio, 1 Example Street")]),
        ],
        next: None,
    }
}

/// The column open on `r1`, and what it asked for answered.
fn opened(name: &str, what: SharedAnswer) -> (MailApp, std::path::PathBuf, Shared<Job>, egui::Context) {
    let (mut a, dir, jobs) = capable(name);
    messages(&mut a, "r1", vec![from("r1", 5, ana(), "Good morning")]);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    texts(&ctx, &mut a);
    assert!(shared::toggle(&a.session, &mut a.ui.conversations, &r1()).is_none());
    texts(&ctx, &mut a);
    answer(&mut a, &jobs, Ok(what));
    (a, dir, jobs, ctx)
}

fn names(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    texts(ctx, a);
    labelled(ctx, a).into_iter().map(|(l, _)| l).collect()
}

fn click_named(ctx: &egui::Context, a: &mut MailApp, name: &str) {
    texts(ctx, a);
    let at = named_at(ctx, a, name);
    click_at(ctx, a, at, 1, WIDE);
    texts(ctx, a);
}

fn seen_at(ctx: &egui::Context, a: &mut MailApp, size: egui::Vec2) -> Vec<(String, egui::Rect)> {
    for _ in 0..4 {
        frame_sized(ctx, a, vec![], size);
    }
    texts_of(&frame_shapes(ctx, a, vec![], size))
}

fn there(seen: &[(String, egui::Rect)], text: &str) -> bool {
    rect_of(seen, text).is_some()
}

#[test]
fn the_column_opens_asks_once_and_closes() {
    let (mut a, dir, jobs) = capable("talk-shared-opens");
    messages(&mut a, "r1", vec![from("r1", 5, ana(), "Good morning")]);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    assert!(menu(&a).contains(&ChatActionId::SharedItems));
    assert!(names(&ctx, &mut a).iter().any(|l| l == "Files and links"));
    assert!(asks(&jobs).is_empty(), "nothing before the user's click");
    click_named(&ctx, &mut a, "Files and links");
    assert_eq!(asks(&jobs).iter().map(|(_, k, b)| (*k, *b)).collect::<Vec<_>>(), [(None, None)], "once, though frames went by");
    let seen = texts(&ctx, &mut a);
    assert!(there(&seen, "Loading…") && there(&seen, "Good morning") && there(&seen, "Write a message"), "{seen:?}");
    answer(&mut a, &jobs, Ok(SharedAnswer::default()));
    assert!(there(&texts(&ctx, &mut a), "Nothing was shared here yet"));
    // A message with words alone isn't a reason to ask again; one with a file is.
    messages(&mut a, "r1", vec![from("r1", 6, ana(), "Here")]);
    texts(&ctx, &mut a);
    assert_eq!(asks(&jobs).len(), 1);
    messages(&mut a, "r1", vec![with(7, file(7, "new.pdf", None))]);
    texts(&ctx, &mut a);
    assert_eq!(asks(&jobs).len(), 2);
    assert!(shared::escape(&ctx, &a.session, &mut a.ui.conversations));
    assert!(!there(&texts(&ctx, &mut a), "Nothing was shared here yet"));
    // Another conversation: the column went with the one it was for.
    shared::toggle(&a.session, &mut a.ui.conversations, &r1());
    texts(&ctx, &mut a);
    open(&mut a, "r2");
    texts(&ctx, &mut a);
    assert!(a.ui.conversations.shared.chat.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

/// Beside the column the conversation keeps its name: the bar's buttons lose their words first, and
/// are said all the same.
#[test]
fn the_name_is_whole_beside_the_column() {
    let (mut a, dir, _) = capable("talk-shared-name");
    let name = "Roof of the north station";
    rooms(&mut a, "sample", vec![TalkRoom { name: name.into(), ..room("r1", name, 300) }], vec![]);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    // The bar's, not the list's (on its left) nor the ribbon's (over it).
    let in_bar = |seen: &[(String, egui::Rect)], text: &str| seen.iter().any(|(t, r)| t == text && r.left() > 310.0 && r.top() > 168.0);
    let seen = texts(&ctx, &mut a);
    assert!(in_bar(&seen, name) && in_bar(&seen, "Join the call"), "{seen:?}");
    assert!(shared::toggle(&a.session, &mut a.ui.conversations, &r1()).is_none());
    let seen = texts(&ctx, &mut a);
    assert!(in_bar(&seen, name) && !in_bar(&seen, "Join the call"), "{seen:?}");
    let said = names(&ctx, &mut a);
    for button in ["Join the call", "Send the link by mail", "Copy the link"] {
        assert!(said.iter().filter(|l| *l == button).count() >= 1, "{button:?} in {said:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_server_that_cannot_list_has_no_column() {
    let (mut a, dir, jobs) = capable("talk-shared-not-there");
    let caps = NextcloudCaps { talk: true, chat: true, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    assert!(!menu(&a).contains(&ChatActionId::SharedItems));
    assert!(!names(&ctx, &mut a).iter().any(|l| l == "Files and links"), "neither in the bar nor in the ribbon");
    // Asked to be shown all the same, it isn't, and Esc isn't taken for it.
    a.ui.conversations.shared.chat = Some(r1());
    assert!(!shared::escape(&ctx, &a.session, &mut a.ui.conversations));
    let seen = texts(&ctx, &mut a);
    assert!(there(&seen, "Write a message") && !there(&seen, "Loading…") && asks(&jobs).is_empty(), "{seen:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The newest of each kind, then one kind alone and its next page, then all of them again.
#[test]
fn a_kind_is_shown_alone_a_page_at_a_time() {
    let (mut a, dir, jobs, ctx) = opened("talk-shared-kinds", some());
    let seen = seen_at(&ctx, &mut a, egui::vec2(1280.0, 1400.0));
    for wanted in ["Files", "plan-0.pdf", "plan-2.pdf", "Links", "Places", "Studio, 1 Example Street"] {
        assert!(there(&seen, wanted), "{wanted:?} in {seen:?}");
    }
    assert!(!there(&seen, "plan-3.pdf"), "a few of each");
    let pictures = |l: &[String]| l.iter().filter(|l| l.starts_with("photo-")).count();
    assert_eq!(pictures(&names(&ctx, &mut a)), 6);
    click_named(&ctx, &mut a, "Show all: Files");
    assert_eq!(asks(&jobs).last().map(|(_, k, b)| (*k, *b)), Some((Some(SharedKind::File), None)));
    let files = |ids: std::ops::Range<i64>| ids.rev().map(|n| with(n, file(n, &format!("plan-{}.pdf", 80 - n), None))).collect::<Vec<_>>();
    answer(&mut a, &jobs, Ok(SharedAnswer { kinds: vec![(SharedKind::File, files(75..81))], next: Some(75) }));
    let seen = texts(&ctx, &mut a);
    assert!(there(&seen, "plan-5.pdf") && !there(&seen, "Links"), "{seen:?}");
    let at = rect_of(&seen, "Show more").expect("there is more").center();
    click_at(&ctx, &mut a, at, 1, WIDE);
    assert_eq!(asks(&jobs).last().map(|(_, k, b)| (*k, *b)), Some((Some(SharedKind::File), Some(75))));
    let seen = texts(&ctx, &mut a);
    assert!(there(&seen, "Loading…") && !there(&seen, "Show more"));
    answer(&mut a, &jobs, Ok(SharedAnswer { kinds: vec![(SharedKind::File, files(73..75))], next: None }));
    let seen = texts(&ctx, &mut a);
    assert!(there(&seen, "plan-7.pdf") && !there(&seen, "Show more"), "{seen:?}");
    click_named(&ctx, &mut a, "Back");
    assert!(there(&texts(&ctx, &mut a), "Links"));
    let _ = std::fs::remove_dir_all(dir);
}

/// A click opens a file; its ⋯ has the ways its card has, and its message.
#[test]
fn a_line_opens_its_file_and_goes_to_its_message() {
    let mut what = some();
    if let Some(Attachment::Shared { no_save, .. }) = what.kinds[1].1[1].attachments.first_mut() {
        *no_save = true;
    }
    let (mut a, dir, jobs, ctx) = opened("talk-shared-lines", what);
    click_text(&ctx, &mut a, "plan-0.pdf");
    assert_eq!(downloads(&jobs), 1);
    click_named(&ctx, &mut a, "More actions: plan-0.pdf");
    let seen = texts(&ctx, &mut a);
    assert!(there(&seen, "Save as…") && there(&seen, "Go to the message"), "{seen:?}");
    click_text(&ctx, &mut a, "Go to the message");
    let to = |j: &Job| matches!(j, Job::Talk { job: talk::Job::OpenAt { message: 80, .. } });
    assert!(jobs.borrow().iter().any(to), "{:?}", jobs.borrow());
    assert!(a.ui.conversations.shared.chat.is_some(), "beside the messages, the column stays");
    // Whoever shared the second asks that it not be saved: it only opens.
    click_named(&ctx, &mut a, "More actions: plan-1.pdf");
    let seen = texts(&ctx, &mut a);
    assert!(there(&seen, "Go to the message") && !there(&seen, "Save as…"), "{seen:?}");
    frame(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    click_text(&ctx, &mut a, "plan-1.pdf");
    assert_eq!(downloads(&jobs), 2);
    let _ = std::fs::remove_dir_all(dir);
}

/// In the messages too, a file that isn't to be saved is only opened.
#[test]
fn a_card_offers_no_save_when_its_share_asks_so() {
    let (mut a, dir, jobs) = capable("talk-shared-no-save");
    let ctx = egui::Context::default();
    let card = |asks: bool| {
        let mut plan = file(7, "plan.pdf", None);
        if let Attachment::Shared { no_save, .. } = &mut plan {
            *no_save = asks;
        }
        with(7, plan)
    };
    messages(&mut a, "r1", vec![card(false)]);
    assert!(there(&texts(&ctx, &mut a), "Save as…"));
    messages(&mut a, "r1", vec![card(true)]);
    let seen = texts(&ctx, &mut a);
    assert!(there(&seen, "Open") && !there(&seen, "Save as…"), "{seen:?}");
    click_text(&ctx, &mut a, "Open");
    assert_eq!(downloads(&jobs), 1);
    let _ = std::fs::remove_dir_all(dir);
}

/// The previews of the pictures on screen are asked for, and no other.
#[test]
fn only_the_pictures_on_screen_are_asked_for() {
    let pictures = (1..=400).rev().map(|n| with(n, file(n, &format!("p{n}.png"), Some((400, 300))))).collect::<Vec<_>>();
    let (mut a, dir, jobs, ctx) = opened("talk-shared-previews", SharedAnswer { kinds: vec![(SharedKind::Media, pictures)], next: None });
    let asked = |jobs: &Shared<Job>| jobs.borrow().iter().filter(|j| matches!(j, Job::Talk { job: talk::Job::Preview { .. } })).count();
    texts(&ctx, &mut a);
    assert!((1..=6).contains(&asked(&jobs)), "{}", asked(&jobs));
    click_named(&ctx, &mut a, "Show all: Pictures and videos");
    assert!(asked(&jobs) < 40, "{} of 400", asked(&jobs));
    let _ = std::fs::remove_dir_all(dir);
}

/// As many as are kept: those out of sight aren't drawn, and the end says there is more.
#[test]
fn a_long_list_draws_what_is_on_screen_and_says_where_it_ends() {
    let (mut a, dir, jobs, ctx) = opened("talk-shared-long", some());
    click_named(&ctx, &mut a, "Show all: Files");
    let most = i64::try_from(SHARED_KEPT).unwrap();
    let files = (1..=most).rev().map(|n| with(n, file(n, &format!("n{n}.pdf"), None))).collect();
    answer(&mut a, &jobs, Ok(SharedAnswer { kinds: vec![(SharedKind::File, files)], next: Some(1) }));
    let seen = texts(&ctx, &mut a);
    let drawn = seen.iter().filter(|(t, _)| t.starts_with('n') && t.ends_with(".pdf")).count();
    assert!((8..40).contains(&drawn), "{drawn} lines drawn");
    // To the end: the lines' places add up, and the last is there.
    let over = rect_of(&seen, "n1000.pdf").unwrap().center();
    for _ in 0..40 {
        let wheel = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -4_000.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        };
        frame(&ctx, &mut a, vec![Event::PointerMoved(over), wheel]);
        for _ in 0..4 {
            frame(&ctx, &mut a, vec![]);
        }
    }
    let seen = texts(&ctx, &mut a);
    assert!(there(&seen, "Only the 1,000 newest are listed here") && !there(&seen, "Show more"), "{seen:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_failure_is_said_and_tried_again() {
    let (mut a, dir, jobs, ctx) = opened("talk-shared-fails", some());
    messages(&mut a, "r1", vec![with(7, file(7, "new.pdf", None))]);
    texts(&ctx, &mut a);
    answer(&mut a, &jobs, Err("Waiting room: only moderators come in".into()));
    let seen = texts(&ctx, &mut a);
    assert!(there(&seen, "Waiting room: only moderators come in") && there(&seen, "plan-0.pdf"), "what was here stays: {seen:?}");
    let before = asks(&jobs).len();
    texts(&ctx, &mut a);
    assert_eq!(asks(&jobs).len(), before, "not again by itself");
    click_text(&ctx, &mut a, "Try again");
    assert_eq!(asks(&jobs).len(), before + 1);
    assert!(!there(&texts(&ctx, &mut a), "Try again"));
    let _ = std::fs::remove_dir_all(dir);
}

/// Too narrow for both: the column has the messages' place, until a message is gone to; never while
/// the microphone is open.
#[test]
fn a_narrow_pane_shows_one_or_the_other() {
    let (mut a, dir, _, ctx) = opened("talk-shared-narrow", some());
    let seen = seen_at(&ctx, &mut a, NARROW);
    assert!(there(&seen, "plan-0.pdf") && !there(&seen, "Good morning") && !there(&seen, "Write a message"), "{seen:?}");
    a.ui.conversations.sound.taking = Some(Taking { chat: r1(), heard: true, ..Default::default() });
    let seen = seen_at(&ctx, &mut a, NARROW);
    assert!(!there(&seen, "plan-0.pdf") && there(&seen, "Good morning"), "the microphone says it is open: {seen:?}");
    a.ui.conversations.sound.taking = None;
    let seen = seen_at(&ctx, &mut a, NARROW);
    let line = rect_of(&seen, "plan-0.pdf").unwrap().center();
    let press = |pressed| Event::PointerButton { pos: line, button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
    for events in [vec![Event::PointerMoved(line)], vec![press(true)], vec![press(false)]] {
        frame_sized(&ctx, &mut a, events, NARROW);
    }
    let seen = seen_at(&ctx, &mut a, NARROW);
    let at = rect_of(&seen, "Go to the message").expect("the line's menu").center();
    click_at(&ctx, &mut a, at, 1, NARROW);
    assert!(a.ui.conversations.shared.chat.is_none(), "the messages are back");
    let _ = std::fs::remove_dir_all(dir);
}

/// Light, dark and in Arabic: on the side it belongs to, a picture of each shape whole in its place.
#[test]
fn it_looks_right_light_dark_and_from_right_to_left() {
    let folder = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    for (name, language, dark) in [("light", "en", false), ("dark", "en", true), ("arabic", "ar", false)] {
        let mut what = some();
        let mut voice = file(65, "Voice message 1.mp3", None);
        if let Attachment::Shared { audio, voice, .. } = &mut voice {
            (*audio, *voice) = (true, true);
        }
        what.kinds.insert(2, (SharedKind::Voice, vec![with(65, voice)]));
        let (mut a, dir, _, ctx) = opened(&format!("talk-shared-look-{name}"), what);
        a.ui.language = language.into();
        a.ui.dark = Some(dark);
        let (mut tex, size) = (Textures::default(), (1280, 1000));
        frame_with_size(&ctx, &mut a, &mut tex, vec![], None, size);
        // The pictures' fonts (regular, bold, Arabic), when given: the built-in ones have no Arabic.
        if let Some(fonts) = std::env::var_os("QUATRELLE_FRAME_FONTS").filter(|_| folder.is_some()) {
            let [regular, bold, rtl] = ["regular.ttf", "bold.ttf", "rtl.ttf"].map(|f| std::fs::read(std::path::Path::new(&fonts).join(f)).ok());
            crate::theme::install_fonts_with(&ctx, regular, bold, Vec::new(), rtl);
        }
        // All but one of them have come.
        for n in 86..=90 {
            let bytes = if n % 2 == 0 { png(400, 300) } else { png(200, 300) };
            let e = talk::Event::Preview { account: "sample".into(), room: "r1".into(), file: n.to_string(), answer: PreviewAnswer::Bytes { bytes } };
            a.session.apply(talk_event(e));
        }
        let started = std::time::Instant::now();
        frame_with_size(&ctx, &mut a, &mut tex, vec![], None, size);
        while a.ui.teams_queue.pictures.busy() && started.elapsed() < std::time::Duration::from_secs(60) {
            std::thread::sleep(std::time::Duration::from_millis(10));
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, size);
        }
        let mut look = |a: &mut MailApp, what: &str| {
            for _ in 0..8 {
                frame_with_size(&ctx, a, &mut tex, vec![], None, size);
            }
            let png = folder.as_ref().map(|d| d.join(format!("talk-shared-{what}-{name}.png")));
            texts_of(&frame_with_size(&ctx, a, &mut tex, vec![], png, size).1)
        };
        let seen = look(&mut a, "kinds");
        let (line, half) = (rect_of(&seen, "plan-0.pdf").unwrap(), size.0 as f32 / 2.0);
        assert!(line.left() > 0.0 && line.right() < size.0 as f32);
        assert_eq!(line.center().x > half, language != "ar", "{name}: {line:?}");
        // When it was shared, and by whom.
        let when = crate::i18n::date(&quatrelle_engine::model::dates::list_time(NOW - 3000 + 80, &a.session.clock));
        assert!(language == "ar" || there(&seen, &format!("2 KB · Ana Exemple · {when}")), "{when} in {seen:?}");
        a.ui.conversations.shared.kind = Some(SharedKind::File);
        assert!(there(&look(&mut a, "files"), "plan-4.pdf"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
