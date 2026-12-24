// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the recording, its review, one not sent and the players as they are drawn, light and
//! dark, in a narrow window and in Arabic: all of it in the window.

use super::super::super::super::super::list::follow_up::{Textures, frame_with_size};
use super::*;

/// `n` frames, their letters kept for the next picture.
fn frames(r: &mut Rig, tex: &mut Textures, n: usize) {
    for _ in 0..n {
        frame_with_size(&r.ctx, &mut r.a, tex, vec![], None, (r.size.x as usize, r.size.y as usize));
    }
}

/// The window drawn once settled, painted as `name` when pictures are asked for: its texts.
fn look(r: &mut Rig, tex: &mut Textures, name: &str) -> Vec<(String, egui::Rect)> {
    let size = (r.size.x as usize, r.size.y as usize);
    frames(r, tex, 12);
    let png = std::env::var_os("QUATRELLE_FRAME_PNG").map(|d| PathBuf::from(d).join(format!("talk-t8-{name}.png")));
    let (_, shapes) = frame_with_size(&r.ctx, &mut r.a, tex, vec![], png, size);
    texts_of(&shapes)
}

/// The scenes, one after the other, at `size` in `language`.
fn scenes(name: &str, size: (f32, f32), dark: bool, language: &str) {
    let sounds = vec![sound("8", "interview-studio.mp3", false), sound("9", "Voice message 1.wav", true)];
    let mut r = Rig::new(&format!("talk-look-{name}"), sounds);
    let font = ["/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"];
    let font = font.iter().find_map(|f| std::fs::read(f).ok()).filter(|_| language == "ar");
    r.a.services = Box::new(Room(r.desk.clone(), r.sound.clone(), font));
    r.ctx = egui::Context::default();
    r.ctx.enable_accesskit();
    r.a.ui.fonts_ready = false;
    r.size = egui::vec2(size.0, size.1);
    r.a.ui.dark = Some(dark);
    r.a.ui.language = language.into();
    pretend::with(|p| p.sounds.insert(("6".into(), "9".into())));
    let own = Sender::User { id: "ana".into(), name: "Ana Exemple".into(), identity_type: None, tenant_id: None };
    messages(&mut r.a, "r1", vec![ChatMessage { attachments: vec![sound("9", "b.wav", true)], body: Default::default(), ..from("r1", 6, own, "") }]);
    let mut tex = Textures::default();
    look(&mut r, &mut tex, &format!("{name}-0-idle"));
    let chat = row_id("sample", "r1");
    r.a.act(Action::Sound(SoundAct::Listen { chat: chat.clone(), message: "5".into(), attachment: "9".into() }));
    look(&mut r, &mut tex, &format!("{name}-1-fetching"));
    pretend::with(|p| p.heard.push_back(TalkHeard { message: "5".into(), attachment: "9".into(), result: Ok(vec![1]) }));
    frames(&mut r, &mut tex, 2);
    r.sound.pass(7_000);
    // The microphone pauses it: the bar of the recording under it.
    frames(&mut r, &mut tex, 1);
    r.a.act(Action::Sound(SoundAct::Record { chat: chat.clone(), thread: None }));
    // Enough of them for a picture; a few tell as much to the assertions.
    let (times, each) = if std::env::var_os("QUATRELLE_FRAME_PNG").is_some() { (123_u32, 100) } else { (12, 1_025) };
    for k in 0..times {
        let voice = (f64::from(k) * 0.9).sin() * (f64::from(k) * 0.23).cos();
        r.sound.loud(0.45 + 0.4 * voice as f32);
        r.sound.pass(each);
        frames(&mut r, &mut tex, 1);
    }
    let seen = look(&mut r, &mut tex, &format!("{name}-2-recording"));
    inside(&r, &seen);
    for (n, why) in [("a", Trouble::Silent), ("b", Trouble::Muted)] {
        r.sound.quiet(Some(why));
        r.sound.pass(100);
        let seen = look(&mut r, &mut tex, &format!("{name}-2{n}-quiet"));
        inside(&r, &seen);
    }
    r.sound.quiet(None);
    r.sound.pass(100);
    frames(&mut r, &mut tex, 1);
    r.a.act(Action::Sound(SoundAct::Discard { what: Voice::Now, sure: false }));
    look(&mut r, &mut tex, &format!("{name}-3-question"));
    r.a.act(Action::Sound(SoundAct::Keep));
    r.a.act(Action::Sound(SoundAct::Stop));
    let n = r.ui().kept[0].n;
    r.a.act(Action::Sound(SoundAct::Review(n)));
    r.sound.pass(4_000);
    let seen = look(&mut r, &mut tex, &format!("{name}-4-review"));
    inside(&r, &seen);
    r.a.act(Action::Sound(SoundAct::Send(n)));
    look(&mut r, &mut tex, &format!("{name}-5-sending"));
    let error = Some("Nextcloud can't be reached right now".to_string());
    pretend::with(|p| p.sent.push_back(TalkVoiceSent { ask: 1, chat, path: String::new(), error }));
    let seen = look(&mut r, &mut tex, &format!("{name}-6-failed"));
    inside(&r, &seen);
    // A recording a call stopped, a player whose sound can't be played.
    r.a.act(Action::Sound(SoundAct::Discard { what: Voice::Kept(n), sure: true }));
    r.a.act(Action::Sound(SoundAct::Listen { chat: row_id("sample", "r1"), message: "5".into(), attachment: "9".into() }));
    frames(&mut r, &mut tex, 1);
    r.sound.lose(Trouble::Unreadable);
    frames(&mut r, &mut tex, 1);
    r.a.act(Action::Sound(SoundAct::Record { chat: row_id("sample", "r1"), thread: None }));
    frames(&mut r, &mut tex, 1);
    r.sound.pass(83_000);
    frames(&mut r, &mut tex, 1);
    r.sound.lose(Trouble::Lost);
    let seen = look(&mut r, &mut tex, &format!("{name}-7-stopped"));
    inside(&r, &seen);
    // Quatrelle closed meanwhile.
    let voices = crate::dialogs::VoicesLost { sending: 1, kept: 2, rooms: "Agenda, Budget".into(), files: 0, laters: 0, not_kept: 0 };
    r.a.ui.dialog = Some(crate::dialogs::Dialog::LostOnClose { unsent: 0, changes: 0, sending: 0, voices });
    let seen = look(&mut r, &mut tex, &format!("{name}-8-closing"));
    inside(&r, &seen);
    crate::i18n::set_current(crate::i18n::Lang::EN);
}

/// Nothing of the conversation is cut by the window's right edge.
#[track_caller]
fn inside(r: &Rig, seen: &[(String, egui::Rect)]) {
    let out: Vec<_> = seen.iter().filter(|(_, b)| b.right() > r.size.x + 0.5 && b.bottom() > r.size.y / 2.0).collect();
    assert!(out.is_empty(), "{out:?}");
}

#[test]
fn the_sounds_are_drawn_light_and_dark() {
    scenes("light", (1280.0, 800.0), false, "en");
    scenes("dark", (1280.0, 800.0), true, "fr");
}

#[test]
fn the_sounds_are_drawn_in_a_narrow_window() {
    scenes("narrow", (760.0, 640.0), false, "de");
}

#[test]
fn the_sounds_are_drawn_in_arabic() {
    scenes("arabic", (1280.0, 800.0), false, "ar");
}
