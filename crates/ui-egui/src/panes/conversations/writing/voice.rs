// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A voice message recorded from the box of a Talk conversation: the microphone's button, the
//! recording in the box's place, listened to before it is sent (`talk.sendVoice`).

/// What a conversation asks of the computer's sound ([`crate::Action::Sound`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SoundAct {
    /// Open the microphone: on the user's click only.
    Record,
    /// Close it and let what was recorded go.
    Discard,
    /// Hold the sound being played, or go on with it.
    Pause,
    Resume,
    /// Go to that place in it, in milliseconds.
    Seek(u64),
    /// Play at that percentage of the speed ([`crate::SPEEDS`]).
    Speed(u16),
}

/// What the screen knows of the computer's sound, as looked at this frame.
#[derive(Clone, Debug, Default)]
pub(crate) struct SoundUi {
    /// The recording under way.
    pub(crate) recording: Option<crate::Recording>,
    /// The sound played last.
    pub(crate) playing: Option<crate::Playing>,
}
