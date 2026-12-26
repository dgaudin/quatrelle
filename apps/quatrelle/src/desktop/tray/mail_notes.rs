// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! New mail's notifications on Linux and the BSDs (`org.freedesktop.Notifications`), with their
//! buttons: Mark as read, Delete and Flag where the notification server says it draws some, a
//! click on the notification itself opening its message.
//!
//! One connection to the session bus shows them all, and one thread waits for what is pressed on
//! any of them, however long after: a server keeps its notifications in a list for hours. A
//! button acts on the message its own notification was about, kept here by the number the server
//! gave it, never on another; each is answered once.
//!
//! What is hostile: another program of the session can send this connection a signal that looks
//! like the server's, with a number it guessed. A signal is believed only when it comes from the
//! very connection that gave the number (the bus writes the sender, no program does). A button
//! the notification didn't have does nothing. With only who wrote shown, and the computer locked
//! or not known to be unlocked, a notification has no buttons, and one pressed does nothing.
//!
//! They go with the window, as the reminders' do: left up, their buttons would answer nothing.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures_lite::StreamExt as _;
use quatrelle_engine::MailButton;
use quatrelle_engine::model::MessageKey;
use quatrelle_ui_egui::MailNote;
use zbus::Variant;

use super::notified::{Chime, Clicks};
use crate::desktop::{off_thread, shown_as_text};

const SERVER: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

/// The most notifications followed at once: past it the oldest is taken back.
const UP_MAX: usize = 50;
/// The most signals kept for a notification whose number hasn't come yet.
const EARLY_MAX: usize = 16;
/// How long a call to the notification server is waited for: it answers at once, or it's stuck.
const CALL_LIMIT: Duration = Duration::from_secs(10);

/// Whether the computer is locked, as far as it can be told ([`super::locked`]).
type Locked = fn() -> Option<bool>;

/// New mail's notifications up; dropped with the window, they go with it.
#[derive(Default)]
pub(crate) struct MailNotes(Shared);

#[derive(Clone, Default)]
struct Shared {
    up: Arc<Mutex<Notes>>,
    /// The connection they go over, made with the first; a lock of its own, held while it's made.
    link: Arc<Mutex<Option<Link>>>,
    /// A click on the notification opens its message: not under native Wayland, where only the
    /// desktop can bring a window forward, which GNOME does when a notification asks for no click.
    opens: bool,
}

#[derive(Clone)]
struct Link {
    bus: zbus::Connection,
    /// The server draws buttons (its `actions` capability).
    buttons: bool,
}

#[derive(Default)]
struct Notes {
    list: Vec<Up>,
    /// Being shown, their numbers not given yet.
    asked: usize,
    early: Vec<(u32, Sender, String)>,
}

/// Who sent a message on the bus, as the bus says.
type Sender = Option<String>;

/// A notification up.
struct Up {
    id: u32,
    server: Sender,
    opens: Option<MessageKey>,
    buttons: Vec<MailButton>,
    discreet: bool,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl MailNotes {
    pub(crate) fn new(opens: bool) -> MailNotes {
        MailNotes(Shared { opens, ..Default::default() })
    }

    /// Show `note`, off the window's thread (the server can be slow, or missing).
    pub(crate) fn show(&self, note: &MailNote, clicks: &Clicks) {
        let (me, note, clicks) = (self.0.clone(), note.clone(), clicks.clone());
        off_thread(std::thread::Builder::new().name("notify".into()), "notification", move || {
            let open = || zbus::block_on(async { zbus::connection::Builder::session().method_timeout(CALL_LIMIT).build().await });
            let shown = me.link(open, &clicks, super::locked::locked).and_then(|link| me.show(&link, &note, &clicks, super::locked::locked));
            if let Err(e) = shown {
                log::warn!("notification: {e}");
            }
        });
    }

    /// Take them all back: the mail they announced is read.
    pub(crate) fn withdraw(&self) {
        let up = std::mem::take(&mut held(&self.0.up).list);
        if !up.is_empty() {
            let me = self.0.clone();
            off_thread(std::thread::Builder::new().name("notify-close".into()), "notification", move || me.close(&up));
        }
    }
}

impl Drop for MailNotes {
    /// A second at most: Quatrelle is closing.
    fn drop(&mut self) {
        let up = std::mem::take(&mut held(&self.0.up).list);
        if up.is_empty() {
            return;
        }
        let me = self.0.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let closing = off_thread(std::thread::Builder::new().name("notify-close".into()), "notification", move || {
            me.close(&up);
            let _ = tx.send(());
        });
        if closing {
            let _ = rx.recv_timeout(Duration::from_secs(1));
        }
    }
}

impl Shared {
    /// The connection, made with `open` when there's none: what the server can do asked, and what
    /// is pressed listened for before anything is shown.
    fn link(&self, open: impl FnOnce() -> zbus::Result<zbus::Connection>, clicks: &Clicks, locked: Locked) -> Result<Link, String> {
        let mut link = held(&self.link);
        if let Some(link) = link.as_ref() {
            return Ok(link.clone());
        }
        let bus = open().map_err(|e| e.to_string())?;
        let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).interface(SERVER).build().map_err(|e| e.to_string())?;
        let mut signals = zbus::block_on(zbus::MessageStream::for_match_rule(rule, &bus, None)).map_err(|e| e.to_string())?;
        let can: Vec<String> = zbus::block_on(async {
            bus.call_method(Some(SERVER), PATH, Some(SERVER), "GetCapabilities", &())
                .await?
                .body()
                .deserialize::<Vec<String>>()
                .map_err(zbus::Error::from)
        })
        .unwrap_or_else(|e| {
            log::warn!("notification: {e}");
            Vec::new()
        });
        let made = Link { bus, buttons: can.iter().any(|c| c == "actions") };
        let (me, clicks) = (self.clone(), clicks.clone());
        let listening = off_thread(std::thread::Builder::new().name("notify-answers".into()), "notification", move || {
            while let Some(m) = zbus::block_on(signals.next()) {
                match m {
                    Ok(m) => me.signal(&m, &clicks, locked),
                    Err(e) => log::warn!("notification: {e}"),
                }
            }
            // The session bus is gone, and the notifications with it: the next one connects again.
            *held(&me.link) = None;
            held(&me.up).list.clear();
        });
        if !listening {
            return Err("nothing to wait for an answer on".into());
        }
        *link = Some(made.clone());
        Ok(made)
    }

    fn show(&self, link: &Link, note: &MailNote, clicks: &Clicks, locked: Locked) -> Result<(), String> {
        // (`locked` asks the desktop: only when it matters.)
        let none = !link.buttons || note.buttons.is_empty() || note.discreet && locked() != Some(false);
        let buttons: &[(MailButton, String)] = if none { &[] } else { &note.buttons };
        let mut actions: Vec<&str> = Vec::new();
        if self.opens && note.opens.is_some() {
            actions.extend(["default", tl!("Open")]);
        }
        for (b, words) in buttons {
            actions.extend([b.code(), words.as_str()]);
        }
        let mut hints: HashMap<&str, Variant<'_>> = HashMap::new();
        if let Some(sound) = Chime::new_mail(note.sound).name_on(false, false) {
            hints.insert("sound-name", Variant::from(sound));
        }
        // For how long is the server's choice (-1).
        let what = ("Quatrelle", 0u32, "", note.title.as_str(), shown_as_text(&note.body), actions, hints, -1i32);
        held(&self.up).asked += 1;
        let said = zbus::block_on(async {
            let m = link.bus.call_method(Some(SERVER), PATH, Some(SERVER), "Notify", &what).await?;
            Ok::<_, zbus::Error>((m.body().deserialize::<u32>()?, sender(&m)))
        });
        let (late, dropped) = {
            let mut notes = held(&self.up);
            notes.asked = notes.asked.saturating_sub(1);
            let (id, server) = said.map_err(|e| e.to_string())?;
            // Pressed or closed before its number was known here.
            let at = notes.early.iter().position(|(i, from, _)| *i == id && *from == server);
            let late = at.map(|at| notes.early.remove(at).2);
            if notes.asked == 0 {
                notes.early.clear();
            }
            let up = Up { id, server, opens: note.opens.clone(), buttons: buttons.iter().map(|(b, _)| *b).collect(), discreet: note.discreet };
            let late = match late {
                Some(action) => Some((up, action)),
                None => {
                    notes.list.push(up);
                    None
                }
            };
            let excess = notes.list.len().saturating_sub(UP_MAX);
            (late, notes.list.drain(..excess).collect::<Vec<Up>>())
        };
        if let Some((up, action)) = late {
            pressed(&up, &action, clicks, locked);
        }
        self.close(&dropped);
        Ok(())
    }

    /// Take these back.
    fn close(&self, up: &[Up]) {
        let Some(link) = held(&self.link).clone() else { return };
        for n in up {
            if let Err(e) = zbus::block_on(link.bus.call_method(Some(SERVER), PATH, Some(SERVER), "CloseNotification", &n.id)) {
                log::warn!("notification: {e}");
                return;
            }
        }
    }

    /// A signal of the notification server (or of what says it is).
    fn signal(&self, m: &zbus::Message, clicks: &Clicks, locked: Locked) {
        let header = m.header();
        // Closed (`""`), or an action.
        let said = match header.member().map(|n| n.as_str()) {
            Some("ActionInvoked") => m.body().deserialize::<(u32, String)>(),
            Some("NotificationClosed") => m.body().deserialize::<(u32, u32)>().map(|(id, _)| (id, String::new())),
            _ => return,
        };
        let Ok((id, action)) = said else { return };
        let from = sender(m);
        let up = {
            let mut notes = held(&self.up);
            match notes.list.iter().position(|n| n.id == id && n.server == from) {
                Some(at) => notes.list.remove(at),
                None => {
                    // Its number may be on its way to `show`.
                    if notes.asked > 0 && notes.early.len() < EARLY_MAX && !notes.early.iter().any(|(i, f, _)| *i == id && *f == from) {
                        notes.early.push((id, from, action));
                    }
                    return;
                }
            }
        };
        pressed(&up, &action, clicks, locked);
        // Answered, it has nothing more to answer: a server that leaves it up is asked to take it.
        if !action.is_empty() {
            self.close(std::slice::from_ref(&up));
        }
    }
}

fn sender(m: &zbus::Message) -> Sender {
    m.header().sender().map(|s| s.to_string())
}

/// `action` pressed on `up`: left for the window, which it wakes.
fn pressed(up: &Up, action: &str, clicks: &Clicks, locked: Locked) {
    if action == "default" {
        log::info!("notification clicked");
        clicks.clicked(up.opens.clone());
        return;
    }
    let Some(what) = MailButton::from_code(action).filter(|b| up.buttons.contains(b)) else { return };
    if up.discreet && locked() != Some(false) {
        log::info!("notification: {action} pressed while the computer is locked, or may be: nothing done");
        return;
    }
    if let Some(key) = up.opens.clone() {
        clicks.mail_pressed(key, what);
    }
}

#[cfg(test)]
#[path = "mail_notes/tests.rs"]
mod tests;
