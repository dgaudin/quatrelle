// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A sound played, held, sought and lost.

use super::*;
use crate::media::sound::playing::{Play, opened};

/// A second of an A, in frames each decoded on its own.
const TONE: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../crates/sound/tests/data/tone.mp3"));

fn now(s: &Sound) -> Playing {
    s.playing().unwrap()
}

/// The speakers have taken all they do ahead: 200 ms.
fn full(fake: &Fake) {
    until("the speakers are full", || lock(&fake.now).waiting.len() == TAKEN * 2);
}

#[test]
fn a_sound_is_played_to_its_end() {
    let folder = Folder::new("play");
    let (fake, mut s) = computer(SLOW, &folder);
    s.play("a", sound(1_000), 0).unwrap();
    full(&fake);
    assert_eq!(now(&s), Playing { id: "a".into(), ms: 0, total: 1_000, paused: false, ended: false }, "given isn't heard");
    fake.pass(300);
    until("300 ms are heard", || now(&s).ms == 300);
    fake.pass(10_000);
    until("it is over", || now(&s).ended);
    assert_eq!((now(&s).ms, fake.played()), (1_000, 1_000));
    until("the speakers are closed", || !fake.is_open());
    assert!(lock(&fake.now).played.iter().any(|s| s.abs() > 0.4), "it was heard");

    // Played again, it starts over.
    fake.set(|n| n.time = 0);
    s.resume();
    assert_eq!(now(&s), Playing { id: "a".into(), ms: 0, total: 1_000, paused: false, ended: false });
    fake.pass(10_000);
    until("it is over again", || now(&s).ended);
    assert_eq!(fake.played(), 2_000);
    assert_eq!(s.take_trouble(), None);
}

/// Held, the speakers are closed and the sound is where it was heard, not where it was read.
#[test]
fn a_sound_is_held_and_goes_on() {
    let folder = Folder::new("pause");
    let (fake, mut s) = computer(SLOW, &folder);
    s.play("a", sound(1_000), 200).unwrap();
    full(&fake);
    fake.pass(300);
    until("300 ms are heard", || now(&s).ms == 500);
    s.pause();
    until("the speakers are closed", || !fake.is_open());
    assert_eq!((now(&s).ms, now(&s).paused), (500, true));
    s.seek(400);
    assert_eq!((now(&s).ms, now(&s).paused), (400, true));
    s.resume();
    fake.pass(10_000);
    until("it is over", || now(&s).ended);
    assert_eq!(fake.played(), 300 + 600);
}

#[test]
fn a_sound_is_sought_while_it_plays() {
    let folder = Folder::new("seek");
    let (fake, mut s) = computer(SLOW, &folder);
    s.play("a", sound(2_000), 0).unwrap();
    full(&fake);
    s.seek(1_500);
    until("what was waiting is forgotten", || lock(&fake.now).forgotten == TAKEN);
    full(&fake);
    assert_eq!(now(&s).ms, 1_500);
    fake.pass(10_000);
    until("it is over", || now(&s).ended);
    assert_eq!(fake.played(), 500);
    // Past its end is its end; and from an end, it is played from there.
    s.seek(1_900);
    until("it is over again", || now(&s).ended);
    assert_eq!(fake.played(), 600);
    assert_eq!(fake.spoke.load(Ordering::SeqCst), 2);
}

#[test]
fn a_sound_is_played_faster() {
    let folder = Folder::new("speed");
    let (fake, mut s) = computer(SLOW, &folder);
    s.speed(200);
    s.speed(1_000);
    s.play("a", sound(2_000), 0).unwrap();
    full(&fake);
    fake.pass(100);
    until("100 ms are 200 of the sound", || now(&s).ms == 200);
    // Changed on the way, it goes on from what is heard.
    s.speed(100);
    until("what was waiting is forgotten", || lock(&fake.now).forgotten > 0);
    fake.pass(10_000);
    until("it is over", || now(&s).ended);
    assert_eq!((now(&s).ms, fake.played()), (2_000, 1_900));
}

#[test]
fn another_sound_takes_its_place() {
    let folder = Folder::new("another");
    let (fake, mut s) = computer(SLOW, &folder);
    s.play("a", sound(1_000), 0).unwrap();
    full(&fake);
    s.play("b", sound(400), 0).unwrap();
    assert_eq!(now(&s).id, "b");
    until("only one is played", || fake.spoke.load(Ordering::SeqCst) == 2 && fake.open.load(Ordering::SeqCst) == 1);
    s.record().unwrap();
    assert!(now(&s).paused, "a sound is held while recording");
    until("the recording starts", || s.recording().is_some());
}

#[test]
fn what_isnt_a_sound_is_said() {
    let folder = Folder::new("junk");
    let (fake, mut s) = computer(SLOW, &folder);
    for junk in [&b""[..], b"<html>not a sound</html>", b"RIFF\x04\x00\x00\x00WAVE"] {
        s.play("a", junk.into(), 0).unwrap();
        until("it is said", || s.take_trouble() == Some(Trouble::Unreadable));
        assert!(now(&s).paused);
    }
    let huge = vec![0; quatrelle_sound::MAX_BYTES + 1];
    assert_eq!(s.play("a", huge.into(), 0), Err(Trouble::Unreadable));
    assert_eq!(fake.spoke.load(Ordering::SeqCst), 0, "the speakers weren't opened");
}

#[test]
fn speakers_that_never_open_are_given_up() {
    let folder = Folder::new("mute");
    let (fake, mut s) = computer(Limits { open: AT_ONCE, ..SLOW }, &folder);
    fake.set(|n| n.stuck = true);
    s.play("a", sound(500), 100).unwrap();
    until("their thread is stuck", || fake.asked.load(Ordering::SeqCst) == 1);
    until("they are given up", || s.take_trouble() == Some(Trouble::NoSound));
    assert_eq!((now(&s).ms, now(&s).paused), (100, true));
    fake.pass(10_000);
    fake.set(|n| n.stuck = false);
    until("they open after all, and are closed", || fake.spoke.load(Ordering::SeqCst) == 1 && !fake.is_open());
    assert_eq!(fake.played(), 0, "nothing is heard late");
}

/// Headphones unplugged: the sound is held where it was, and goes on when asked.
#[test]
fn speakers_lost_hold_the_sound() {
    let folder = Folder::new("lost");
    let (fake, mut s) = computer(SLOW, &folder);
    s.play("a", sound(1_000), 0).unwrap();
    full(&fake);
    fake.pass(250);
    until("250 ms are heard", || now(&s).ms == 250);
    fake.set(|n| n.gone = true);
    until("it is said", || s.take_trouble() == Some(Trouble::Lost));
    assert_eq!((now(&s).ms, now(&s).paused), (250, true));
    fake.set(|n| n.gone = false);
    s.resume();
    fake.pass(10_000);
    until("it is over", || now(&s).ended);
    assert_eq!(fake.played(), 1_000);
}

/// Speakers that take sound and never play it are gone too.
#[test]
fn speakers_that_stand_still_are_lost() {
    let folder = Folder::new("still");
    let (fake, mut s) = computer(Limits { still: AT_ONCE, ..SLOW }, &folder);
    s.play("a", sound(1_000), 0).unwrap();
    full(&fake);
    fake.pass(100);
    until("it is said", || s.take_trouble() == Some(Trouble::Lost));
    assert!(now(&s).paused);
    until("the speakers are closed", || !fake.is_open());
}

#[test]
fn the_speakers_are_closed_with_the_window() {
    let folder = Folder::new("silent");
    let (fake, mut s) = computer(SLOW, &folder);
    s.play("a", sound(1_000), 0).unwrap();
    until("it plays", || fake.is_open());
    drop(s);
    until("the speakers are closed", || !fake.is_open());
}

/// What a sound's thread decodes stops with it, in the middle of a piece: held, or given to
/// another thread, it has nothing more to give.
#[test]
fn a_sound_held_is_no_longer_decoded() {
    let play = Play::new("a", TONE.into(), 0, 100);
    let mine = lock(&play.0).run;
    let mut reader = opened(&play.0, mine).unwrap();
    assert!(reader.next().is_some() && reader.next().is_some());
    lock(&play.0).run += 1;
    assert_eq!(reader.next(), None);
    reader.seek(0);
    assert_eq!(reader.next(), None, "nor from its start");
    assert!(opened(&play.0, mine + 1).unwrap().next().is_some(), "the next thread has it");
}
