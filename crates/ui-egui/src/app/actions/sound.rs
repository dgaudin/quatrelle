// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a conversation asks of the computer's sound ([`SoundAct`]), done with
//! [`Services::audio`](crate::Services::audio), and where it stands, looked at each frame for the
//! screen to draw ([`crate::conversations::SoundUi`]).

use super::*;
use crate::conversations::SoundAct;

/// How often the screen is drawn while something is recorded or played.
const TICK: std::time::Duration = std::time::Duration::from_millis(100);

impl MailApp {
    /// What was asked, done; what the computer can't do is said. Nothing where there is no sound.
    pub(crate) fn sound_act(&mut self, a: SoundAct) {
        let Some(audio) = self.services.audio() else { return };
        let done = match a {
            SoundAct::Record => audio.record(),
            SoundAct::Discard => {
                audio.discard();
                Ok(())
            }
            SoundAct::Pause => {
                audio.pause();
                Ok(())
            }
            SoundAct::Resume => {
                audio.resume();
                Ok(())
            }
            SoundAct::Seek(ms) => {
                audio.seek(ms);
                Ok(())
            }
            SoundAct::Speed(percent) => {
                audio.speed(percent);
                Ok(())
            }
        };
        if let Err(t) = done {
            self.session.notice(t.said().to_string(), true);
        }
    }

    /// What is recorded and played now, for the screen; what went wrong since the last frame is
    /// said.
    pub(crate) fn sound_each_frame(&mut self, ctx: &egui::Context) {
        let Some(audio) = self.services.audio() else { return };
        let now = &mut self.ui.conversations.sound;
        (now.recording, now.playing) = (audio.recording(), audio.playing());
        if now.recording.is_some() || now.playing.as_ref().is_some_and(|p| !p.paused && !p.ended) {
            ctx.request_repaint_after(TICK);
        }
        if let Some(t) = audio.take_trouble() {
            self.session.notice(t.said().to_string(), true);
        }
    }
}
