// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Sound, as the window asks it of the computer ([`Audio`], had by
//! [`Services::audio`](super::Services::audio)): the microphone recorded to a file, and a sound
//! played. One recording and one sound at a time.
//!
//! None of it waits: a recording or a sound asked for starts when the computer has it, and what
//! went wrong since is told once ([`Audio::take_trouble`]). The window looks at each frame.
//!
//! The microphone opens only by [`Audio::record`], which the window calls on the user's click and
//! nothing else does: no command, so no agent. Whoever calls it shows the recording for as long as
//! [`Audio::recording`] says there is one.

use std::path::PathBuf;
use std::sync::Arc;

#[cfg(test)]
pub(crate) mod fake;

/// The speeds a sound is played at, in hundredths. The voice's pitch rises with them.
pub const SPEEDS: [u16; 3] = [100, 150, 200];

/// Why the computer couldn't record or play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// There is no microphone.
    NoMicrophone,
    /// The system doesn't let Quatrelle use it.
    Refused,
    /// It opens and gives perfect silence, which no microphone hears: it is muted, or kept from
    /// Quatrelle without a word.
    Silent,
    /// The system says itself that it is muted.
    Muted,
    /// There is no way to play or record at all (no sound server, no output).
    NoSound,
    /// Another program holds it.
    Busy,
    /// The sound isn't one Quatrelle can play.
    Unreadable,
    /// The recording couldn't be written.
    Disk,
    /// It stopped on its own (the headset was unplugged).
    Lost,
    /// The computer slept while the microphone was open.
    Slept,
}

impl Trouble {
    pub const ALL: [Trouble; 10] = [
        Trouble::NoMicrophone,
        Trouble::Refused,
        Trouble::Silent,
        Trouble::Muted,
        Trouble::NoSound,
        Trouble::Busy,
        Trouble::Unreadable,
        Trouble::Disk,
        Trouble::Lost,
        Trouble::Slept,
    ];

    /// What is said of it, in the interface's language.
    pub fn said(self) -> &'static str {
        match self {
            Trouble::NoMicrophone => tl!("No microphone was found"),
            Trouble::Refused => tl!("This computer doesn't let Quatrelle use the microphone: check its privacy settings"),
            Trouble::Silent => tl!("Only silence comes from the microphone: it may be muted, by a key or in the sound settings"),
            Trouble::Muted => tl!("Your microphone is muted: turn it on in the sound settings"),
            Trouble::NoSound if cfg!(any(windows, target_os = "macos")) => tl!("This computer has no speakers or headphones"),
            Trouble::NoSound => tl!("No sound server answers (PulseAudio or PipeWire)"),
            Trouble::Busy => tl!("Another program is using the microphone or the speakers"),
            Trouble::Unreadable => tl!("Quatrelle can't play this sound: open it with another app"),
            Trouble::Disk => tl!("The recording couldn't be saved on this computer"),
            Trouble::Lost => tl!("The sound stopped: the microphone or the speakers are no longer there"),
            Trouble::Slept => tl!("The recording stopped: the computer was asleep"),
        }
    }
}

/// A recording under way.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Recording {
    /// How long it is, in milliseconds.
    pub ms: u64,
    /// How loud it is now, from 0 to 1.
    pub level: f32,
    /// Only silence comes from the microphone, long enough for the user to be told while they can
    /// still turn it on: [`Trouble::Silent`], or [`Trouble::Muted`] where the system says so. It goes
    /// on recording, and this is none again as soon as something is heard.
    pub quiet: Option<Trouble>,
}

/// The sound being played, or paused.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Playing {
    /// The name it was given ([`Audio::play`]).
    pub id: String,
    /// Where it is, and how long it is in all (0: not known yet), in milliseconds.
    pub ms: u64,
    pub total: u64,
    pub paused: bool,
    /// It came to its end: played again, it starts over.
    pub ended: bool,
}

/// The computer's microphone and speakers.
pub trait Audio {
    /// Open the microphone and record to a file of the user's own. A sound being played pauses.
    fn record(&mut self) -> Result<(), Trouble>;
    /// The recording under way: none before it starts, once it is stopped, or when it was lost or
    /// the computer slept ([`Audio::take_trouble`] says so; what was recorded can still be taken by
    /// [`Audio::stop`]).
    fn recording(&self) -> Option<Recording>;
    /// Close the microphone: the recording's file (a WAV), the window's from then on.
    fn stop(&mut self) -> Result<PathBuf, Trouble>;
    /// Close the microphone and delete what was recorded.
    fn discard(&mut self);
    /// Play `sound` (a file's bytes), called `id`, from `from_ms`, in place of the one before.
    fn play(&mut self, id: &str, sound: Arc<[u8]>, from_ms: u64) -> Result<(), Trouble>;
    /// Hold the sound where it is; [`Audio::resume`] goes on from there.
    fn pause(&mut self);
    fn resume(&mut self);
    /// Go to `ms` in the sound, played or paused.
    fn seek(&mut self, ms: u64);
    /// Play at `percent` of the speed (one of [`SPEEDS`]), this sound and the next.
    fn speed(&mut self, percent: u16);
    /// The sound played last, until another is.
    fn playing(&self) -> Option<Playing>;
    /// What went wrong since it was last asked, once.
    fn take_trouble(&mut self) -> Option<Trouble>;
}
