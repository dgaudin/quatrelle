// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A Talk call that rings, on the desktop (`Services::ring`).
//!
//! - **Linux and the BSDs:** a critical notification with the buttons Join and Ignore, and a click
//!   on it; a thread of its own says it again with the call sound every [`EVERY`] until the ring
//!   stops (`stop_ring`, a button, a click) or [`LASTS`] are over, then takes it back. The sound
//!   is the freedesktop theme's `phone-incoming-call` when a sounds folder of the XDG data
//!   directories has it, else the new mail sound.
//! - **Windows and macOS:** one notification with the call sound (Windows' `Call`, the Mac's
//!   default sound), not said again (they would pile up); their notifications have no buttons
//!   without unsafe code, so Join and Ignore are in the window's bar. A click brings the window
//!   forward at the conversation.
//!
//! A ring without the sound (`sound` false: notifications off or do not disturb) is as quiet.

use std::sync::{Arc, Mutex, PoisonError};

use quatrelle_ui_egui::{ChatButtons, ChatSpot, RingAction};

use super::notified::{Chime, Target, show_for};
use crate::desktop::Desktop;
#[cfg(all(unix, not(target_os = "macos")))]
use crate::desktop::{off_thread, shown_as_text};

/// How long a ring lasts at most (the engine stops it at the same time).
#[cfg(all(unix, not(target_os = "macos")))]
const LASTS: std::time::Duration = std::time::Duration::from_secs(45);
/// How often the notification is said again, with its sound.
#[cfg(all(unix, not(target_os = "macos")))]
const EVERY: std::time::Duration = std::time::Duration::from_secs(3);
/// The most rings with a thread at once (the engine allows one; a stranger can't make more).
#[cfg(all(unix, not(target_os = "macos")))]
const THREADS_MAX: usize = 4;

/// What the call notifications leave for the window.
#[derive(Default)]
pub(crate) struct Rings {
    /// What was pressed (the conversation's row id, what), for the window to take.
    answers: Arc<Mutex<Vec<(String, RingAction)>>>,
    /// The rings going, by conversation: set to stop them.
    #[cfg(all(unix, not(target_os = "macos")))]
    live: Arc<Mutex<std::collections::HashMap<String, Arc<std::sync::atomic::AtomicBool>>>>,
}

/// The call sound when a sounds folder of these data directories has the incoming call's.
#[cfg(all(unix, not(target_os = "macos")))]
fn call_chime(data_dirs: &[std::path::PathBuf]) -> Chime {
    let has = |dir: &std::path::PathBuf| {
        ["oga", "ogg", "wav"].iter().any(|ext| dir.join(format!("sounds/freedesktop/stereo/phone-incoming-call.{ext}")).is_file())
    };
    if data_dirs.iter().any(has) { Chime::Call } else { Chime::NewMail }
}

/// The XDG data directories, the user's first.
#[cfg(all(unix, not(target_os = "macos")))]
fn data_dirs() -> Vec<std::path::PathBuf> {
    let env = |v: &str| std::env::var_os(v).filter(|p| !p.is_empty());
    let mut dirs = Vec::new();
    match env("XDG_DATA_HOME") {
        Some(d) => dirs.push(d.into()),
        None => dirs.extend(env("HOME").map(|h| std::path::PathBuf::from(h).join(".local/share"))),
    }
    let others = env("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    dirs.extend(std::env::split_paths(&others).filter(|p| p.is_absolute()));
    dirs
}

/// The ring's chime: none when silent, else the call sound where the system has one.
#[cfg(all(unix, not(target_os = "macos")))]
fn chime(sound: bool) -> Chime {
    static CALL: std::sync::OnceLock<Chime> = std::sync::OnceLock::new();
    if sound { *CALL.get_or_init(|| call_chime(&data_dirs())) } else { Chime::Silent }
}

/// Begin a ring: see the module's words.
pub(crate) fn start(d: &mut Desktop, chat: &str, title: &str, body: &str, join: &str, ignore: &str, sound: bool) {
    #[cfg(all(unix, not(target_os = "macos")))]
    linux::start(d, chat, title, body, join, ignore, sound);
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    {
        let _ = (join, ignore);
        let chime = if sound { Chime::Call } else { Chime::Silent };
        let about = ChatSpot { service: quatrelle_engine::ChatService::Talk, chat: chat.to_string(), message: String::new(), thread: None };
        show_for(d, title, body, Target::Chat(about, None), chime);
    }
}

/// The ring of this conversation is over: its notification goes.
pub(crate) fn stop(d: &mut Desktop, chat: &str) {
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some(flag) = d.rings.live.lock().unwrap_or_else(PoisonError::into_inner).get(chat) {
        flag.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    let _ = (d, chat);
}

/// What was pressed on the call notifications since the last call.
pub(crate) fn take_answers(d: &mut Desktop) -> Vec<(String, RingAction)> {
    std::mem::take(&mut *d.rings.answers.lock().unwrap_or_else(PoisonError::into_inner))
}

/// A conversation's notification: with the new message sound when `sound`; clicked, the window
/// comes forward at its message.
pub(crate) fn notify_chat(d: &Desktop, title: &str, body: &str, about: &ChatSpot, buttons: Option<&ChatButtons>, sound: bool) {
    show_for(d, title, body, Target::Chat(about.clone(), buttons.cloned()), Chime::new_mail(sound));
}

/// The call methods of `Services` for [`Desktop`], one line in its impl.
macro_rules! call_services {
    () => {
        fn ring(&mut self, chat: &str, title: &str, body: &str, join: &str, ignore: &str, sound: bool) {
            tray::ringing::start(self, chat, title, body, join, ignore, sound);
        }
        fn stop_ring(&mut self, chat: &str) {
            tray::ringing::stop(self, chat);
        }
        fn take_ring_actions(&mut self) -> Vec<(String, quatrelle_ui_egui::RingAction)> {
            tray::ringing::take_answers(self)
        }
        fn notify_chat(
            &mut self,
            title: &str,
            body: &str,
            about: &quatrelle_ui_egui::ChatSpot,
            buttons: Option<&quatrelle_ui_egui::ChatButtons>,
            sound: bool,
        ) {
            tray::ringing::notify_chat(self, title, body, about, buttons, sound);
        }
        fn take_chat_answers(&mut self) -> Vec<(quatrelle_ui_egui::ChatSpot, quatrelle_ui_egui::ChatNoteAction)> {
            self.clicks.take_chat()
        }
        fn ask_notices_hidden(&mut self) {
            self.hiding.ask(self.clicks.waker());
        }
        fn notices_hidden(&self) -> Option<quatrelle_ui_egui::NoticesHidden> {
            self.hiding.said()
        }
    };
}
pub(crate) use call_services;

#[cfg(all(unix, not(target_os = "macos")))]
mod linux {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use super::*;

    pub(super) fn start(d: &mut Desktop, chat: &str, title: &str, body: &str, join: &str, ignore: &str, sound: bool) {
        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut live = d.rings.live.lock().unwrap_or_else(PoisonError::into_inner);
            // A ring of this conversation begun again: the one before goes.
            if let Some(before) = live.insert(chat.to_string(), stop.clone()) {
                before.store(true, Ordering::SeqCst);
            }
            if live.len() > THREADS_MAX {
                log::info!("call notification: {THREADS_MAX} rings already go; this one isn't said");
                live.remove(chat);
                return;
            }
        }
        let (chat, title, body, join, ignore) = (chat.to_string(), title.to_string(), shown_as_text(body), join.to_string(), ignore.to_string());
        let (answers, live, waker) = (d.rings.answers.clone(), d.rings.live.clone(), d.waker.clone());
        let chime = chime(sound);
        let (key, flag) = (chat.clone(), stop.clone());
        let forget = move |live: &Mutex<std::collections::HashMap<String, Arc<AtomicBool>>>| {
            let mut live = live.lock().unwrap_or_else(PoisonError::into_inner);
            if live.get(&key).is_some_and(|f| Arc::ptr_eq(f, &flag)) {
                live.remove(&key);
            }
        };
        let (done, forget_now) = (live.clone(), forget.clone());
        let spawned = off_thread(std::thread::Builder::new().name("talk-ring".into()), "call notification", move || {
            ring(&Ring { chat: &chat, title: &title, body: &body, join: &join, ignore: &ignore, chime }, &stop, &answers, &waker);
            forget(&done);
        });
        if !spawned {
            forget_now(&live);
        }
    }

    /// What a response of the desktop to the ring's notification means.
    #[derive(Debug, PartialEq)]
    pub(super) enum Answered {
        Press(RingAction),
        /// The notification was dismissed or expired.
        Closed,
        Nothing,
    }

    pub(super) fn answer(response: &notify_rust::NotificationResponse) -> Answered {
        use notify_rust::NotificationResponse as R;
        match response {
            R::Action(a) if a == "join" => Answered::Press(RingAction::Join),
            R::Action(a) if a == "ignore" => Answered::Press(RingAction::Ignore),
            R::Default => Answered::Press(RingAction::Open),
            R::Closed(_) => Answered::Closed,
            _ => Answered::Nothing,
        }
    }

    /// What a ring says.
    struct Ring<'a> {
        chat: &'a str,
        title: &'a str,
        body: &'a str,
        join: &'a str,
        ignore: &'a str,
        chime: Chime,
    }

    /// The thread's work: show, say again every [`EVERY`] while the sound is on, answer, stop.
    fn ring(r: &Ring<'_>, stop: &Arc<AtomicBool>, answers: &Arc<Mutex<Vec<(String, RingAction)>>>, waker: &Option<Arc<dyn Fn() + Send + Sync>>) {
        let mut n = notify_rust::Notification::new();
        n.summary(r.title)
            .body(r.body)
            .appname("Quatrelle")
            .urgency(notify_rust::Urgency::Critical)
            .timeout(notify_rust::Timeout::Never)
            .action("default", r.title)
            .action("join", r.join)
            .action("ignore", r.ignore);
        r.chime.put_on(&mut n);
        let handle = match n.show() {
            Ok(h) => Arc::new(h),
            Err(e) => {
                log::warn!("call notification: {e}");
                return;
            }
        };
        // What is pressed is waited for on a thread of its own: it ends when the notification
        // closes (this thread takes it back at the end).
        let (h, flag, out, chat, wake) = (handle.clone(), stop.clone(), answers.clone(), r.chat.to_string(), waker.clone());
        let waiting = std::thread::Builder::new().name("talk-ring-answer".into()).spawn(move || {
            zbus::block_on(h.wait_for_action_async(|response| {
                let what = match answer(response) {
                    Answered::Press(what) => what,
                    // Closed, or timed out by the desktop: the sound isn't said again; the
                    // window's bar still shows the ring.
                    Answered::Closed => {
                        flag.store(true, Ordering::SeqCst);
                        return;
                    }
                    Answered::Nothing => return,
                };
                out.lock().unwrap_or_else(PoisonError::into_inner).push((chat.clone(), what));
                flag.store(true, Ordering::SeqCst);
                if let Some(wake) = &wake {
                    wake();
                }
            }));
        });
        if let Err(e) = waiting {
            log::warn!("call notification: no thread to wait for an answer ({e})");
        }
        let (began, mut said) = (Instant::now(), Instant::now());
        while !stop.load(Ordering::SeqCst) && began.elapsed() < LASTS {
            std::thread::sleep(Duration::from_millis(200));
            // Said again in the same place (the same id), the sound with it.
            if r.chime != Chime::Silent && said.elapsed() >= EVERY && !stop.load(Ordering::SeqCst) {
                said = Instant::now();
                if let Err(e) = n.id(handle.id()).show() {
                    log::warn!("call notification: {e}");
                    break;
                }
            }
        }
        zbus::block_on(handle.close_async());
    }
}

#[cfg(test)]
mod tests {
    #[cfg(all(unix, not(target_os = "macos")))]
    use super::*;

    /// A notification closed by the user ends the sound (it isn't said again every 3 seconds).
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn a_dismissed_call_notification_stops_the_ring() {
        use notify_rust::{CloseReason, NotificationResponse as R};
        assert_eq!(linux::answer(&R::Closed(CloseReason::Dismissed)), linux::Answered::Closed);
        assert_eq!(linux::answer(&R::Closed(CloseReason::Expired)), linux::Answered::Closed);
        assert_eq!(linux::answer(&R::Action("join".into())), linux::Answered::Press(RingAction::Join));
        assert_eq!(linux::answer(&R::Action("other".into())), linux::Answered::Nothing);
        assert_eq!(linux::answer(&R::Default), linux::Answered::Press(RingAction::Open));
    }

    /// The call sound is used when a data directory has it (any of its formats), else the new
    /// mail sound; the later directories count too.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn the_call_sound_is_the_themes_when_there_is_one() {
        let root = std::env::temp_dir().join(format!("quatrelle-ring-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (a, b) = (root.join("a"), root.join("b"));
        let sounds = |d: &std::path::Path| {
            let dir = d.join("sounds/freedesktop/stereo");
            std::fs::create_dir_all(&dir).unwrap();
            dir
        };
        std::fs::write(sounds(&a).join("message-new-email.oga"), b"x").unwrap();
        assert_eq!(call_chime(&[a.clone(), b.clone()]), Chime::NewMail);
        std::fs::write(sounds(&b).join("phone-incoming-call.oga"), b"x").unwrap();
        assert_eq!(call_chime(&[a.clone(), b.clone()]), Chime::Call);
        assert_eq!(call_chime(&[a]), Chime::NewMail);
        assert_eq!(call_chime(&[]), Chime::NewMail);
        assert_eq!(chime(false), Chime::Silent);
        let _ = std::fs::remove_dir_all(&root);
    }
}
