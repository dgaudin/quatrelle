// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The microphone recorded to a file, and closed whatever happens.

use super::*;
use crate::media::sound::recording::{Take, clear_old};

/// Whether the file reads as a sound, and how long it is, in milliseconds.
fn length(path: &Path) -> u64 {
    quatrelle_sound::open(std::fs::read(path).unwrap()).unwrap().duration()
}

/// The recording has what was said so far.
fn recorded(s: &Sound, ms: u64) {
    until("what was said is recorded", || s.recording().is_some_and(|r| r.ms >= ms));
}

#[test]
fn a_recording_is_written_as_it_goes() {
    let folder = Folder::new("written");
    let (fake, mut s) = computer(SLOW, &folder);
    fake.set(|n| n.stuck = true);
    s.record().unwrap();
    assert_eq!(s.recording(), None, "it isn't one before the microphone is open");
    fake.set(|n| n.stuck = false);
    until("the recording starts", || s.recording().is_some());
    fake.hear(700);
    // The last thousandths are still between the two rates.
    recorded(&s, 690);
    assert!(s.recording().is_some_and(|r| r.level > 0.5 && r.level <= 1.0));

    // Read while it goes on, as it would be found after a crash.
    let files = folder.files();
    assert_eq!(files.len(), 1);
    assert!(length(&files[0]) >= 690);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&files[0]).unwrap().permissions().mode() & 0o777, 0o600, "the user's voice is the user's alone");
    }

    let path = s.stop().unwrap();
    assert_eq!((s.recording(), &path), (None, &files[0]));
    assert_eq!(length(&path), 700);
    let whole = quatrelle_sound::open(std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(whole.format(), Format { channels: 1, rate: 16_000 });
    until("the microphone is closed", || !fake.is_open());
    assert_eq!(s.take_trouble(), None);
    assert_eq!(s.stop(), Err(Trouble::Lost), "there is none any more");
}

#[test]
fn a_recording_let_go_leaves_nothing() {
    let folder = Folder::new("discarded");
    let (fake, mut s) = computer(SLOW, &folder);
    s.record().unwrap();
    fake.hear(100);
    recorded(&s, 50);
    s.discard();
    assert_eq!((s.recording(), folder.files().len()), (None, 0));
    until("the microphone is closed", || !fake.is_open());
    assert_eq!(s.take_trouble(), None);
}

/// Dropped with the window, the microphone is closed; what was said is whole.
#[test]
fn the_microphone_is_closed_with_the_window() {
    let folder = Folder::new("dropped");
    let (fake, mut s) = computer(SLOW, &folder);
    s.record().unwrap();
    fake.hear(300);
    recorded(&s, 250);
    drop(s);
    until("the microphone is closed", || !fake.is_open());
    assert_eq!(length(&folder.files()[0]), 300);
}

#[test]
fn a_microphone_unplugged_leaves_what_was_said() {
    let folder = Folder::new("unplugged");
    let (fake, mut s) = computer(SLOW, &folder);
    s.record().unwrap();
    fake.hear(400);
    recorded(&s, 350);
    fake.set(|n| n.gone = true);
    until("the recording is over", || s.recording().is_none());
    assert_eq!((s.take_trouble(), s.take_trouble()), (Some(Trouble::Lost), None), "said once");
    assert_eq!(length(&s.stop().unwrap()), 400);
    assert!(!fake.is_open());
}

/// Clocks a test moves: how far each one went, the one that only goes on and the system's.
type Moved = Arc<Mutex<(Duration, Duration)>>;

fn moved(s: &mut Sound) -> Moved {
    let by = Moved::default();
    let (theirs, start) = (by.clone(), (Instant::now(), std::time::SystemTime::now()));
    s.bench.clock = Arc::new(move || {
        let by = *lock(&theirs);
        (start.0 + by.0, start.1 + by.1)
    });
    by
}

/// The computer slept (its lid closed, or by itself): nothing it hears once awake is recorded, for
/// it may wake locked, or for someone else. What was said before is kept, with why. The system's
/// clock alone goes on meanwhile on Linux, both do on Windows.
#[test]
fn a_computer_that_slept_closes_the_microphone() {
    let night = Duration::from_secs(8 * 3600);
    for (name, both) in [("slept", false), ("slept-both", true)] {
        let folder = Folder::new(name);
        let (fake, mut s) = computer(Limits { asleep: Duration::from_secs(5), ..SLOW }, &folder);
        let clocks = moved(&mut s);
        s.record().unwrap();
        fake.hear(400);
        recorded(&s, 350);
        // A busy computer isn't one that slept, nor is a clock set back.
        lock(&clocks).0 += Duration::from_secs(4);
        fake.hear(100);
        recorded(&s, 450);
        *lock(&clocks) = (if both { night } else { Duration::from_secs(4) }, night);
        fake.hear(5_000);
        until("the recording is over", || s.recording().is_none());
        until("the microphone is closed", || !fake.is_open());
        assert_eq!((s.take_trouble(), s.take_trouble()), (Some(Trouble::Slept), None), "said once");
        assert_eq!(length(&s.stop().unwrap()), 500, "nothing of after");
    }
}

/// Asleep while the microphone was being opened: it isn't.
#[test]
fn a_computer_that_slept_opens_no_microphone() {
    let folder = Folder::new("slept-opening");
    let (fake, mut s) = computer(Limits { asleep: Duration::from_secs(5), ..SLOW }, &folder);
    let clocks = moved(&mut s);
    fake.set(|n| n.stuck = true);
    s.record().unwrap();
    until("its thread waits", || fake.asked.load(Ordering::SeqCst) == 1);
    lock(&clocks).1 += Duration::from_secs(3_600);
    fake.set(|n| n.stuck = false);
    until("it is said", || s.take_trouble() == Some(Trouble::Slept));
    assert_eq!((fake.listened.load(Ordering::SeqCst), s.stop(), folder.files().len()), (0, Err(Trouble::Slept), 0));
}

/// A clock put right by the user, or the network, takes nothing away.
#[test]
fn a_clock_set_back_leaves_the_microphone_open() {
    let folder = Folder::new("set-back");
    let (fake, mut s) = computer(Limits { asleep: Duration::from_secs(5), ..SLOW }, &folder);
    let clocks = moved(&mut s);
    lock(&clocks).1 = Duration::from_secs(7_200);
    s.record().unwrap();
    fake.hear(200);
    recorded(&s, 150);
    lock(&clocks).1 = Duration::ZERO;
    fake.hear(200);
    recorded(&s, 350);
    assert_eq!((s.take_trouble(), length(&s.stop().unwrap())), (None, 400));
}

/// A microphone that gives nothing at all any more, not even silence, is one that is gone.
#[test]
fn a_microphone_gone_quiet_is_lost() {
    let folder = Folder::new("quiet");
    let (fake, mut s) = computer(Limits { still: AT_ONCE, ..SLOW }, &folder);
    s.record().unwrap();
    until("the recording starts", || s.recording().is_some());
    fake.hear(200);
    until("it is held to be gone", || s.take_trouble() == Some(Trouble::Lost));
    until("the microphone is closed", || !fake.is_open());
    assert_eq!(length(&s.stop().unwrap()), 200);
}

/// One that opens and never gives anything is given up as well.
#[test]
fn a_microphone_that_gives_nothing_is_lost() {
    let folder = Folder::new("nothing");
    let (fake, mut s) = computer(Limits { open: AT_ONCE, ..SLOW }, &folder);
    s.record().unwrap();
    until("the recording is over", || !s.recording.as_ref().is_some_and(Take::going));
    assert_eq!(fake.listened.load(Ordering::SeqCst), 1);
    assert_eq!((s.stop(), s.take_trouble()), (Err(Trouble::Lost), None));
    assert_eq!(folder.files().len(), 0, "nothing was recorded");
}

#[test]
fn a_recording_stops_at_its_longest() {
    let folder = Folder::new("longest");
    let (fake, mut s) = computer(Limits { longest: 500, ..SLOW }, &folder);
    s.record().unwrap();
    until("the recording starts", || s.recording().is_some());
    fake.hear(2_000);
    until("the recording is over", || s.recording().is_none());
    until("the microphone is closed", || !fake.is_open());
    assert_eq!(s.take_trouble(), None, "nothing went wrong");
    assert_eq!(length(&s.stop().unwrap()), 500);
}

/// A sound server that never answers: said after a while, without the window waiting. One that
/// answers in the end finds nobody: the microphone isn't opened at all.
#[test]
fn a_microphone_that_never_opens_is_given_up() {
    let folder = Folder::new("never");
    let (fake, mut s) = computer(Limits { open: AT_ONCE, ..SLOW }, &folder);
    fake.set(|n| n.stuck = true);
    s.record().unwrap();
    until("its thread is stuck", || fake.asked.load(Ordering::SeqCst) == 1);
    until("it is given up", || s.take_trouble() == Some(Trouble::NoSound));
    assert_eq!(s.recording(), None);
    assert_eq!(s.stop(), Err(Trouble::NoSound));
    fake.set(|n| {
        n.stuck = false;
        n.heard = voice(9_600);
    });
    until("the device answers after all", || fake.passed.load(Ordering::SeqCst) == 1);
    assert_eq!((fake.listened.load(Ordering::SeqCst), s.recording(), folder.files().len()), (0, None, 0), "it isn't opened");
}

/// Discarded while the microphone opens (a wireless headset takes seconds): it isn't opened.
#[test]
fn a_microphone_let_go_while_it_opens_stays_closed() {
    let folder = Folder::new("let-go");
    let (fake, mut s) = computer(SLOW, &folder);
    fake.set(|n| n.stuck = true);
    s.record().unwrap();
    until("its thread waits", || fake.asked.load(Ordering::SeqCst) == 1);
    s.discard();
    fake.set(|n| n.stuck = false);
    until("the device answers", || fake.passed.load(Ordering::SeqCst) == 1);
    assert_eq!((fake.listened.load(Ordering::SeqCst), folder.files().len(), s.take_trouble()), (0, 0, None));
}

#[test]
fn a_microphone_refused_or_missing_is_said() {
    let folder = Folder::new("refused");
    let (fake, mut s) = computer(SLOW, &folder);
    for t in [Trouble::Refused, Trouble::NoMicrophone, Trouble::Busy] {
        fake.set(|n| n.refuse = Some(t));
        s.record().unwrap();
        until("it is said", || s.take_trouble() == Some(t));
        assert_eq!((s.recording(), s.stop()), (None, Err(t)));
    }
    // Asked at once, it is told there and not a second time.
    s.record().unwrap();
    until("it is over", || !s.recording.as_ref().is_some_and(Take::going));
    assert_eq!((s.stop(), s.take_trouble()), (Err(Trouble::Busy), None));
    assert_eq!(folder.files().len(), 0);
}

/// A microphone kept from Quatrelle gives perfect silence rather than an error: nothing is sent
/// for it. A quiet one isn't silent.
#[test]
fn a_silenced_microphone_is_said() {
    let folder = Folder::new("silenced");
    let (fake, mut s) = computer(SLOW, &folder);
    s.record().unwrap();
    fake.set(|n| n.heard = vec![0.0; SHAPE.rate as usize * 2 * 2]);
    recorded(&s, 1_500);
    assert_eq!(s.recording().map(|r| r.level), Some(0.0));
    assert_eq!(s.stop(), Err(Trouble::Refused));
    assert_eq!(folder.files().len(), 0);
    until("the microphone is closed", || !fake.is_open());

    s.record().unwrap();
    fake.set(|n| n.heard = [vec![0.0; SHAPE.rate as usize * 2 * 2], vec![0.000_1; 9_600]].concat());
    recorded(&s, 2_000);
    assert!(s.stop().is_ok());
}

/// A third party's code that panics is a device lost, and the next recording works.
#[test]
fn a_device_that_panics_is_lost() {
    let folder = Folder::new("panics");
    let (fake, mut s) = computer(SLOW, &folder);
    s.record().unwrap();
    until("the recording starts", || s.recording().is_some());
    fake.set(|n| n.broken = true);
    until("it is said", || s.take_trouble() == Some(Trouble::Lost));
    assert!(!fake.is_open());
    fake.set(|n| n.broken = false);
    s.record().unwrap();
    until("another starts", || s.recording().is_some());
}

/// The microphone isn't opened when there is nowhere to write what it hears.
#[test]
fn no_file_no_microphone() {
    let folder = Folder::new("nowhere");
    let (fake, mut s) = computer(SLOW, &folder);
    s.folder = Some(folder.0.join("missing"));
    s.record().unwrap();
    until("it is said", || s.take_trouble() == Some(Trouble::Disk));
    assert_eq!((s.recording(), s.stop()), (None, Err(Trouble::Disk)));
    assert_eq!(fake.listened.load(Ordering::SeqCst), 0);
}

/// Asked twice, it is one recording; one that stopped on its own and wasn't taken goes with the
/// next.
#[test]
fn one_recording_at_a_time() {
    let folder = Folder::new("one");
    let (fake, mut s) = computer(SLOW, &folder);
    s.record().unwrap();
    s.record().unwrap();
    fake.hear(200);
    recorded(&s, 150);
    s.record().unwrap();
    assert_eq!((fake.listened.load(Ordering::SeqCst), folder.files().len()), (1, 1));
    fake.set(|n| n.gone = true);
    until("it is lost", || s.take_trouble() == Some(Trouble::Lost));
    fake.set(|n| n.gone = false);
    s.record().unwrap();
    until("another starts", || s.recording().is_some());
    assert_eq!(folder.files().len(), 1, "the first one's file is gone");
}

/// The folder replaced by a link to another: nothing is written there, nor deleted.
#[cfg(unix)]
#[test]
fn a_link_isnt_followed() {
    let folder = Folder::new("links");
    let (elsewhere, link) = (folder.0.join("elsewhere"), folder.0.join("voice"));
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::write(elsewhere.join("letter.txt"), "dear").unwrap();
    std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
    let (fake, mut s) = computer(SLOW, &folder);
    s.folder = Some(link.clone());
    s.record().unwrap();
    until("it is said", || s.take_trouble() == Some(Trouble::Disk));
    assert_eq!((fake.listened.load(Ordering::SeqCst), files(&elsewhere).len()), (0, 1));
    let in_a_month = std::time::SystemTime::now() + Duration::from_secs(30 * 86_400);
    assert_eq!((clear_old(&link, in_a_month), files(&elsewhere).len()), (0, 1));
}

/// Only the recordings of more than a week ago go: not what a link among them points to, nor what
/// is in a folder.
#[test]
fn old_recordings_go_and_nothing_else() {
    let folder = Folder::new("old");
    let (voices, letter) = (folder.0.join("voice"), folder.0.join("letter.txt"));
    std::fs::create_dir_all(voices.join("kept")).unwrap();
    for f in [&letter, &voices.join("voice-1.wav"), &voices.join("kept/voice-2.wav")] {
        std::fs::write(f, "something").unwrap();
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(&letter, voices.join("voice-3.wav")).unwrap();
    let after = |days: u64| std::time::SystemTime::now() + Duration::from_secs(days * 86_400);
    assert_eq!(clear_old(&voices, after(6)), 0, "less than a week");
    assert_eq!(clear_old(&voices, after(8)), 1);
    assert!(letter.exists() && voices.join("kept/voice-2.wav").exists() && !voices.join("voice-1.wav").exists());
    assert_eq!(clear_old(&folder.0.join("missing"), after(8)), 0);
}
