// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The microphone and speakers of Windows (WASAPI, shared with the other programs), by the `cpal`
//! crate: its callbacks, on a thread of its own, only pass the sound on to ours and back.

use std::collections::VecDeque;
use std::fmt::Display;
use std::ops::ControlFlow;
use std::sync::mpsc::{RecvTimeoutError, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ::cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use ::cpal::{StreamConfig, StreamError};
use quatrelle_sound::Format;
use quatrelle_ui_egui::Trouble;

use super::{AHEAD, Device, Ear, Next, TICK, Voice, lock};

/// Pieces heard and not written yet, at most: several seconds, past which some are lost rather
/// than the memory filled.
const PIECES: usize = 512;
/// What the speakers themselves still have to play once they have taken the last sample.
const TAIL: Duration = Duration::from_millis(100);

/// Windows' own microphone and speakers: the ones its settings name.
pub(super) struct Wasapi;

/// What the microphone's callbacks pass on.
enum Heard {
    Samples(Vec<f32>),
    Gone,
}

impl Device for Wasapi {
    fn listen(&self, ear: &mut dyn Ear) -> Result<(), Trouble> {
        let device = ::cpal::default_host().default_input_device().ok_or(Trouble::NoMicrophone)?;
        let config = device.default_input_config().map_err(|e| trouble(&e, Trouble::NoMicrophone))?.config();
        let format = shape(&config);
        let (pass, heard) = sync_channel(PIECES);
        let gone = pass.clone();
        let take = move |samples: &[f32], _: &_| {
            let _ = pass.try_send(Heard::Samples(samples.to_vec()));
        };
        let end = move |e: StreamError| {
            if ends(&e) {
                // With no room to say so, the channel closed says it.
                let _ = gone.try_send(Heard::Gone);
            }
        };
        // Let go while the device took its time: the microphone isn't opened, nor started.
        if !ear.wanted() {
            return Ok(());
        }
        let stream = device.build_input_stream(&config, take, end, None).map_err(|e| trouble(&e, Trouble::NoMicrophone))?;
        if !ear.wanted() {
            return Ok(());
        }
        stream.play().map_err(|e| trouble(&e, Trouble::NoMicrophone))?;
        loop {
            let went_on = match heard.recv_timeout(TICK) {
                Ok(Heard::Samples(samples)) => ear.heard(format, &samples),
                Err(RecvTimeoutError::Timeout) => ear.heard(format, &[]),
                Ok(Heard::Gone) | Err(RecvTimeoutError::Disconnected) => return Err(Trouble::Lost),
            };
            if went_on == ControlFlow::Break(()) {
                return Ok(());
            }
        }
    }

    fn speak(&self, voice: &mut dyn Voice) -> Result<(), Trouble> {
        let device = ::cpal::default_host().default_output_device().ok_or(Trouble::NoSound)?;
        let config = device.default_output_config().map_err(|e| trouble(&e, Trouble::NoSound))?.config();
        let format = shape(&config);
        let channels = usize::from(format.channels.max(1));
        let ahead = usize::try_from(u128::from(format.rate) * AHEAD.as_millis() / 1000).unwrap_or(0);
        let queue = Arc::new(Mutex::new(VecDeque::<f32>::new()));
        let (gone, watch) = sync_channel(1);
        let given = queue.clone();
        let play = move |out: &mut [f32], _: &_| {
            let mut given = lock(&given);
            out.fill_with(|| given.pop_front().unwrap_or(0.0));
        };
        let end = move |e: StreamError| {
            if ends(&e) && matches!(gone.try_send(()), Err(TrySendError::Full(()))) {
                log::debug!("the speakers were lost already");
            }
        };
        let stream = device.build_output_stream(&config, play, end, None).map_err(|e| trouble(&e, Trouble::NoSound))?;
        stream.play().map_err(|e| trouble(&e, Trouble::NoSound))?;
        // Until when the last sample taken may still be heard.
        let mut until = Instant::now();
        loop {
            let left = lock(&queue).len() / channels;
            if left > 0 {
                until = Instant::now() + TAIL;
            }
            let waiting = left.max(usize::from(Instant::now() < until));
            match voice.turn(format, waiting, ahead.saturating_sub(left)) {
                Next::More(samples) => {
                    if !samples.is_empty() {
                        until = Instant::now() + TAIL;
                    }
                    lock(&queue).extend(samples);
                }
                Next::Forget => {
                    lock(&queue).clear();
                    until = Instant::now();
                }
                Next::Over => {}
                Next::Stop => return Ok(()),
            }
            match watch.recv_timeout(TICK) {
                Err(RecvTimeoutError::Timeout) => {}
                Ok(()) | Err(RecvTimeoutError::Disconnected) => return Err(Trouble::Lost),
            }
        }
    }
}

fn shape(config: &StreamConfig) -> Format {
    Format { channels: config.channels, rate: config.sample_rate }
}

/// Whether a stream is over with that; a gap in the sound isn't.
fn ends(e: &StreamError) -> bool {
    log::info!("the sound's stream: {e}");
    !matches!(e, StreamError::BufferUnderrun)
}

/// Why a device couldn't be opened; `missing` is the trouble of there being none.
fn trouble(e: &impl Display, missing: Trouble) -> Trouble {
    let said = e.to_string();
    log::warn!("the sound device can't be opened: {said}");
    by_code(&said, missing)
}

/// Windows' own reason is only in the text, by its number, written in either of two ways.
fn by_code(said: &str, missing: Trouble) -> Trouble {
    // E_ACCESSDENIED: the privacy settings; nothing keeps an app from being heard.
    const DENIED: [&str; 2] = ["0x80070005", "-2147024891"];
    // AUDCLNT_E_DEVICE_IN_USE: a program has it for itself alone.
    const IN_USE: [&str; 2] = ["0x8889000A", "-2004287478"];
    let has = |codes: [&str; 2]| codes.iter().any(|c| said.contains(c));
    if has(DENIED) && missing == Trouble::NoMicrophone {
        Trouble::Refused
    } else if has(IN_USE) {
        Trouble::Busy
    } else {
        missing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers are those of Windows' own headers.
    #[test]
    fn windows_reasons_are_told_by_their_number() {
        for (code, t) in [(0x8007_0005_u32, Trouble::Refused), (0x8889_000A, Trouble::Busy), (0x8889_0010, Trouble::NoMicrophone)] {
            assert_eq!(by_code(&format!("Failed. (0x{code:08X})"), Trouble::NoMicrophone), t);
            assert_eq!(by_code(&format!("Failed. (os error {})", code.cast_signed()), Trouble::NoMicrophone), t);
        }
        assert_eq!(by_code("Failed. (0x80070005)", Trouble::NoSound), Trouble::NoSound);
    }
}
