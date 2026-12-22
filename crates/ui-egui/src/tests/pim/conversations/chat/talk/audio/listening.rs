// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the players of the sounds shared in a conversation. Nothing is fetched nor played
//! without a click; one sound at a time, from where it was left; it stops when the user leaves,
//! records or is called; what can't be had or played says so, with Open and Save as… there.

use super::*;

const PLAY: &str = "Play: Voice message";

fn id(r: &str, file: &str) -> String {
    format!("{}\n5\n{file}", row_id("sample", r))
}

/// A voice message: its size until the click, then fetched, once, and played as soon as it is there;
/// paused, gone on with, at another speed.
#[test]
fn a_voice_message_is_fetched_on_the_click_and_played() {
    let mut r = Rig::new("talk-listen", vec![sound("9", "Voice message 1.wav", true)]);
    r.frames(10);
    assert!(r.ran().is_empty() && r.sound.asked().is_empty(), "nothing before the click");
    let seen = r.texts();
    assert!(seen.iter().any(|t| t == "320 KB") && seen.iter().any(|t| t == "1×"), "{seen:?}");
    for not in ["Voice message 1.wav", "Open", "Save as…"] {
        assert!(!seen.iter().any(|t| t == not), "{not:?} isn't on a voice message: {seen:?}");
    }
    r.click(PLAY);
    let chat = row_id("sample", "r1");
    assert_eq!(r.ran(), [("talk.listen".to_string(), json!({"chat": chat, "message": "5", "attachment": "9"}))]);
    // Clicked again while it comes: not asked twice.
    r.click(PLAY);
    assert!(r.ran().is_empty() && r.sound.asked().is_empty());
    r.heard("9", Ok(vec![1, 2, 3]));
    assert_eq!(r.sound.asked(), [format!("play {}@0", id("r1", "9"))]);
    r.sound.pass(3_000);
    assert!(r.sees("0:03 / 0:20"), "{:?}", r.texts());
    r.click("Pause: Voice message");
    r.click(PLAY);
    r.click("Playback speed: the voice gets higher with it: 1×");
    r.sound.pass(2_000);
    assert!(r.sees("0:06 / 0:20") && r.sees("1.5×"), "{:?}", r.texts());
    for text in ["1.5×", "2×"] {
        r.click(&format!("Playback speed: the voice gets higher with it: {text}"));
    }
    assert_eq!(r.sound.asked(), ["pause", "resume", "speed 150", "speed 200", "speed 100"]);
    assert!(r.ran().is_empty(), "fetched once");
}

/// A click on the line goes there, played or paused; ← and → go by five seconds.
#[test]
fn the_line_goes_to_another_place() {
    let mut r = Rig::new("talk-listen-line", vec![sound("9", "a.wav", true)]);
    r.click(PLAY);
    r.heard("9", Ok(vec![1]));
    let _ = r.sound.asked();
    let line = r.named("Voice message").into_iter().max_by(|a, b| a.width().total_cmp(&b.width())).unwrap();
    click_at(&r.ctx, &mut r.a, line.center(), 1, r.size);
    let asked = r.sound.asked();
    let [at] = &asked[..] else { panic!("{asked:?}") };
    let ms: u64 = at.strip_prefix("seek ").unwrap().parse().unwrap();
    assert!((9_800..10_200).contains(&ms), "the middle of 20 s: {at}");
    // The keyboard on the line: the arrows, held at both ends, and Space.
    r.focus("Voice message", egui::accesskit::Role::Slider);
    r.sound.pass(0);
    for key in [Key::ArrowLeft, Key::ArrowLeft, Key::ArrowLeft, Key::ArrowRight, Key::Space, Key::Space] {
        r.key(key);
    }
    assert_eq!(r.sound.asked(), [format!("seek {}", ms - 5_000), "seek 0".into(), "seek 5000".into(), "pause".into(), "resume".into()]);
}

/// Another sound with its name and size over it; two of them: the second in place of the first,
/// each going on from where it was left.
#[test]
fn one_sound_at_a_time_each_from_where_it_was_left() {
    let mut r = Rig::new("talk-listen-two", vec![sound("8", "interview.mp3", false), sound("9", "b.wav", true)]);
    assert!(r.sees("interview.mp3") && r.sees("320 KB"));
    r.click("Play: interview.mp3");
    r.heard("8", Ok(vec![1]));
    r.sound.pass(4_000);
    r.frames(1);
    r.click(PLAY);
    r.heard("9", Ok(vec![2]));
    r.sound.pass(2_000);
    r.frames(1);
    r.click("Play: interview.mp3");
    assert_eq!(
        r.sound.asked(),
        [format!("play {}@0", id("r1", "8")), "pause".into(), format!("play {}@0", id("r1", "9")), format!("play {}@4000", id("r1", "8"))]
    );
}

/// The one clicked last is the one played, in whatever order they come.
#[test]
fn a_sound_that_comes_too_late_isnt_played() {
    let mut r = Rig::new("talk-listen-order", vec![sound("8", "a.mp3", false), sound("9", "b.mp3", false)]);
    r.click("Play: a.mp3");
    r.click("Play: b.mp3");
    r.heard("9", Ok(vec![2]));
    r.heard("8", Ok(vec![1]));
    assert_eq!(r.sound.asked(), [format!("play {}@0", id("r1", "9"))]);
    // One that nobody asked for.
    r.heard("7", Ok(vec![3]));
    assert!(r.sound.asked().is_empty());
}

/// Another conversation or module: the sound stops, and one that comes after isn't played there.
#[test]
fn leaving_the_conversation_stops_its_sound() {
    let mut r = Rig::new("talk-listen-leave", vec![sound("9", "a.wav", true)]);
    r.click(PLAY);
    r.heard("9", Ok(vec![1]));
    r.sound.pass(1_000);
    r.a.session.module = quatrelle_engine::Module::Mail;
    r.frames(1);
    assert!(r.ui().playing.as_ref().is_some_and(|p| p.paused));
    let mut r = Rig::new("talk-listen-late", vec![sound("9", "a.wav", true)]);
    r.click(PLAY);
    open(&mut r.a, "r2");
    r.frames(1);
    r.heard("9", Ok(vec![1]));
    assert!(r.sound.asked().is_empty(), "nobody waits for it there");
}

/// The microphone opened: what is played pauses, what comes stays silent, and a click plays nothing
/// until the recording is over.
#[test]
fn nothing_is_played_while_the_microphone_is_open() {
    let mut r = Rig::new("talk-listen-mic", vec![sound("8", "a.mp3", false), sound("9", "b.mp3", false)]);
    r.record(1_000);
    r.click("Stop");
    r.click("Send");
    r.went(1, Some("Nextcloud can't be reached right now"));
    let failed = r.ui().kept[0].n;
    r.click("Play: a.mp3");
    r.heard("8", Ok(vec![1]));
    r.click("Play: b.mp3");
    r.record(1_000);
    let _ = r.sound.asked();
    r.heard("9", Ok(vec![2]));
    r.click("Play: a.mp3");
    r.a.act(Action::Sound(SoundAct::Review(failed)));
    assert_eq!(r.sound.asked(), [""; 0]);
    assert!(r.sound.listening());
}

/// What the engine or the computer can't do is said on the player, in the interface's words, and
/// the file can be opened elsewhere from there.
#[test]
fn a_sound_that_cant_be_had_or_played_says_so() {
    let mut r = Rig::new("talk-listen-why", vec![sound("9", "a.wav", true)]);
    r.click(PLAY);
    r.heard("9", Err("Nextcloud can't be reached right now".into()));
    let seen = r.texts();
    for wanted in ["Nextcloud can't be reached right now", "Open", "Save as…"] {
        assert!(seen.iter().any(|t| t == wanted), "{wanted:?} in {seen:?}");
    }
    // The click tries again.
    r.click(PLAY);
    assert!(!r.sees("Nextcloud can't be reached right now") && r.ran().len() == 2);
    r.heard("9", Err("<script>evil</script>".into()));
    assert!(!r.texts().iter().any(|t| t.contains("evil")));
    r.click(PLAY);
    r.sound.refuse(Trouble::NoSound);
    r.heard("9", Ok(vec![1]));
    assert!(r.sees(Trouble::NoSound.said()));
    // Found out while it plays.
    r.click(PLAY);
    assert!(!r.sees(Trouble::NoSound.said()));
    r.sound.lose(Trouble::Unreadable);
    assert!(r.sees(Trouble::Unreadable.said()));
    r.jobs.borrow_mut().clear();
    r.click("Open");
    let asked = r.jobs.borrow().iter().any(|j| matches!(j, Job::Talk { job: talk::Job::Download { path, to: None, .. } } if path == "/Talk/a.wav"));
    assert!(asked, "{:?}", r.jobs.borrow());
}

/// ⋯ has what the card has.
#[test]
fn the_menu_has_the_cards_ways_out() {
    let mut r = Rig::new("talk-listen-more", vec![sound("9", "a.wav", true)]);
    r.click("More actions");
    let seen = r.texts();
    for wanted in ["Open", "Save as…", "Open in browser"] {
        assert!(seen.iter().any(|t| t == wanted), "{wanted:?} in {seen:?}");
    }
    r.click("Save as…");
    assert_eq!(r.desk.borrow().asked, [crate::FileAsk::Save("a.wav".into())]);
    assert!(!r.sees("Save as…"), "the menu closes");
}

/// Where it can't be listened to (the engine says no, or there is no sound here), the file has its
/// card, as any other.
#[test]
fn a_sound_that_cant_be_listened_to_is_a_card() {
    let mut r = Rig::new("talk-listen-card", vec![sound("9", "a.wav", true)]);
    pretend::with(|p| p.sounds.clear());
    let seen = r.texts();
    assert!(["a.wav", "Open", "Save as…"].iter().all(|w| seen.iter().any(|t| t == w)), "{seen:?}");
    pretend::with(|p| p.sounds.insert(("5".into(), "9".into())));
    assert!(!r.sees("a.wav"));
    r.a.services = Box::new(NullServices(NOW));
    r.frames(1);
    assert!(r.sees("a.wav"));
}
