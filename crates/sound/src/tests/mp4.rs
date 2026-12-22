// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! MP4: a phone's file read down to its frames, its AAC told from the others, and tables made to
//! cost.

use crate::aac;
use crate::frames::Frame;
use crate::mp4::{MAX_ENTRIES, Track, track};

use super::*;

/// AAC-LC, 22,050 Hz, one channel.
const LC: [u8; 2] = [0x13, 0x88];

fn boxed(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let body = parts.concat();
    [&(body.len() as u32 + 8).to_be_bytes()[..], kind, &body].concat()
}

/// A table: its fixed numbers and its entries', four bytes each.
fn table(kind: &[u8; 4], numbers: &[u32]) -> Vec<u8> {
    let body: Vec<u8> = numbers.iter().flat_map(|n| n.to_be_bytes()).collect();
    boxed(kind, &[&[0; 4], &body])
}

/// A file made by hand: three frames of 10 bytes in two chunks, unless a part is changed.
struct Made {
    handler: [u8; 4],
    /// An edit list, its version and flags first.
    edit: Vec<u32>,
    scale: u32,
    config: Vec<u8>,
    stream: u8,
    stts: Vec<u32>,
    stsc: Vec<u32>,
    stsz: Vec<u32>,
    stco: Vec<u32>,
}

impl Default for Made {
    fn default() -> Self {
        let (stts, stsc) = (vec![1, 3, 1_024], vec![2, 1, 2, 1, 2, 1, 1]);
        Self {
            handler: *b"soun",
            edit: Vec::new(),
            scale: 22_050,
            config: LC.to_vec(),
            stream: 0x40,
            stts,
            stsc,
            stsz: vec![0, 3, 10, 10, 10],
            stco: vec![2, 16, 40],
        }
    }
}

impl Made {
    fn trak(&self) -> Vec<u8> {
        let len = self.config.len() as u8;
        let esds = [&[0, 0, 0, 0, 3, 22 + len, 0, 1, 0, 4, 15 + len, self.stream][..], &[0; 12], &[5, len], &self.config].concat();
        let stsd = boxed(b"stsd", &[&[0, 0, 0, 0, 0, 0, 0, 1], &boxed(b"mp4a", &[&[0; 28], &boxed(b"esds", &[&esds])])]);
        let tables = [stsd, table(b"stts", &self.stts), table(b"stsc", &self.stsc), table(b"stsz", &self.stsz), table(b"stco", &self.stco)].concat();
        let mdhd = table(b"mdhd", &[0, 0, self.scale, 0, 0]);
        let mdia = boxed(b"mdia", &[&mdhd, &boxed(b"hdlr", &[&[0; 8], &self.handler, &[0; 12]]), &boxed(b"minf", &[&boxed(b"stbl", &[&tables])])]);
        let edit: Vec<u8> = self.edit.iter().flat_map(|n| n.to_be_bytes()).collect();
        let edts = if edit.is_empty() { edit } else { boxed(b"edts", &[&boxed(b"elst", &[&edit])]) };
        boxed(b"trak", &[&boxed(b"tkhd", &[&[0; 84]]), &edts, &mdia])
    }

    fn file(&self) -> Vec<u8> {
        // A film counted in thousandths of a second.
        file(&[&boxed(b"moov", &[&table(b"mvhd", &[0, 0, 1_000, 0]), &self.trak()])])
    }
}

/// `ftyp`, then 76 bytes of sound, then the rest.
fn file(rest: &[&[u8]]) -> Vec<u8> {
    [&boxed(b"ftyp", &[])[..], &boxed(b"mdat", &[&[7; 68]]), &rest.concat()].concat()
}

fn frames(made: &Made) -> Result<Vec<(u32, u32)>, Unreadable> {
    track(&made.file()).map(|t| t.frames.iter().map(|f| (f.at, f.len)).collect())
}

#[test]
fn a_phones_file_is_read_down_to_its_frames() {
    let Track { config, frames, scale, start, len } = track(PHONE).unwrap();
    assert_eq!(aac::lc(&config), Ok(Format { channels: 1, rate: 22_050 }));
    // One second is 21.5 frames of 1,024 samples, after the one the encoder starts with.
    assert_eq!((frames.len(), scale, start, len), (23, 22_050, 1_024, 22_050));
    // They follow one another from the start of the sound's box.
    assert_eq!(frames[0].at, 44);
    assert!(frames.windows(2).all(|w| w[0].at + w[0].len == w[1].at && w[1].len > 0));
}

#[test]
fn without_the_decoder_a_phones_file_is_said_to_have_none() {
    let expected = if cfg!(feature = "aac") { None } else { Some(Unreadable::NoDecoder) };
    assert_eq!((refused(PHONE), refused(PHONE_STEREO)), (expected, expected));
}

#[test]
fn the_part_to_play_is_the_files_when_it_is_one_piece() {
    let part = |edit: &[u32]| track(&Made { edit: edit.to_vec(), ..Made::default() }.file()).map(|t| (t.start, t.len)).unwrap();
    // All three frames; without the first; 50 ms after it.
    assert_eq!(part(&[]), (0, 3_072));
    assert_eq!(part(&[0, 1, 0, 1_024, 1 << 16]), (1_024, 2_048));
    assert_eq!(part(&[0, 1, 50, 1_024, 1 << 16]), (1_024, 1_102));
    assert_eq!(part(&[1 << 24, 1, 0, 50, 0, 1_024, 1 << 16]), (1_024, 1_102));
    // Longer than there is, and from past the end.
    assert_eq!(part(&[0, 1, u32::MAX, 0, 1 << 16]), (0, 3_072));
    assert_eq!(part(&[1 << 24, 1, u32::MAX, u32::MAX, i32::MAX as u32, u32::MAX, 1 << 16]), (i64::MAX as u64, 0));
    // An empty edit, two of them, one cut short: left aside.
    for edit in [&[0, 1, 50, u32::MAX, 1 << 16][..], &[0, 2, 50, 0, 1 << 16, 50, 2_048, 1 << 16], &[0, 1, 50], &[0], &[1 << 24, 1, 0, 50]] {
        assert_eq!(part(edit), (0, 3_072), "{edit:?}");
    }
}

#[test]
fn chunks_give_each_frame_its_place() {
    let made = Made::default();
    assert_eq!(frames(&made).unwrap(), [(16, 10), (26, 10), (40, 10)]);
    assert_eq!(
        track(&made.file()).unwrap(),
        Track {
            config: LC.to_vec(),
            frames: vec![Frame { at: 16, len: 10 }, Frame { at: 26, len: 10 }, Frame { at: 40, len: 10 }],
            scale: 22_050,
            start: 0,
            len: 3_072
        }
    );
    // One length for all, and places written on eight bytes.
    assert_eq!(frames(&Made { stsz: vec![5, 3], ..Made::default() }).unwrap(), [(16, 5), (21, 5), (40, 5)]);
    let wide = made.trak();
    let stco = table(b"stco", &made.stco);
    let at = wide.windows(4).position(|w| w == b"stco").unwrap() - 4;
    // Shorter by one chunk, so the boxes around keep their lengths.
    let co64 = [table(b"co64", &[1, 0, 16]), Vec::new()].concat();
    assert_eq!(co64.len(), stco.len());
    let wide = [&wide[..at], &co64, &wide[at + stco.len()..]].concat();
    let read = track(&file(&[&boxed(b"moov", &[&wide])])).unwrap();
    assert_eq!(read.frames, [Frame { at: 16, len: 10 }, Frame { at: 26, len: 10 }]);
}

#[test]
fn the_first_sound_track_is_taken_and_a_film_without_one_is_refused() {
    let film = Made { handler: *b"vide", ..Made::default() }.trak();
    let sound = Made::default().trak();
    assert_eq!(track(&file(&[&boxed(b"moov", &[&film, &sound])])).unwrap().frames.len(), 3);
    assert_eq!(track(&file(&[&boxed(b"moov", &[&film])])).err(), Some(Unreadable::NoDecoder));
    // Another codec in the same clothes (MP3, MPEG-2 AAC).
    for stream in [0x6B, 0x67] {
        assert_eq!(frames(&Made { stream, ..Made::default() }), Err(Unreadable::NoDecoder));
    }
}

#[test]
fn only_low_complexity_aac_within_the_caps_is_known() {
    assert_eq!(aac::lc(&LC), Ok(Format { channels: 1, rate: 22_050 }));
    // 44,100 Hz, 7.1; a rate written in full (16,000 Hz).
    assert_eq!(aac::lc(&[0x12, 0x38]), Ok(Format { channels: 8, rate: 44_100 }));
    assert_eq!(aac::lc(&[0x17, 0x80, 0x1F, 0x40, 0x08]), Ok(Format { channels: 1, rate: 16_000 }));
    for (what, config) in [
        ("the main profile", &[0x0B, 0x88][..]),
        ("HE-AAC", &[0x2B, 0x8A, 0x08, 0x00]),
        ("HE-AAC, said behind", &[0x13, 0x88, 0x56, 0xE5, 0xA5, 0x48, 0x80]),
        ("a layout of its own", &[0x13, 0x80, 0, 0]),
        ("frames of 960 samples", &[0x13, 0x8C]),
        ("another kind", &[0xF8, 0, 0, 0]),
    ] {
        assert_eq!(aac::lc(config), Err(Unreadable::NoDecoder), "{what}");
    }
    // 7,350 Hz by its place, 192 kHz and 0 Hz in full.
    for config in [&[0x16, 0x08][..], &[0x17, 0x81, 0x77, 0x00, 0x08], &[0x17, 0x80, 0x00, 0x00, 0x08]] {
        assert_eq!(aac::lc(config), Err(Unreadable::OutOfBounds), "{config:x?}");
    }
    assert_eq!((aac::lc(&[]), aac::lc(&[0x13])), (Err(Unreadable::Damaged), Err(Unreadable::Damaged)));
}

#[test]
fn a_track_past_two_hours_or_without_a_frame_is_refused() {
    // Frames of one byte at 8 kHz, 128 ms each.
    let hours = |count| {
        let made = Made {
            config: vec![0x15, 0x88],
            scale: 8_000,
            stts: vec![1, count, 1_024],
            stsz: vec![1, count],
            stsc: vec![1, 1, count, 1],
            stco: vec![1, 16],
            ..Made::default()
        };
        let mut file = made.file();
        file.resize(60_000, 0);
        refused(file)
    };
    let two_hours = if cfg!(feature = "aac") { [None, Some(Unreadable::OutOfBounds)] } else { [Some(Unreadable::NoDecoder); 2] };
    assert_eq!([hours(56_250), hours(56_251)], two_hours);
    // No chunk, no time, no scale, all of it cut away; numbers as large as they come.
    for made in [
        Made { stco: vec![0], ..Made::default() },
        Made { stts: vec![0], ..Made::default() },
        Made { scale: 0, ..Made::default() },
        Made { edit: vec![0, 1, 0, 4_000, 1 << 16], ..Made::default() },
        Made {
            scale: 1,
            edit: vec![1 << 24, 1, u32::MAX, u32::MAX, i32::MAX as u32, u32::MAX, 0],
            stts: vec![2, u32::MAX, u32::MAX, u32::MAX, u32::MAX],
            ..Made::default()
        },
    ] {
        assert_eq!(refused(made.file()), Some(Unreadable::Damaged));
    }
}

#[test]
fn a_table_past_its_cap_is_refused() {
    let most = MAX_ENTRIES as u32;
    // The count alone is a lie that costs nothing.
    for made in [
        Made { stts: vec![most + 1], ..Made::default() },
        Made { stsc: vec![most + 1], ..Made::default() },
        Made { stsz: vec![0, most + 1], ..Made::default() },
        Made { stsz: vec![1, u32::MAX], ..Made::default() },
        Made { stco: vec![most + 1], ..Made::default() },
    ] {
        assert_eq!(frames(&made), Err(Unreadable::OutOfBounds));
    }
    // As many frames as there may be, of nothing, in one chunk.
    let made = Made { stsz: vec![0, most], stsc: vec![1, 1, u32::MAX, 1], ..Made::default() };
    assert_eq!(frames(&made).unwrap(), []);
    let mut stsz = vec![0, most];
    stsz.resize(2 + MAX_ENTRIES, 0);
    let made = Made { stsz, stsc: vec![1, 1, u32::MAX, 1], ..Made::default() };
    assert_eq!(frames(&made).unwrap().len(), MAX_ENTRIES);
}

/// Tables as many as are read, every frame the same bytes: the file would cost hours of decoding
/// for a few kilobytes sent. Frames follow one another, so together they are no longer than it.
#[test]
fn frames_that_share_their_bytes_are_refused() {
    let shared = |count: u32| {
        let mut stco = vec![count];
        stco.resize(1 + count as usize, 16);
        let edit = vec![0, 1, 0, (count - 1) * 1_024, 1 << 16];
        Made { stts: vec![1, count, 1_024], stsc: vec![1, 1, 1, 1], stsz: vec![60, count], stco, edit, ..Made::default() }
    };
    assert_eq!(frames(&shared(2)).unwrap(), [(16, 60), (16, 60)], "too few to weigh anything");
    for count in [1_000, MAX_ENTRIES as u32] {
        assert_eq!(refused(shared(count).file()), Some(Unreadable::OutOfBounds), "{count}");
    }
    // As long as the file, no more: what a file full of sound comes close to.
    let made = Made { stts: vec![1, 2, 1_024], stsc: vec![1, 1, 1, 1], stco: vec![2, 0, 0], ..Made::default() };
    let len = Made { stsz: vec![1, 2], ..made }.file().len() as u32;
    let of = |one: u32| Made { stts: vec![1, 2, 1_024], stsc: vec![1, 1, 1, 1], stco: vec![2, 0, 0], stsz: vec![one, 2], ..Made::default() };
    assert_eq!((frames(&of(len / 2)).is_ok(), frames(&of(len / 2 + 1))), (true, Err(Unreadable::OutOfBounds)));
}

#[test]
fn a_frame_outside_the_file_ends_the_list_and_one_too_long_is_empty() {
    let end = Made::default().file().len() as u32;
    assert_eq!(frames(&Made { stco: vec![2, 16, end - 5], ..Made::default() }).unwrap(), [(16, 10), (26, 10)]);
    assert_eq!(frames(&Made { stsz: vec![0, 3, 10, u32::MAX, 10], ..Made::default() }).unwrap(), [(16, 10)]);
    // 6,144 bytes are what eight channels take.
    let mut file = Made { stsz: vec![0, 3, 6_144, 6_145, 10], ..Made::default() }.file();
    file.resize(20_000, 0);
    let lens: Vec<u32> = track(&file).unwrap().frames.iter().map(|f| f.len).collect();
    assert_eq!(lens, [6_144, 0, 10]);
}

#[test]
fn boxes_that_lie_are_refused_or_cut() {
    // More boxes than are looked at, before the one that counts.
    let moov = boxed(b"moov", &[&Made::default().trak()]);
    let behind = |count: usize| track(&file(&[&boxed(b"free", &[]).repeat(count), &moov])).err();
    assert_eq!((behind(4_000), behind(4_096)), (None, Some(Unreadable::OutOfBounds)));
    // Boxes inside boxes without end: only the ones on the way to a track are opened.
    let mut nested = Vec::new();
    for _ in 0..2_000 {
        nested = boxed(b"moov", &[&nested]);
    }
    assert_eq!(track(&file(&[&nested])).err(), Some(Unreadable::NoDecoder));
    // A length shorter than the box's own header, the same on eight bytes, and one past the end.
    for lie in [&b"\0\0\0\x07moov"[..], b"\0\0\0\x01moov\0\0\0\0\0\0\0\x0F", b"\0\0\0\x01moov", b""] {
        assert_eq!(track(&file(&[lie])).err(), Some(Unreadable::Damaged), "{lie:?}");
    }
    let mut long = moov.clone();
    long[..4].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(track(&file(&[&long])).unwrap().frames.len(), 3);
    // A configuration no decoder should be handed.
    assert_eq!(track(&Made { config: vec![0x13; 65], ..Made::default() }.file()).err(), Some(Unreadable::OutOfBounds));
    // Every place it can be cut at.
    for end in 0..PHONE.len() {
        let _ = open(&PHONE[..end]);
    }
}
