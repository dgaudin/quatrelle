// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: sound in a Talk conversation, on a computer whose sound is the test's
//! (`services/audio/fake.rs`) and with an engine's answers made up
//! (`writing/voice/engine.rs`): when the microphone opens and closes ([`microphone`]), a voice
//! message listened to and sent ([`sending`]), what closing Quatrelle would lose of them
//! ([`closing`]), one said in a thread ([`threads`]), and the players of the messages' sounds
//! ([`listening`]). [`looks`] draws them;
//! with `QUATRELLE_FRAME_PNG` set to a folder, they are painted there. No test opens a real device.

use std::path::PathBuf;

use quatrelle_engine::{TalkHeard, TalkVoiceSent};
use serde_json::Value;

use super::*;
use crate::conversations::SoundAct;
use crate::conversations::writing::voice::engine::pretend::{self, Pretence};
use crate::conversations::writing::voice::{Stage, Voice};
use crate::services::audio::fake::Sound;
use crate::{Action, Audio, Trouble};

mod closing;
mod listening;
mod looks;
mod microphone;
mod sending;
mod threads;

/// The recording stopped by something else than the user's click.
const STOPPED: &str = "The recording stopped; it is kept in its conversation";
/// The microphone's button.
const RECORD: &str = "Record a voice message";

/// The desk of the file tests, and a computer's sound.
struct Room(Rc<RefCell<Desk>>, Sound, Option<Vec<u8>>);

impl crate::Services for Room {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    fn open_path(&mut self, path: &std::path::Path) -> Result<(), String> {
        self.0.borrow_mut().opened.push(path.to_path_buf());
        Ok(())
    }
    fn ask_file(&mut self, ask: crate::FileAsk) -> bool {
        self.0.borrow_mut().asked.push(ask);
        true
    }
    fn audio(&mut self) -> Option<&mut dyn Audio> {
        Some(&mut self.1)
    }
    fn rtl_font(&mut self) -> Option<Vec<u8>> {
        self.2.clone()
    }
}

/// The app in Talk, room `r1` open and `r2` beside it, with the test's sound and engine.
struct Rig {
    a: MailApp,
    ctx: egui::Context,
    dir: PathBuf,
    jobs: Shared<Job>,
    desk: Rc<RefCell<Desk>>,
    sound: Sound,
    /// What the microphone records to.
    file: PathBuf,
    size: egui::Vec2,
    _engine: Pretence,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A sound in a message, 20 seconds of it as the fake computer plays it.
fn sound(id: &str, name: &str, voice: bool) -> Attachment {
    Attachment::Shared {
        id: id.into(),
        name: name.into(),
        path: Some(format!("/Talk/{name}")),
        link: Some(format!("https://cloud.example/f/{id}")),
        size: Some(320 * 1024),
        mime: Some("audio/mpeg".into()),
        preview: None,
        audio: true,
        voice,
        no_save: false,
    }
}

fn bo() -> Sender {
    Sender::User { id: "bo".into(), name: "Bo Exemple".into(), identity_type: None, tenant_id: None }
}

impl Rig {
    /// With these sounds in message 5 of `r1`, each one that can be listened to.
    fn new(name: &str, sounds: Vec<Attachment>) -> Rig {
        let engine = Pretence::new();
        let (mut a, dir, jobs) = talk_app(name);
        rooms(&mut a, "sample", vec![room("r1", "Agenda", NOW), room("r2", "Budget", NOW - 60)], vec![]);
        open(&mut a, "r1");
        pretend::with(|p| {
            for s in &sounds {
                let Attachment::Shared { id, .. } = s else { continue };
                p.sounds.insert(("5".into(), id.clone()));
            }
        });
        messages(&mut a, "r1", vec![ChatMessage { attachments: sounds, body: Default::default(), ..from("r1", 5, bo(), "") }]);
        let file = dir.join("voice-1.wav");
        std::fs::write(&file, "the fake's recording").unwrap();
        let (sound, desk) = (Sound::new(&file, 20_000), Rc::new(RefCell::new(Desk::default())));
        a.services = Box::new(Room(desk.clone(), sound.clone(), None));
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut rig = Rig { a, ctx, dir, jobs, desk, sound, file, size: egui::vec2(SIZE.0 as f32, SIZE.1 as f32), _engine: engine };
        rig.frames(4);
        rig
    }

    fn frame(&mut self, events: Vec<Event>) {
        frame_sized(&self.ctx, &mut self.a, events, self.size);
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame(vec![]);
        }
    }

    /// The window can't be seen: eframe runs `logic` alone, with what it knows of it.
    fn logic(&mut self, viewport: egui::ViewportInfo) {
        let input = RawInput { viewports: std::iter::once((egui::ViewportId::ROOT, viewport)).collect(), ..Default::default() };
        let a = &mut self.a;
        let _ = self.ctx.run_logic(&input, |ctx| a.logic(ctx));
    }

    /// Where what a screen reader calls `label` is, once the panels have their heights.
    fn named(&mut self, label: &str) -> Vec<egui::Rect> {
        self.frames(3);
        let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)), ..Default::default() };
        let a = &mut self.a;
        let mut out = self.ctx.run_ui(input, |ui| a.ui(ui));
        out.textures_delta.clear();
        let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
        let place = |b: egui::accesskit::Rect| egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32));
        nodes.iter().filter(|(_, n)| n.label().or(n.value()) == Some(label)).filter_map(|(_, n)| n.bounds().map(place)).collect()
    }

    fn click(&mut self, label: &str) {
        let at = self.named(label).first().unwrap_or_else(|| panic!("{label:?} on screen: {:?}", self.texts())).center();
        click_at(&self.ctx, &mut self.a, at, 1, self.size);
    }

    /// Two clicks at `at`, a few frames apart as a hand makes them.
    fn double_click(&mut self, at: egui::Pos2) {
        self.frames(20);
        self.frame(vec![Event::PointerMoved(at)]);
        for _ in 0..2 {
            for pressed in [true, false] {
                self.frame(vec![Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
            }
            self.frames(4);
        }
    }

    /// The keyboard given to what a screen reader calls `label` and is a `role`.
    fn focus(&mut self, label: &str, role: egui::accesskit::Role) {
        self.frames(3);
        let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)), ..Default::default() };
        let a = &mut self.a;
        let mut out = self.ctx.run_ui(input, |ui| a.ui(ui));
        out.textures_delta.clear();
        let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
        let target_node = nodes.iter().find(|(_, n)| n.label() == Some(label) && n.role() == role).unwrap_or_else(|| panic!("{label:?}")).0;
        let (action, target_tree) = (egui::accesskit::Action::Focus, egui::accesskit::TreeId::ROOT);
        self.frame(vec![Event::AccessKitActionRequest(egui::accesskit::ActionRequest { action, target_tree, target_node, data: None })]);
        self.frames(2);
    }

    fn key(&mut self, key: Key) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }]);
        }
        self.frames(1);
    }

    fn texts(&mut self) -> Vec<String> {
        self.frames(2);
        texts_of(&frame_shapes(&self.ctx, &mut self.a, vec![], self.size)).into_iter().map(|(t, _)| t).collect()
    }

    fn sees(&mut self, text: &str) -> bool {
        self.texts().iter().any(|t| t == text)
    }

    /// The button clicked and `ms` recorded.
    fn record(&mut self, ms: u64) {
        self.click(RECORD);
        assert!(self.sound.listening(), "the click opens it");
        self.sound.pass(ms);
        self.frames(1);
        assert_eq!(self.ui().taking.as_ref().map(|t| t.ms), Some(ms));
    }

    fn ui(&self) -> &crate::conversations::SoundUi {
        &self.a.ui.conversations.sound
    }

    /// The conversations with a recording kept, and where each one is.
    fn kept(&self) -> Vec<(String, Stage)> {
        self.ui().kept.iter().map(|k| (k.chat.clone(), k.stage.clone())).collect()
    }

    fn said(&self, text: &str) -> bool {
        self.a.session.notices.iter().any(|n| n.text == text)
    }

    /// The commands the engine was asked since the last call.
    fn ran(&self) -> Vec<(String, Value)> {
        pretend::with(|p| std::mem::take(&mut p.ran)).unwrap_or_default()
    }

    /// The bytes of message 5's sound `id` come.
    fn heard(&mut self, id: &str, result: Result<Vec<u8>, String>) {
        pretend::with(|p| p.heard.push_back(TalkHeard { message: "5".into(), attachment: id.into(), result }));
        self.frames(2);
    }

    /// The voice message asked for as `ask` in `r1` went, or didn't.
    fn went(&mut self, ask: u64, error: Option<&str>) {
        let (chat, path) = (row_id("sample", "r1"), self.file.to_string_lossy().into_owned());
        pretend::with(|p| p.sent.push_back(TalkVoiceSent { ask, chat, path, error: error.map(str::to_string) }));
        self.frames(2);
    }
}
