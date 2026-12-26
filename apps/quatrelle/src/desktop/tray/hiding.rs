// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Whether the desktop hides the notifications it is given, for File › Options › Notifications to
//! say so. Its settings are read, never written, and nothing is done to get past them.
//!
//! - **KDE and any other server that has it:** the property `Inhibited` of
//!   `org.freedesktop.Notifications`.
//! - **GNOME:** `show-banners` of `org.gnome.desktop.notifications` (off is its Do Not Disturb),
//!   then `enable` and `show-banners` of Quatrelle's own entry there.
//! - **Windows:** its settings for Quatrelle's notifications, then its Do Not Disturb.
//! - **macOS:** not known: its way takes unsafe code.
//!
//! Asked when the page opens only, on a thread of its own, one at a time; every wait is bounded
//! ([`WAIT`] for a program, the bus's own limit for a call). What isn't known, or takes too long,
//! is nothing: the page then says nothing.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use quatrelle_ui_egui::NoticesHidden;

/// The question under way and its last answer.
#[derive(Clone, Default)]
pub(crate) struct Hiding {
    said: Arc<Mutex<Option<NoticesHidden>>>,
    asking: Arc<AtomicBool>,
}

impl Hiding {
    /// Ask the desktop; the window is woken when it has answered. Nothing more while it is asked.
    pub(crate) fn ask(&self, wake: Option<egui::Context>) {
        *self.said.lock().unwrap_or_else(PoisonError::into_inner) = None;
        if self.asking.swap(true, Ordering::SeqCst) {
            return;
        }
        let me = self.clone();
        let started = std::thread::Builder::new().name("notices-hidden".into()).spawn(move || {
            let said = look();
            *me.said.lock().unwrap_or_else(PoisonError::into_inner) = said;
            me.asking.store(false, Ordering::SeqCst);
            if let Some(ctx) = wake {
                ctx.request_repaint();
            }
        });
        if let Err(e) = started {
            log::warn!("notifications: no thread to ask the desktop on ({e})");
            self.asking.store(false, Ordering::SeqCst);
        }
    }

    pub(crate) fn said(&self) -> Option<NoticesHidden> {
        *self.said.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(target_os = "macos")]
fn look() -> Option<NoticesHidden> {
    None
}

/// Windows' own word: its settings for Quatrelle's notifications, then its Do Not Disturb (a
/// Windows without a word for the latter says nothing of it).
#[cfg(windows)]
fn look() -> Option<NoticesHidden> {
    use windows::UI::Notifications::{NotificationSetting, ToastNotificationManager, ToastNotificationMode};
    let setting = ToastNotificationManager::CreateToastNotifierWithId(&windows::core::HSTRING::from(crate::toast::APP_ID)).and_then(|n| n.Setting());
    if setting.is_ok_and(|s| s != NotificationSetting::Enabled) {
        return Some(NoticesHidden::TurnedOff);
    }
    let mode = ToastNotificationManager::GetDefault().and_then(|m| m.NotificationMode()).ok()?;
    (mode != ToastNotificationMode::Unrestricted).then_some(NoticesHidden::DoNotDisturb)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn look() -> Option<NoticesHidden> {
    if linux::inhibited() == Some(true) {
        return Some(NoticesHidden::DoNotDisturb);
    }
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_ascii_lowercase();
    if !desktop.split(':').any(|d| d == "gnome") {
        return None;
    }
    linux::gnome(linux::gsettings)
}

#[cfg(all(unix, not(target_os = "macos")))]
mod linux {
    use std::io::Read;
    use std::time::{Duration, Instant};

    use super::NoticesHidden;

    /// How long a program is waited for.
    const WAIT: Duration = Duration::from_secs(2);
    const BANNERS: &str = "org.gnome.desktop.notifications";

    /// KDE's word for its Do Not Disturb (a screen shared or a full-screen presentation too).
    pub(super) fn inhibited() -> Option<bool> {
        let bus = crate::desktop::appearance::portal::bus()?;
        zbus::block_on(async {
            let server = zbus::Proxy::new(&bus, "org.freedesktop.Notifications", "/org/freedesktop/Notifications", "org.freedesktop.Notifications");
            server.await.ok()?.get_property::<bool>("Inhibited").await.ok()
        })
    }

    /// The path of Quatrelle's own entry in GNOME's settings: its app id, as GNOME writes one there.
    pub(super) fn own_entry() -> String {
        let id: String = quatrelle_ui_egui::APP_ID.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
        format!("{BANNERS}.application:/org/gnome/desktop/notifications/application/{id}/")
    }

    /// What GNOME's settings say, each read by `get` (schema, key).
    pub(super) fn gnome(get: impl Fn(&str, &str) -> Option<bool>) -> Option<NoticesHidden> {
        if get(BANNERS, "show-banners") == Some(false) {
            return Some(NoticesHidden::DoNotDisturb);
        }
        let own = own_entry();
        ["enable", "show-banners"].iter().any(|key| get(&own, key) == Some(false)).then_some(NoticesHidden::TurnedOff)
    }

    pub(super) fn gsettings(schema: &str, key: &str) -> Option<bool> {
        yes_or_no(&said_by(std::process::Command::new("gsettings").args(["get", schema, key]), WAIT)?)
    }

    pub(super) fn yes_or_no(said: &str) -> Option<bool> {
        match said.trim() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        }
    }

    /// What a program writes, once it has ended well within `wait`; else it is stopped.
    pub(super) fn said_by(command: &mut std::process::Command, wait: Duration) -> Option<String> {
        use std::process::Stdio;
        let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let began = Instant::now();
        let ended = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.success(),
                Ok(None) if began.elapsed() < wait => std::thread::sleep(Duration::from_millis(20)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break false;
                }
            }
        };
        // One stopped isn't read: another program it started may still hold its output open.
        if !ended {
            return None;
        }
        let mut said = String::new();
        child.stdout.take()?.take(64).read_to_string(&mut said).ok()?;
        Some(said)
    }
}

#[cfg(all(test, unix, not(target_os = "macos")))]
mod tests {
    use std::process::Command;
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn gnomes_settings_say_who_hides_them() {
        let own = linux::own_entry();
        assert_eq!(own, "org.gnome.desktop.notifications.application:/org/gnome/desktop/notifications/application/ai-storyteller-quatrelle/");
        let desk = "org.gnome.desktop.notifications";
        let with = |off: &'static [(bool, &'static str)]| {
            let own = own.clone();
            linux::gnome(move |schema, key| Some(!off.contains(&(schema == own, key)) || (schema != own && schema != desk)))
        };
        assert_eq!(with(&[]), None);
        assert_eq!(with(&[(false, "show-banners")]), Some(NoticesHidden::DoNotDisturb));
        assert_eq!(with(&[(true, "enable")]), Some(NoticesHidden::TurnedOff));
        assert_eq!(with(&[(true, "show-banners")]), Some(NoticesHidden::TurnedOff));
        assert_eq!(linux::gnome(|_, _| None), None, "what isn't known says nothing");
    }

    #[test]
    fn a_program_is_waited_for_so_long_only() {
        assert_eq!(linux::said_by(Command::new("echo").arg("false"), Duration::from_secs(5)).as_deref().and_then(linux::yes_or_no), Some(false));
        let began = Instant::now();
        assert_eq!(linux::said_by(Command::new("sleep").arg("30"), Duration::from_millis(100)), None);
        assert!(began.elapsed() < Duration::from_secs(10));
        assert_eq!(linux::said_by(&mut Command::new("no-such-program-here"), Duration::from_secs(1)), None);
        assert_eq!(linux::said_by(&mut Command::new("false"), Duration::from_secs(5)), None, "a failure is no answer");
        assert_eq!(linux::yes_or_no("No such schema"), None);
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    /// Run by hand: `cargo test -p quatrelle what_windows_says -- --ignored --nocapture`.
    #[test]
    #[ignore = "asks the Windows it runs on"]
    fn what_windows_says() {
        println!("hidden: {:?}", super::look());
    }
}
