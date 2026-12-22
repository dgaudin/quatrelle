// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: sound in a Talk conversation, on a computer whose sound is the test's
//! (`services/audio/fake.rs`): the microphone, a voice message, the player.

use super::*;
use crate::conversations::SoundAct;
use crate::services::audio::fake::{Sound, WithSound};
use crate::{Action, Trouble};

/// The microphone opens on what the window asks alone, and the screen knows it at the next frame;
/// refused, why is said; without a sound at all, nothing happens.
#[test]
fn the_microphone_is_the_windows_to_open() {
    let (mut a, dir, _) = talk_app("talk-mic");
    let ctx = egui::Context::default();
    a.act(Action::Sound(SoundAct::Record));
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.conversations.sound.recording.is_none(), "no sound on this computer");

    let sound = Sound::new(std::path::Path::new("/nowhere/voice.wav"), 1_000);
    a.services = Box::new(WithSound(NOW, sound.clone()));
    sound.refuse(Trouble::NoMicrophone);
    a.act(Action::Sound(SoundAct::Record));
    assert!(!sound.listening());
    frame(&ctx, &mut a, vec![]);
    let seen = texts(&ctx, &mut a);
    assert!(seen.iter().any(|(t, _)| t.contains("No microphone was found")), "{seen:?}");

    a.act(Action::Sound(SoundAct::Record));
    assert!(sound.listening());
    sound.pass(1_200);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.ui.conversations.sound.recording.map(|r| r.ms), Some(1_200));
    a.act(Action::Sound(SoundAct::Discard));
    frame(&ctx, &mut a, vec![]);
    assert!(!sound.listening() && a.ui.conversations.sound.recording.is_none());
    assert_eq!(sound.asked(), ["record", "record", "discard"]);
    let _ = std::fs::remove_dir_all(dir);
}
