// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! AAC-LC, as phones send it: the A comes out at its length, a seek goes to its place, and a frame
//! that is wrong says nothing without taking the next ones with it.

use crate::aac::decoder::Aac;
use crate::frames::Codec;
use crate::mp4::track;

use super::*;

const PHONES: [(&[u8], u16, u32, f64); 2] = [(PHONE, 1, 22_050, 0.125), (PHONE_STEREO, 2, 44_100, 0.0884)];
const MONO: Format = Format { channels: 1, rate: 22_050 };

/// A file's frame.
fn frame(bytes: &[u8], place: usize) -> &[u8] {
    let frame = track(bytes).unwrap().frames[place];
    &bytes[frame.at as usize..][..frame.len as usize]
}

/// Bits, given as numbers and how many bits each takes, the last byte filled with zeros.
fn bits(fields: &[(u32, usize)]) -> Vec<u8> {
    let all: Vec<u8> = fields.iter().flat_map(|&(n, count)| (0..count).rev().map(move |b| (n >> b & 1) as u8)).collect();
    all.chunks(8).map(|byte| byte.iter().enumerate().fold(0, |n, (at, bit)| n | bit << (7 - at))).collect()
}

/// One channel, silent.
const SILENT: [(u32, usize); 11] = [(0, 3), (0, 4), (100, 8), (0, 1), (0, 2), (0, 1), (0, 6), (0, 1), (0, 1), (0, 1), (0, 1)];

#[test]
fn an_a_from_a_phone_comes_out_for_one_second() {
    for (bytes, channels, rate, loud) in PHONES {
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
    for (bytes, ..) in PHONES {
        let mut reader = open(bytes).unwrap();
        let format = reader.format();
        let whole = all(&mut reader);
        for ms in [0, 1, 47, 300, 777, 999, 1_000] {
            reader.seek(ms);
            let there = &whole[format.samples(ms) as usize * usize::from(format.channels)..];
            let read = all(&mut reader);
            assert_eq!(read.len(), there.len(), "{ms}");
            assert!(read.iter().zip(there).all(|(a, b)| (a - b).abs() < 1e-4), "{ms}");
        }
    }
}

#[test]
fn damaged_frames_are_silent_and_the_others_are_heard() {
    for (bytes, _, rate, loud) in PHONES {
        // Four frames in the middle of the sound, nothing but ones.
        let mut bytes = bytes.to_vec();
        for frame in &track(&bytes).unwrap().frames[10..14] {
            bytes[frame.at as usize..][..frame.len as usize].fill(0xFF);
        }
        let mut reader = open(bytes).unwrap();
        let channels = usize::from(reader.format().channels);
        let read: Vec<f32> = all(&mut reader).into_iter().step_by(channels).collect();
        assert_eq!(read.len(), rate as usize, "time stays right");
        let heard = |from: usize, to: usize| &read[from * 1_024..to * 1_024];
        // The frames are counted from the one the encoder added.
        assert!(heard(9, 13).iter().all(|&s| s == 0.0));
        assert_an_a(heard(4, 8), rate, loud);
        assert_an_a(heard(15, 21), rate, loud);
    }
}

#[test]
fn a_frame_of_another_shape_is_wrong_and_the_next_one_is_right_again() {
    let mut out = Vec::new();
    let mut aac = Aac::new(MONO);
    assert!(aac.decode(frame(PHONE, 5), &mut out));
    // Two channels among one, then a layout of the frame's own with two.
    let layout =
        bits(&[(5, 3), (0, 4), (1, 2), (7, 4), (2, 4), (0, 4), (0, 4), (0, 2), (0, 3), (0, 4), (0, 3), (0, 5), (1, 5), (0, 1), (0, 8), (7, 3)]);
    for other in [frame(PHONE_STEREO, 5), &layout, b"", b"\0"] {
        assert!(!aac.decode(other, &mut out), "{other:x?}");
        assert!(aac.decode(frame(PHONE, 6), &mut out));
    }
    assert_eq!(out.len(), 5 * 1_024, "a wrong frame gives nothing");
}

#[test]
fn what_he_aac_hides_in_a_frame_is_left_alone() {
    let mut out = Vec::new();
    let mut aac = Aac::new(MONO);
    // The upper half of an HE-AAC sound, in the first frame's fill element: read, the frames would
    // give 2,048 samples.
    assert!(aac.decode(&bits(&[&SILENT[..], &[(6, 3), (8, 4), (0xD, 4), (0, 28), (0, 32), (7, 3)]].concat()), &mut out));
    assert!(aac.decode(&bits(&[&SILENT[..], &[(7, 3)]].concat()), &mut out));
    assert_eq!(out, [0.0; 2_048]);
}
