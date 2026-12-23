// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The microphone recorded to a file, and closed whatever happens.

use super::*;
use crate::media::sound::recording::Take;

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

/// Dropped with the window, the microphone is closed, and what was said goes with it: no window is
/// left to show it. So does a recording that stopped by itself and that nobody took.
#[test]
fn the_microphone_and_its_recording_go_with_the_window() {
    for alone in [false, true] {
        let folder = Folder::new("dropped");
        let (fake, mut s) = computer(SLOW, &folder);
        s.record().unwrap();
        fake.hear(300);
        recorded(&s, 250);
        if alone {
            fake.set(|n| n.gone = true);
            until("the recording is over", || s.recording().is_none());
            assert_eq!(folder.files().len(), 1);
        }
        drop(s);
        until("the microphone is closed", || !fake.is_open());
        assert_eq!(folder.files().len(), 0);
    }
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

/// What is said of the microphone while it is recorded.
fn quiet(s: &Sound) -> Option<Trouble> {
    s.recording().expect("the recording goes on").quiet
}

/// A microphone muted by a key gives perfect silence rather than an error: said while it goes on,
/// so that the user turns it on and speaks, and not of one that takes two seconds to wake.
#[test]
fn a_silent_microphone_is_said_while_it_records() {
    let folder = Folder::new("silent");
    let (fake, mut s) = computer(SLOW, &folder);
    s.record().unwrap();
    fake.hush(2_000);
    recorded(&s, 1_950);
    assert_eq!(quiet(&s), None, "some take two seconds to wake");
    fake.hush(1_500);
    until("it is said", || quiet(&s) == Some(Trouble::Silent));
    assert_eq!(s.take_trouble(), None, "the recording goes on: nothing stopped");
    // Turned on: what is said goes with the first sound, and a pause between two words isn't one.
    fake.hear(300);
    until("a sound takes it away", || quiet(&s).is_none());
    fake.hush(1_500);
    recorded(&s, 5_200);
    assert_eq!(quiet(&s), None);
    fake.hush(2_000);
    until("muted on the way, it is said again", || quiet(&s) == Some(Trouble::Silent));
    assert!(s.stop().is_ok(), "there is a voice in it");
}

/// Where the system says itself that it is muted, no wait: as it opens, and until something is
/// heard. Turned on, it has the time to wake.
#[test]
fn a_microphone_said_to_be_muted_is_at_once() {
    let folder = Folder::new("muted");
    let (fake, mut s) = computer(SLOW, &folder);
    fake.set(|n| n.muted = Some(true));
    s.record().unwrap();
    until("it is said", || s.recording().is_some_and(|r| r.quiet == Some(Trouble::Muted)));
    fake.hush(4_000);
    recorded(&s, 3_950);
    assert_eq!(quiet(&s), Some(Trouble::Muted));
    fake.set(|n| n.muted = Some(false));
    until("it wakes", || quiet(&s).is_none());
    fake.hush(3_500);
    until("another cause than the settings", || quiet(&s) == Some(Trouble::Silent));
    fake.hear(200);
    until("it hears", || quiet(&s).is_none());
    // Said to be muted before its last sound came: only the silence after it counts.
    fake.set(|n| n.muted = Some(true));
    fake.hush(100);
    until("muted on the way", || quiet(&s) == Some(Trouble::Muted));
    assert!(s.stop().is_ok());
}

/// Nothing but silence, however short: there is nothing to send, and why is said. A quiet
/// microphone isn't silent.
#[test]
fn a_recording_of_silence_is_deleted_and_why_is_said() {
    let folder = Folder::new("silenced");
    let (fake, mut s) = computer(SLOW, &folder);
    for (ms, muted, why) in [(2_000, false, Trouble::Silent), (300, false, Trouble::Silent), (2_000, true, Trouble::Muted)] {
        fake.set(|n| n.muted = Some(muted));
        s.record().unwrap();
        fake.hush(ms);
        recorded(&s, ms as u64 - 50);
        assert_eq!(s.recording().map(|r| r.level), Some(0.0));
        assert_eq!(s.stop(), Err(why));
        assert_eq!(folder.files().len(), 0);
        until("the microphone is closed", || !fake.is_open());
    }
    s.record().unwrap();
    fake.hush(2_000);
    fake.set(|n| n.heard.extend(vec![0.000_1; 9_600]));
    recorded(&s, 2_050);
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
}
