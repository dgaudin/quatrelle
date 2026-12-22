// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Frames whose decoder says little: a run of them ends the sound, and time stays right around one.

use crate::frames::{Codec, Frame, Framed, MAX_BAD_FRAMES};

use super::*;

/// Gives its frame's one byte as a level, four samples of it; a frame of `b'!'` holds no sound.
struct Bytes;

impl Codec for Bytes {
    fn decode(&mut self, frame: &[u8], out: &mut Vec<f32>) -> bool {
        out.extend([f32::from(frame[0]) / 256.0; 4]);
        frame != b"!"
    }
    fn reset(&mut self) {}
}

fn framed(bytes: &[u8], lens: impl Fn(usize) -> u32) -> Reader {
    let format = Format { channels: 1, rate: 8_000 };
    let frames: Vec<Frame> = (0..bytes.len()).map(|n| Frame { at: n as u32, len: lens(n) }).collect();
    let total = frames.len() as u64 * 4;
    Reader::new(Box::new(Framed::new(bytes.into(), frames, Bytes, format, 4, 0)), format, total).unwrap()
}

#[test]
fn a_frame_without_sound_is_silent_and_takes_its_time() {
    assert_eq!(all(&mut framed(b"@!@", |_| 1)), [0.25, 0.25, 0.25, 0.25, 0.0, 0.0, 0.0, 0.0, 0.25, 0.25, 0.25, 0.25]);
}

#[test]
fn a_run_of_frames_that_say_nothing_ends_the_sound() {
    for (what, silent) in [("refused", &b"!"[..]), ("empty", b"@")] {
        let len = |bad: usize| {
            let bytes = [b"@", &silent.repeat(bad)[..], b"@@"].concat();
            let empty = silent == b"@";
            let sound = all(&mut framed(&bytes, |n| u32::from(!empty || n == 0 || n > bad)));
            sound.len() / 4
        };
        assert_eq!(len(MAX_BAD_FRAMES - 1), MAX_BAD_FRAMES + 2, "{what}: one frame more is heard");
        assert_eq!(len(MAX_BAD_FRAMES), MAX_BAD_FRAMES, "{what}: over");
    }
    // It may still be sought past them.
    let mut reader = framed(&[&b"!".repeat(2_000)[..], b"@@@@@@@@"].concat(), |_| 1);
    all(&mut reader);
    reader.seek(1_002);
    assert_eq!(reader.next().unwrap().samples[0], 0.25);
}

#[test]
fn a_frame_outside_the_file_is_empty() {
    let mut reader = framed(b"@@", |n| if n == 0 { u32::MAX } else { 1 });
    assert_eq!(all(&mut reader), [0.0, 0.0, 0.0, 0.0, 0.25, 0.25, 0.25, 0.25]);
}
