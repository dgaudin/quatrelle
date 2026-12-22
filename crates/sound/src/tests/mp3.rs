// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! MP3: the A comes out at its length, a seek goes to its place, and files made to cost.

use super::*;

/// A frame of 8 kbit/s at 24 kHz, the smallest there is (24 bytes, 24 ms), silent.
const SMALLEST: [u8; 24] = [0xFF, 0xF3, 0x14, 0xC4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

#[test]
fn an_a_comes_out_for_one_second() {
    // As loud as another decoder gives them: the encoder takes 5% off.
    for (bytes, channels, rate, loud) in [(TONE_MP3, 1, 22_050, 0.119), (TONE_STEREO_MP3, 2, 44_100, 0.084)] {
        let mut reader = open(bytes).unwrap();
        assert_eq!((reader.format(), reader.duration()), (Format { channels, rate }, 1_000), "what the encoder added is taken off");
        let read = all(&mut reader);
        assert_eq!(read.len(), usize::from(channels) * rate as usize);
        for channel in 0..usize::from(channels) {
            let one: Vec<f32> = read.iter().skip(channel).step_by(channels.into()).copied().collect();
            assert_an_a(&one, rate, loud);
        }
    }
}

#[test]
fn a_seek_gives_what_is_heard_there() {
    for bytes in [TONE_MP3, TONE_STEREO_MP3] {
        let mut reader = open(bytes).unwrap();
        let format = reader.format();
        let whole = all(&mut reader);
        for ms in [0, 1, 26, 300, 777, 999, 1_000] {
            reader.seek(ms);
            let there = &whole[format.samples(ms) as usize * usize::from(format.channels)..];
            let read = all(&mut reader);
            assert_eq!(read.len(), there.len(), "{ms}");
            assert!(read.iter().zip(there).all(|(a, b)| (a - b).abs() < 1e-4), "{ms}");
        }
    }
}

#[test]
fn tags_and_junk_between_the_frames_are_passed_over() {
    let sound = TONE_MP3;
    // A cover before, another program's tag after, and a tag that says it has a footer.
    let mut bytes = b"ID3\x04\0\x10\0\0\x07\x68".to_vec();
    bytes.extend([0xFF; 1_010]);
    bytes.extend(sound);
    bytes.extend(b"TAG");
    bytes.extend([b' '; 125]);
    let reader = open(bytes).unwrap();
    assert_eq!(reader.duration(), 1_000);
    // A tag longer than its file.
    let mut bytes = b"ID3\x04\0\0\x7F\x7F\x7F\x7F".to_vec();
    bytes.extend(sound);
    assert_eq!(refused(bytes), Some(Unreadable::Damaged));
    // Another sound's frames, at another rate, stuck behind: this one's only.
    let other = &TONE_STEREO_MP3[36..];
    assert_eq!(open([sound, other].concat()).unwrap().duration(), 1_000);
}

#[test]
fn a_channel_that_comes_or_goes_on_the_way_is_made_to_fit() {
    // The same frames, half of them turned to stereo by their header: silent or not, never a crash,
    // and always the first frame's shape.
    let mut bytes = SMALLEST.repeat(80);
    for frame in bytes.chunks_mut(24).skip(40) {
        frame[3] = 0x04;
    }
    let mut reader = open(bytes).unwrap();
    assert_eq!((reader.format().channels, reader.duration()), (1, 80 * 24));
    assert_eq!(all(&mut reader).len(), 80 * 576);
}

#[test]
fn more_than_two_hours_of_frames_is_refused() {
    let two_hours = 300_000;
    let reader = open(SMALLEST.repeat(two_hours)).unwrap();
    assert_eq!(reader.duration(), MAX_MS);
    assert_eq!(refused(SMALLEST.repeat(two_hours + 1)), Some(Unreadable::OutOfBounds));
    // As many as the size allows.
    assert_eq!(refused(SMALLEST.repeat(MAX_BYTES / 24)), Some(Unreadable::OutOfBounds));
}
