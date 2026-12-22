// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! WAV: what is written reads back, every way samples are written, and headers that lie.

use std::io::ErrorKind;

use super::*;

#[test]
fn a_voice_message_is_16_khz_mono_16_bits_and_reads_back() {
    let mono = tone(VOICE_RATE, 1_000);
    let bytes = voice(&mono);
    assert_eq!((bytes.len(), &bytes[..4], &bytes[8..16]), (32_044, &b"RIFF"[..], &b"WAVEfmt "[..]));
    assert_eq!(bytes[4..8], 32_036u32.to_le_bytes());
    assert_eq!(bytes[40..44], 32_000u32.to_le_bytes());
    let mut reader = open(bytes).unwrap();
    assert_eq!((reader.format(), reader.duration()), (Format { channels: 1, rate: VOICE_RATE }, 1_000));
    let read = all(&mut reader);
    assert_eq!(read.len(), mono.len());
    assert!(read.iter().zip(&mono).all(|(a, b)| (a - b).abs() < 1e-4));
    assert_an_a(&read, VOICE_RATE, 0.5);
}

#[test]
fn what_a_microphone_gives_is_written_clipped_and_never_past_two_hours() {
    let mut out = WavWriter::new(Cursor::new(Vec::new())).unwrap();
    out.write(&[f32::NAN, 9.0, -9.0, f32::INFINITY]).unwrap();
    let bytes = out.finish().unwrap().into_inner();
    assert_eq!(bytes[44..], [0, 0, 0xFF, 0x7F, 0x01, 0x80, 0, 0]);

    let mut out = WavWriter::new(Cursor::new(Vec::new())).unwrap();
    let minute = vec![0.0; VOICE_RATE as usize * 60];
    for _ in 0..120 {
        out.write(&minute).unwrap();
    }
    assert_eq!(out.duration(), MAX_MS);
    assert_eq!(out.write(&[0.0]).unwrap_err().kind(), ErrorKind::FileTooLarge);
}

#[test]
fn a_recording_cut_short_still_reads() {
    let mut file = Cursor::new(Vec::new());
    // The program stopped: the header was never filled in.
    WavWriter::new(&mut file).unwrap().write(&tone(VOICE_RATE, 500)).unwrap();
    let mut reader = open(file.into_inner()).unwrap();
    assert_eq!(reader.duration(), 500);
    assert_an_a(&all(&mut reader), VOICE_RATE, 0.5);
}

#[test]
fn every_way_a_sample_is_written() {
    let read = |code, bits, data: &[u8]| open(wav_file(code, 1, 8_000, bits, data)).map(|mut r| all(&mut r));
    assert_eq!(read(1, 8, &[0, 128, 192]).unwrap(), [-1.0, 0.0, 0.5]);
    assert_eq!(read(1, 16, &[0, 0x80, 0, 0x40]).unwrap(), [-1.0, 0.5]);
    assert_eq!(read(1, 24, &[0, 0, 0x80, 0, 0, 0x40]).unwrap(), [-1.0, 0.5]);
    assert_eq!(read(1, 32, &[0, 0, 0, 0x80, 0, 0, 0, 0x40]).unwrap(), [-1.0, 0.5]);
    assert_eq!(read(3, 32, &[(-0.5f32).to_le_bytes(), f32::NAN.to_le_bytes(), 7f32.to_le_bytes()].concat()).unwrap(), [-0.5, 0.0, 1.0]);
    assert_eq!(read(3, 64, &[0.5f64.to_le_bytes(), 1e300f64.to_le_bytes()].concat()).unwrap(), [0.5, 0.0]);
    // ADPCM, µ-law, numbers of 12 bits.
    for (code, bits) in [(2, 8), (7, 8), (1, 12), (3, 16)] {
        assert_eq!(read(code, bits, &[0; 8]), Err(Unreadable::NoDecoder), "{code} {bits}");
    }
}

#[test]
fn the_sub_format_says_what_an_extensible_file_holds() {
    let mut bytes = b"RIFF\0\0\0\0WAVEfmt \x28\0\0\0\xFE\xFF\x02\0\x80\xBB\0\0\0\xEE\x02\0\x04\0\x10\0\x16\0\x10\0\x03\0\0\0\x01\0".to_vec();
    bytes.extend([0; 14]);
    bytes.extend(b"data\x08\0\0\0\0\x40\0\xC0\0\x20\0\xE0");
    let mut reader = open(bytes).unwrap();
    assert_eq!(reader.format(), Format { channels: 2, rate: 48_000 });
    assert_eq!(all(&mut reader), [0.5, -0.5, 0.25, -0.25]);
}

#[test]
fn a_shape_past_the_caps_is_refused() {
    let shape = |channels, rate| refused(wav_file(1, channels, rate, 16, &[0; 64]));
    assert_eq!((shape(1, 8_000), shape(8, 96_000)), (None, None));
    for (channels, rate) in [(0, 8_000), (9, 8_000), (u16::MAX, 8_000), (1, 0), (1, 7_999), (1, 96_001), (1, u32::MAX)] {
        assert_eq!(shape(channels, rate), Some(Unreadable::OutOfBounds), "{channels} {rate}");
    }
}

#[test]
fn a_header_that_lies_is_read_for_what_is_there() {
    // A length past the end of the file, and one that isn't whole.
    let mut bytes = wav_file(1, 2, 8_000, 16, &[0; 10]);
    bytes[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(all(&mut open(bytes).unwrap()).len(), 4);
    // The samples before their shape, no samples, a shape cut short.
    let whole = wav_file(1, 1, 8_000, 16, &[0; 8]);
    let mut turned = whole[..12].to_vec();
    turned.extend(&whole[36..]);
    turned.extend(&whole[12..36]);
    for bytes in [&turned[..], &whole[..36], &whole[..30], &whole[..12]] {
        assert_eq!(refused(bytes), Some(Unreadable::Damaged));
    }
    // A sample's length that doesn't go with its bits.
    let mut bytes = whole.clone();
    bytes[32] = 1;
    assert_eq!(refused(bytes), Some(Unreadable::Damaged));
    // Nothing but empty chunks: walked through up to the cap, not to the end.
    let with_chunks = |count: usize| {
        let mut bytes = whole[..36].to_vec();
        bytes.extend(b"LIST\0\0\0\0".repeat(count));
        bytes.extend(&whole[36..]);
        refused(bytes)
    };
    assert_eq!((with_chunks(998), with_chunks(999)), (None, Some(Unreadable::Damaged)));
}

proptest! {
    #[test]
    fn any_voice_reads_back(mono in prop::collection::vec(-1.0f32..=1.0, 0..5_000)) {
        let read = all(&mut open(voice(&mono)).unwrap());
        prop_assert_eq!(read.len(), mono.len());
        prop_assert!(read.iter().zip(&mono).all(|(a, b)| (a - b).abs() < 1e-4));
    }
}
