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
//! very connection that gave the number (the bus writes the sender, no program does), and no more
//! of what it says is kept than a button's name. A button the notification didn't have does
//! nothing. What zbus reads can cost no more than the one signal, or the connection, which the
//! next notification makes again. While the computer is locked, or not known to be unlocked, a
//! notification has no buttons, and one pressed does nothing.
//!
//! They go with the window, as the reminders' do: left up, their buttons would answer nothing. One
//! still on its way to the desktop when they're taken back goes as it comes ([`OnTheirWay`]).

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use futures_lite::StreamExt as _;
use quatrelle_ui_egui::MailNote;
use zbus::Variant;

use super::notified::{Chime, Clicks, Locked, Target};
use super::on_their_way::OnTheirWay;
use crate::desktop::{off_thread, shown_as_text};

const SERVER: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

/// The most notifications followed at once: past it the oldest is taken back.
const UP_MAX: usize = 50;
/// The most signals kept for a notification whose number hasn't come yet.
const EARLY_MAX: usize = 16;
/// The longest action kept: Quatrelle's own are a word.
const ACTION_MAX: usize = 16;
/// How long a call to the notification server is waited for: it answers at once, or it's stuck.
const CALL_LIMIT: Duration = Duration::from_secs(10);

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
    /// Whether the server draws buttons (its `actions` capability), once it has said so.
    buttons: Arc<OnceLock<bool>>,
}

impl Link {
    /// Whether the server draws buttons. One that doesn't answer (not running yet, as the session
    /// opens) is asked again with the next notification.
    fn draws_buttons(&self) -> bool {
        if let Some(known) = self.buttons.get() {
            return *known;
        }
        let said = zbus::block_on(async {
            let m = self.bus.call_method(Some(SERVER), PATH, Some(SERVER), "GetCapabilities", &()).await?;
            m.body().deserialize::<Vec<String>>()
        });
        match said {
            Ok(can) => *self.buttons.get_or_init(|| can.iter().any(|c| c == "actions")),
            Err(e) => {
                log::warn!("notification: {e}");
                false
            }
        }
    }
}

#[derive(Default)]
struct Notes {
    list: Vec<Up>,
    /// Being shown, their numbers not given yet.
    leaving: OnTheirWay,
    early: Vec<(u32, Sender, String)>,
}

/// Who sent a message on the bus, as the bus says.
type Sender = Option<String>;

/// A notification up.
struct Up {
    id: u32,
    server: Sender,
    about: Target,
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
        let open = || zbus::block_on(async { zbus::connection::Builder::session().method_timeout(CALL_LIMIT).build().await });
        self.0.send(note, clicks, open, super::locked::locked);
    }

    /// Take them all back: the mail they announced is read.
    pub(crate) fn withdraw(&self) {
        self.take_back(self.0.none_wanted());
    }

    /// Take back those about this account's mail.
    pub(crate) fn withdraw_of(&self, account: &str) {
        self.take_back(self.0.not_wanted(|mail| mail == Some(account)));
    }

    fn take_back(&self, up: Vec<u32>) {
        if !up.is_empty() {
            let me = self.0.clone();
            off_thread(std::thread::Builder::new().name("notify-close".into()), "notification", move || me.close(&up));
        }
    }
}

impl Drop for MailNotes {
    /// A second at most: Quatrelle is closing.
    fn drop(&mut self) {
        let up = self.0.none_wanted();
        if up.is_empty() && !held(&self.0.up).leaving.any() {
            return;
        }
        let me = self.0.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let closing = off_thread(std::thread::Builder::new().name("notify-close".into()), "notification", move || {
            me.close(&up);
            // Those on their way are taken back by the thread that shows each.
            for _ in 0..50 {
                if !held(&me.up).leaving.any() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            let _ = tx.send(());
        });
        if closing {
            let _ = rx.recv_timeout(Duration::from_secs(1));
        }
    }
}

/// A notification's thread done with it, however it ended: it's on its way no more.
struct Came(Shared, u64);

impl Drop for Came {
    fn drop(&mut self) {
        held(&self.0.up).leaving.comes(self.1);
    }
}

impl Shared {
    /// Show `note` from a thread of its own, over the connection `open` makes when there's none.
    fn send(&self, note: &MailNote, clicks: &Clicks, open: impl FnOnce() -> zbus::Result<zbus::Connection> + Send + 'static, locked: Locked) {
        // Said here, on the window's thread: the language is each thread's own.
        let words = tl!("Open");
        let came = Came(self.clone(), self.leaves(note));
        let (me, note, clicks) = (self.clone(), note.clone(), clicks.clone());
        off_thread(std::thread::Builder::new().name("notify".into()), "notification", move || {
            // The whole of it comes along, not its number alone (a closure takes what it names, a
            // number by a copy): left behind, it said the notification had come before it left.
            let came = came;
            let shown = me.link(open, &clicks, locked).and_then(|link| me.show(&link, &note, came.1, words, &clicks, locked));
            if let Err(e) = shown {
                log::warn!("notification: {e}");
            }
        });
    }

    fn leaves(&self, note: &MailNote) -> u64 {
        held(&self.up).leaving.leaves(Some(note.opens.as_ref().map(|told| told.key.account.clone()).unwrap_or_default()))
    }

    /// Those `which` says, by their account, aren't wanted: followed no more, and the numbers of
    /// those up, to close.
    fn not_wanted(&self, which: impl Fn(Option<&str>) -> bool) -> Vec<u32> {
        let mut notes = held(&self.up);
        notes.leaving.take_back(&which);
        let (gone, stay) = std::mem::take(&mut notes.list).into_iter().partition::<Vec<Up>, _>(|up| which(up.about.mail_of()));
        notes.list = stay;
        gone.into_iter().map(|up| up.id).collect()
    }

    fn none_wanted(&self) -> Vec<u32> {
        self.not_wanted(|_| true)
    }

    /// The connection, made with `open` when there's none, and what is pressed listened for before
    /// anything is shown.
    fn link(&self, open: impl FnOnce() -> zbus::Result<zbus::Connection>, clicks: &Clicks, locked: Locked) -> Result<Link, String> {
        let mut link = held(&self.link);
        if let Some(link) = link.as_ref() {
            return Ok(link.clone());
        }
        let bus = open().map_err(|e| e.to_string())?;
        let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).interface(SERVER).build().map_err(|e| e.to_string())?;
        let mut signals = zbus::block_on(zbus::MessageStream::for_match_rule(rule, &bus, None)).map_err(|e| e.to_string())?;
        let made = Link { bus, buttons: Arc::default() };
        let (me, clicks) = (self.clone(), clicks.clone());
        let listening = off_thread(std::thread::Builder::new().name("notify-answers".into()), "notification", move || {
            me.listen(|| zbus::block_on(signals.next()), &clicks, locked);
        });
        if !listening {
            return Err("nothing to wait for an answer on".into());
        }
        *link = Some(made.clone());
        Ok(made)
    }

    /// What's pressed, until the bus is gone. A signal that can't be read costs itself alone; if
    /// it's the reading of them that breaks down, those up are taken back, as nothing would answer
    /// them. The next notification connects again.
    fn listen(&self, mut next: impl FnMut() -> Option<zbus::Result<zbus::Message>>, clicks: &Clicks, locked: Locked) {
        let ended = catch_unwind(AssertUnwindSafe(|| {
            while let Some(m) = next() {
                match m {
                    Ok(m) if catch_unwind(AssertUnwindSafe(|| self.signal(&m, clicks, locked))).is_err() => {
                        log::error!("notification: an answer couldn't be read");
                    }
                    Ok(_) => {}
                    Err(e) => log::warn!("notification: {e}"),
                }
            }
        }));
        if ended.is_err() {
            log::error!("notification: answers can't be read any more; the next one connects again");
        }
        self.close(&self.none_wanted());
        *held(&self.link) = None;
    }

    /// Show `note`, `number` among those on their way, over `link`; `open` is a click's word.
    fn show(&self, link: &Link, note: &MailNote, number: u64, open: &str, clicks: &Clicks, locked: Locked) -> Result<(), String> {
        let mail = |buttons| Target::Mail { opens: note.opens.clone(), buttons };
        let asked_for = !note.buttons.is_empty() && link.draws_buttons();
        let mut about = mail(if asked_for { note.buttons.clone() } else { Vec::new() });
        let buttons = about.buttons(locked);
        if buttons.is_empty() {
            about = mail(Vec::new());
        }
        let mut actions: Vec<&str> = Vec::new();
        if self.opens && note.opens.is_some() {
            actions.extend(["default", open]);
        }
        for (code, words) in &buttons {
            actions.extend([code, words.as_str()]);
        }
        // Whose they are, by its desktop file: a desktop finds it by its window otherwise, which
        // isn't there while Quatrelle is in the notification area, nor as it starts.
        let mut hints: HashMap<&str, Variant<'_>> = [("desktop-entry", Variant::from(quatrelle_ui_egui::APP_ID))].into();
        if let Some(sound) = Chime::new_mail(note.sound).name_on(false) {
            hints.insert("sound-name", Variant::from(sound));
        }
        // For how long is the server's choice (-1).
        let what = ("Quatrelle", 0u32, "", note.title.as_str(), shown_as_text(&note.body), actions, hints, -1i32);
        let said = zbus::block_on(async {
            let m = link.bus.call_method(Some(SERVER), PATH, Some(SERVER), "Notify", &what).await?;
            Ok::<_, zbus::Error>((m.body().deserialize::<u32>()?, sender(&m)))
        });
        let (late, dropped) = {
            let mut notes = held(&self.up);
            let wanted = notes.leaving.comes(number);
            let (id, server) = said.map_err(|e| e.to_string())?;
            // Pressed or closed before its number was known here.
            let at = notes.early.iter().position(|(i, from, _)| *i == id && *from == server);
            let late = at.map(|at| notes.early.remove(at).2);
            if !notes.leaving.any() {
                notes.early.clear();
            }
            let up = Up { id, server, about };
            match late {
                Some(action) => (Some((up, action)), Vec::new()),
                // Taken back while it was on its way.
                None if !wanted => (None, vec![id]),
                None => {
                    notes.list.push(up);
                    let excess = notes.list.len().saturating_sub(UP_MAX);
                    (None, notes.list.drain(..excess).map(|up| up.id).collect())
                }
            }
        };
        if let Some((up, action)) = late {
            clicks.pressed(up.about, &action, locked);
        }
        self.close(&dropped);
        Ok(())
    }

    /// Take these back.
    fn close(&self, up: &[u32]) {
        let Some(link) = held(&self.link).clone() else { return };
        for id in up {
            if let Err(e) = zbus::block_on(link.bus.call_method(Some(SERVER), PATH, Some(SERVER), "CloseNotification", id)) {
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
        if action.len() > ACTION_MAX {
            return;
        }
        let from = sender(m);
        let up = {
            let mut notes = held(&self.up);
            match notes.list.iter().position(|n| n.id == id && n.server == from) {
                Some(at) => notes.list.remove(at),
                None => {
                    // Its number may be on its way to `show`.
                    if notes.leaving.any() && notes.early.len() < EARLY_MAX && !notes.early.iter().any(|(i, f, _)| *i == id && *f == from) {
                        notes.early.push((id, from, action));
                    }
                    return;
                }
            }
        };
        clicks.pressed(up.about, &action, locked);
        // Answered, it has nothing more to answer: a server that leaves it up is asked to take it.
        if !action.is_empty() {
            self.close(&[up.id]);
        }
    }
}

fn sender(m: &zbus::Message) -> Sender {
    m.header().sender().map(|s| s.to_string())
}

#[cfg(test)]
#[path = "mail_notes/tests.rs"]
mod tests;
