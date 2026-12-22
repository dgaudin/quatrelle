// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Frames whose decoder says little: a run of them ends the sound, and time stays right around one.

use std::sync::atomic::{AtomicUsize, Ordering};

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

/// Counts the frames it decodes, each its byte as a level, four samples of it.
struct Counts(Arc<AtomicUsize>);

impl Codec for Counts {
    fn decode(&mut self, frame: &[u8], out: &mut Vec<f32>) -> bool {
        self.0.fetch_add(1, Ordering::SeqCst);
        Bytes.decode(frame, out)
    }
    fn reset(&mut self) {}
}

/// A sound of `count` frames whose file says it starts after `skipped` of them, and how many frames
/// were decoded so far.
fn starting_late(count: usize, skipped: u64) -> (Reader, Arc<AtomicUsize>) {
    let format = Format { channels: 1, rate: 8_000 };
    let bytes: Vec<u8> = (0..count).map(|n| if n % 2 == 0 { b'@' } else { 128 }).collect();
    let frames = (0..count).map(|n| Frame { at: n as u32, len: 1 }).collect();
    let decoded = Arc::new(AtomicUsize::new(0));
    let source = Framed::new(bytes.into(), frames, Counts(decoded.clone()), format, 4, skipped * 4);
    (Reader::new(Box::new(source), format, (count as u64 - skipped) * 4).unwrap(), decoded)
}

/// A file may say its sound starts anywhere, near its end for one: what comes before isn't decoded
/// to be thrown away, but for the few frames the first one heard takes from.
#[test]
fn what_comes_before_the_start_is_not_decoded() {
    for skipped in [1, 2, 3, 100, 199_998] {
        let (mut reader, decoded) = starting_late(200_000, skipped);
        // One sample is enough for the first frame heard to be decoded.
        let first = reader.next().unwrap().samples[0];
        assert_eq!(first, if skipped % 2 == 0 { 0.25 } else { 0.5 }, "{skipped}: the place is right");
        let block = (BLOCK_MS * 8 / 4) as usize + 1;
        assert!(decoded.load(Ordering::SeqCst) <= 64 + block, "{skipped}: {} frames decoded", decoded.load(Ordering::SeqCst));
    }
}

/// A sound nobody wants any more stops at the frame it is at, not at the end of its piece.
#[test]
fn a_sound_stopped_decodes_no_more() {
    let (mut reader, decoded) = starting_late(10_000, 2_000);
    let seen = decoded.clone();
    reader.stop_when(move || seen.load(Ordering::SeqCst) >= 3);
    // Three frames are thrown away or heard, and no fourth is decoded.
    assert!(reader.next().is_none_or(|b| b.samples.len() <= 12));
    assert_eq!((decoded.load(Ordering::SeqCst), reader.next()), (3, None));
    reader.seek(100);
    assert_eq!((decoded.load(Ordering::SeqCst), reader.next()), (3, None), "nor from another place");
}

#[test]
fn a_frame_outside_the_file_is_empty() {
    let mut reader = framed(b"@@", |n| if n == 0 { u32::MAX } else { 1 });
    assert_eq!(all(&mut reader), [0.0, 0.0, 0.0, 0.0, 0.25, 0.25, 0.25, 0.25]);
}
