// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the microphone opens on the user's click on its button alone, is always seen while it
//! is open, and closes as soon as it can't be, or at the end of its time, or for a call; what was
//! recorded until then is kept in its conversation and nothing is sent.

use quatrelle_engine::model::pim::talk::{NoteActor, NoteKind, Noticed, TalkNote, TalkNotice};

use super::*;
use crate::services::audio::fake::WithSound;

/// The microphone is closed, what was recorded waits in `r1`, nothing went out, and the user is
/// told in these words.
#[track_caller]
fn closed_and_kept(r: &Rig, said: &str) {
    assert!(!r.sound.listening(), "the microphone is closed");
    assert_eq!(r.sound.asked().last().map(String::as_str), Some("stop"));
    assert!(r.ui().taking.is_none());
    assert_eq!(r.kept(), [(row_id("sample", "r1"), Stage::Ready)]);
    assert!(r.file.exists(), "what was recorded is there");
    assert!(r.ran().is_empty(), "nothing is sent");
    // On the recording, and as a notice for a user who is elsewhere.
    assert_eq!(r.ui().kept[0].why.as_deref(), Some(said));
    assert_eq!(r.said(said), r.ui().room != Some(row_id("sample", "r1")));
}

/// The button, a click on it, and nothing else opens the microphone: no key, no command, not
/// the room shown nor a frame drawn. While it is open a red mark, the time and Stop are in the
/// box's place.
#[test]
fn the_microphone_opens_on_its_button_alone() {
    let mut r = Rig::new("talk-mic-button", vec![]);
    for key in Key::ALL {
        r.frame(vec![Event::Key { key: *key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    }
    r.a.ui.dialog = None;
    r.a.session.module = quatrelle_engine::Module::Talk;
    let chat = row_id("sample", "r1");
    open(&mut r.a, "r1");
    let talk: Vec<&'static str> = r.a.session.registry().all().iter().map(|c| c.id).filter(|id| id.starts_with("talk.")).collect();
    assert!(talk.contains(&"talk.sendVoice") && talk.contains(&"talk.listen"), "{talk:?}");
    for id in talk {
        r.a.act(Action::Run(id, json!({"chat": chat, "path": "/nowhere/a.wav", "message": "5", "attachment": "9"})));
        r.frames(1);
    }
    assert!(!r.sound.asked().iter().any(|a| a == "record"));

    let mut r = Rig::new("talk-mic-button-2", vec![]);
    r.frames(5);
    assert!(r.sound.asked().is_empty() && !r.sound.listening());
    assert!(r.sees("Write a message"));
    r.click(RECORD);
    assert!(r.sound.listening());
    assert_eq!(r.sound.asked(), ["record"]);
    r.sound.pass(12_300);
    let seen = r.texts();
    for wanted in ["0:12", "Stop", "Discard"] {
        assert!(seen.iter().any(|t| t == wanted), "{wanted:?} in {seen:?}");
    }
    assert!(!seen.iter().any(|t| t == "Write a message"), "in the box's place: {seen:?}");
    assert_eq!(r.named("Recording… 0:12").len(), 1, "said to a screen reader");
    assert_eq!(red_discs(&mut r), 1, "the red mark");
    // Seen, it stays open: however many frames.
    r.frames(100);
    assert!(r.sound.listening());
    assert_eq!(r.sound.asked(), [""; 0]);
}

/// The red discs drawn: what says the microphone is open.
fn red_discs(r: &mut Rig) -> usize {
    let red = r.a.ui.tokens.danger;
    let shapes = frame_shapes(&r.ctx, &mut r.a, vec![], r.size);
    shapes.iter().filter(|s| matches!(s, egui::Shape::Circle(c) if c.fill == red)).count()
}

/// Nothing offers it without a way to a sound, nor where the engine says no voice message goes
/// (what the server can, a room read-only).
#[test]
fn without_sound_or_where_none_can_be_sent_there_is_no_microphone() {
    let mut r = Rig::new("talk-mic-none", vec![]);
    assert_eq!(r.named(RECORD).len(), 1);
    r.a.services = Box::new(NullServices(NOW));
    r.frames(2);
    assert!(r.named(RECORD).is_empty(), "no way to a sound");
    r.a.act(Action::Sound(SoundAct::Record { chat: row_id("sample", "r1"), thread: None }));
    r.frames(1);
    assert!(r.ui().taking.is_none());
    drop(r);

    // The engine's own answer.
    let (mut a, dir, _) = talk_app("talk-mic-engine");
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300)], vec![]);
    open(&mut a, "r1");
    a.services = Box::new(WithSound(NOW, Sound::new(&dir, 0)));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    for _ in 0..4 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(!labelled(&ctx, &mut a).iter().any(|(l, _)| l == RECORD), "the server takes no voice message");
    let _ = std::fs::remove_dir_all(dir);
}

/// Refused by the computer, why is said and the box stays; asked for a conversation that is no
/// longer the one on screen, it doesn't open.
#[test]
fn a_microphone_refused_says_why_and_one_asked_too_late_stays_closed() {
    let mut r = Rig::new("talk-mic-refused", vec![]);
    r.sound.refuse(Trouble::NoMicrophone);
    r.click(RECORD);
    assert!(!r.sound.listening() && r.sees("No microphone was found"));
    assert!(r.sees("Write a message"));
    // Until something is written.
    r.a.ui.conversations.sound.to_box = true;
    r.frames(2);
    r.frame(vec![Event::Text("b".into())]);
    assert!(!r.sees("No microphone was found"));
    let _ = r.sound.asked();
    r.a.act(Action::Sound(SoundAct::Record { chat: row_id("sample", "r2"), thread: None }));
    assert!(r.sound.asked().is_empty(), "another conversation is on screen");
    open(&mut r.a, "r2");
    r.a.act(Action::Sound(SoundAct::Record { chat: row_id("sample", "r1"), thread: None }));
    assert!(r.sound.asked().is_empty(), "opened since the click");
}

/// Another conversation opened: closed at the next wake. Back in the first, the recording is
/// there to be listened to; the other one has its box.
#[test]
fn another_conversation_closes_the_microphone() {
    let mut r = Rig::new("talk-mic-room", vec![]);
    r.record(3_000);
    open(&mut r.a, "r2");
    r.frames(1);
    closed_and_kept(&r, STOPPED);
    assert!(r.sees("Write a message"));
    open(&mut r.a, "r1");
    assert!(r.sees("Send") && !r.sees("Write a message"));
}

#[test]
fn another_module_closes_the_microphone() {
    let mut r = Rig::new("talk-mic-module", vec![]);
    r.record(3_000);
    r.a.session.module = quatrelle_engine::Module::Mail;
    r.frames(1);
    closed_and_kept(&r, STOPPED);
}

/// The File page is over the conversation: the bar isn't seen.
#[test]
fn the_file_page_closes_the_microphone() {
    let mut r = Rig::new("talk-mic-file", vec![]);
    r.record(3_000);
    r.a.ui.backstage = Some(crate::backstage::Backstage::new(crate::backstage::Page::Info));
    r.frames(1);
    closed_and_kept(&r, STOPPED);
}

/// The window told to close, minimized or not; and closed into the notification area.
#[test]
fn closing_the_window_closes_the_microphone() {
    let close = || egui::ViewportInfo { events: vec![egui::ViewportEvent::Close], ..Default::default() };
    let mut r = Rig::new("talk-mic-close", vec![]);
    r.record(3_000);
    r.logic(close());
    closed_and_kept(&r, STOPPED);

    let mut r = Rig::new("talk-mic-tray", vec![]);
    r.record(3_000);
    r.a.ui.put_away = true;
    r.logic(Default::default());
    closed_and_kept(&r, STOPPED);
}

/// Minimized or covered, where the system says so: closed at that wake, no frame drawn.
#[test]
fn a_window_that_cant_be_seen_closes_the_microphone() {
    for (name, minimized, occluded) in [("talk-mic-min", Some(true), None), ("talk-mic-covered", Some(false), Some(true))] {
        let mut r = Rig::new(name, vec![]);
        r.record(3_000);
        r.logic(egui::ViewportInfo { minimized, occluded, ..Default::default() });
        closed_and_kept(&r, STOPPED);
    }
}

/// The window drawn at `at` seconds, with the keyboard or without.
fn drawn_at(r: &mut Rig, at: f64, focused: bool) {
    let viewport = egui::ViewportInfo { focused: Some(focused), ..Default::default() };
    let input = RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, r.size)),
        time: Some(at),
        viewports: std::iter::once((egui::ViewportId::ROOT, viewport)).collect(),
        ..Default::default()
    };
    let a = &mut r.a;
    r.ctx.run_ui(input, |ui| a.ui(ui)).textures_delta.clear();
}

/// The session locked, or another program used, over a window the system still draws (X11,
/// Windows): a minute without the keyboard closes it. Used again before, the minute starts over.
#[test]
fn a_window_left_for_a_minute_closes_the_microphone() {
    const LEFT: &str = "The recording stopped: Quatrelle wasn't used for a minute";
    let mut r = Rig::new("talk-mic-left", vec![]);
    r.record(3_000);
    drawn_at(&mut r, 1_000.0, true);
    for (at, focused) in [(1_100.0, false), (1_159.0, false), (1_160.0, true), (1_500.0, false), (1_559.0, false)] {
        drawn_at(&mut r, at, focused);
        assert!(r.sound.listening(), "{at}");
    }
    drawn_at(&mut r, 1_560.0, false);
    closed_and_kept(&r, LEFT);
    assert!(r.sees(LEFT) && r.sees("Send"), "said on the recording: {:?}", r.texts());
}

/// Under Wayland a window doesn't know that it was minimized: no frame is asked for any more, and
/// that is how it is seen. So does whatever else keeps the bar from being drawn (here, the room
/// made read-only).
#[test]
fn a_bar_no_longer_drawn_closes_the_microphone() {
    let mut r = Rig::new("talk-mic-wayland", vec![]);
    r.record(3_000);
    for _ in 0..3 {
        r.logic(Default::default());
    }
    closed_and_kept(&r, STOPPED);

    let mut r = Rig::new("talk-mic-read-only", vec![]);
    r.record(3_000);
    rooms(&mut r.a, "sample", vec![TalkRoom { read_only: true, ..room("r1", "Agenda", 300) }, room("r2", "Budget", 200)], vec![]);
    r.a.session.talk_chats.read_only = true;
    r.frames(4);
    closed_and_kept(&r, STOPPED);
}

/// A microphone open that no recording on screen answers for is closed, what it heard let go.
#[test]
fn a_microphone_without_its_bar_is_closed() {
    let mut r = Rig::new("talk-mic-stray", vec![]);
    r.a.services.audio().unwrap().record().unwrap();
    assert!(r.sound.listening());
    r.frames(1);
    assert!(!r.sound.listening());
    assert_eq!(r.sound.asked(), ["record", "discard"]);
}

/// After ten minutes: stopped by the computer's sound, which gives no trouble, or by the window
/// should that one go on. It is said before, in the last minute.
#[test]
fn ten_minutes_close_the_microphone() {
    const TEN: &str = "Recordings stop after 10 minutes";
    let mut r = Rig::new("talk-mic-ten", vec![]);
    r.record(530_000);
    assert!(!r.sees(TEN));
    r.sound.pass(20_000);
    assert!(r.sees(TEN) && r.sound.listening());
    r.sound.pass(49_900);
    r.frames(1);
    r.sound.runs_out();
    r.frames(1);
    closed_and_kept(&r, TEN);
    assert!(r.sees("0:00 / 9:59"), "{:?}", r.texts());

    let mut r = Rig::new("talk-mic-ten-window", vec![]);
    r.record(599_000);
    r.sound.pass(1_000);
    r.frames(1);
    closed_and_kept(&r, TEN);
}

fn ringing(a: &mut MailApp, id: i64, token: &str) {
    let note = TalkNote {
        id,
        token: token.into(),
        kind: NoteKind::Call,
        at: NOW,
        actor: Some(NoteActor { id: "bo".into(), name: "Bo Exemple".into(), guest: false, federated: None }),
        should_notify: true,
        room_name: String::new(),
    };
    let notices = vec![TalkNotice { note, what: Noticed::Ringing, fresh: true }];
    a.session.apply(talk_event(talk::Event::Notices { account: "sample".into(), notices, first: false }));
}

/// A call that rings closes it. The user may then open it again: the ring heard once doesn't
/// close it twice.
#[test]
fn a_call_that_rings_closes_the_microphone() {
    let mut r = Rig::new("talk-mic-ring", vec![]);
    rooms(&mut r.a, "sample", vec![room("r1", "Agenda", 300), TalkRoom { call: true, ..room("r2", "Budget", 200) }], vec![]);
    r.record(3_000);
    ringing(&mut r.a, 7, "r2");
    r.frames(1);
    assert!(r.a.session.talk_ringing().is_some(), "the call rings");
    closed_and_kept(&r, STOPPED);
    // Let go, then the button again, the bar of the call still there.
    assert!(r.sees(STOPPED));
    r.click("Discard");
    r.click(RECORD);
    r.frames(5);
    assert!(r.sound.listening() && r.a.session.talk_ringing().is_some());
}

/// While the microphone opens, the mark is a ring and nothing counts; Stop then keeps nothing.
/// One that never opens says why, once.
#[test]
fn a_microphone_that_takes_its_time_is_seen_opening() {
    let mut r = Rig::new("talk-mic-slow", vec![]);
    r.sound.slow();
    r.click(RECORD);
    r.frames(20);
    assert!(r.sees("Opening the microphone…") && r.sound.listening());
    assert_eq!(red_discs(&mut r), 0);
    r.sound.opens();
    r.sound.pass(1_000);
    assert!(r.sees("0:01") && !r.sees("Opening the microphone…"));
    r.click("Discard");
    r.click(RECORD);
    r.click("Stop");
    assert!(!r.sound.listening() && r.kept().is_empty() && r.sees("Write a message"));
    assert_eq!(r.sound.asked(), ["record", "discard", "record", "discard"]);
    r.click(RECORD);
    r.sound.lose(Trouble::NoSound);
    r.frames(3);
    assert!(r.ui().taking.is_none() && r.kept().is_empty());
    assert!(r.sees(Trouble::NoSound.said()));
}

/// A muted microphone is said while it records, beside how long it is and without moving the
/// buttons, and no longer once something is heard; stopped, what is left of the silence is why.
#[test]
fn a_muted_microphone_is_said_while_it_records() {
    let mut r = Rig::new("talk-mic-muted", vec![]);
    r.record(1_000);
    let stop = r.named("Stop");
    for why in [Trouble::Silent, Trouble::Muted] {
        assert!(!r.sees(why.said()));
        r.sound.quiet(Some(why));
        r.sound.pass(1_000);
        assert!(r.sees(why.said()), "{:?}", r.texts());
        assert_eq!(r.named("Stop"), stop, "where the pointer goes");
        assert!(r.sound.listening() && r.kept().is_empty(), "it goes on: the user turns it on and speaks");
        r.sound.quiet(None);
        r.sound.pass(1_000);
    }
    r.sound.quiet(Some(Trouble::Muted));
    r.sound.pass(1_000);
    r.sound.refuse(Trouble::Muted);
    r.click("Stop");
    assert!(r.kept().is_empty() && r.sees("Write a message") && r.sees(Trouble::Muted.said()));
}

/// In a narrow window, and in the languages that take the most room, what is said of a muted
/// microphone is said whole, under the bar when it has no room in it.
#[test]
fn a_muted_microphone_is_said_whole_in_a_narrow_window() {
    for (language, width) in [("de", 760.0), ("ru", 620.0), ("fr", 1280.0), ("ar", 760.0)] {
        let mut r = Rig::new(&format!("talk-mic-muted-{language}"), vec![]);
        r.size.x = width;
        r.a.ui.language = language.into();
        r.frames(3);
        r.a.act(Action::Sound(SoundAct::Record { chat: row_id("sample", "r1"), thread: None }));
        r.sound.quiet(Some(Trouble::Silent));
        r.sound.pass(4_000);
        r.frames(3);
        let why = Trouble::Silent.said();
        assert_ne!(why, "Only silence comes from the microphone: it may be muted, by a key or in the sound settings", "{language}");
        let seen = texts_of(&frame_shapes(&r.ctx, &mut r.a, vec![], r.size));
        let at = seen.iter().find(|(t, _)| t == why).unwrap_or_else(|| panic!("{language}: {seen:?}")).1;
        assert!(at.left() >= 0.0 && at.right() <= width && at.bottom() <= r.size.y, "{language}: {at:?}");
        crate::i18n::set_current(crate::i18n::Lang::EN);
    }
}

/// The headset unplugged, or the computer asleep: why is said, and what was recorded until then is
/// kept.
#[test]
fn a_microphone_lost_on_the_way_keeps_what_it_heard() {
    for (name, why) in [("talk-mic-lost", Trouble::Lost), ("talk-mic-slept", Trouble::Slept)] {
        let mut r = Rig::new(name, vec![]);
        r.record(4_000);
        r.sound.lose(why);
        r.frames(1);
        closed_and_kept(&r, why.said());
        assert!(r.sees("Send") && r.sees("0:00 / 0:04"), "{:?}", r.texts());
    }
}

/// What was recorded can't be used (nothing but silence, the disk is full): why is said, under
/// the box of its conversation, or as a notice for a user who is elsewhere; nothing is kept.
#[test]
fn a_recording_that_cant_be_had_says_why() {
    let why = Trouble::Silent.said();
    let mut r = Rig::new("talk-mic-silence", vec![]);
    r.record(2_000);
    r.sound.refuse(Trouble::Silent);
    r.click("Stop");
    assert!(r.kept().is_empty() && r.sees(why) && !r.said(why) && r.sees("Write a message"));
    r.record(2_000);
    r.sound.refuse(Trouble::Silent);
    open(&mut r.a, "r2");
    r.frames(1);
    assert!(!r.sound.listening() && r.kept().is_empty() && r.said(why));
    assert!(r.ui().refused.is_none(), "not said of the conversation opened since");
}
