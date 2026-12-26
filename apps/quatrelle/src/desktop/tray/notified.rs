// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The desktop notifications shown off the window's thread, with their sound (issue #308); and
//! one clicked (issue #273): what it was about, kept for the window's next frame, and the window
//! woken for it (minimized or in the notification area, it draws none by itself).
//!
//! Windows (`toasts.rs`): the toast's click, in the notification center too. Linux and the BSDs: the
//! notification's default action, a click on it, while the notification server keeps it (its list
//! of them too). macOS: a click, in Notification Center too, until it's cleared.
//!
//! A notification can be about a conversation, Talk's or Teams' ([`Target::Chat`]): clicked, the
//! window comes forward at its message ([`Clicks::take_chat`]). It has the buttons Reply and Mark as
//! read on Windows, and on Linux and the BSDs where the notification server says it draws buttons
//! ([`has_buttons`]); macOS' have none without unsafe code. New mail's have theirs the same way
//! (`mail_notes.rs` on Linux and the BSDs).

use std::sync::{Arc, Mutex, PoisonError};

use quatrelle_engine::{MailButton, Told};

use quatrelle_ui_egui::{ChatButtons, ChatNoteAction, ChatSpot};

#[cfg(not(windows))]
use super::super::{Desktop, off_thread, shown_as_text};
#[cfg(windows)]
pub(crate) use super::toasts::show_for;
#[cfg(windows)]
use crate::desktop::Desktop;

/// The sound a notification makes: none, the system's new mail sound (issue #308), its reminder
/// sound, or the incoming call's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Chime {
    Silent,
    NewMail,
    Reminder,
    /// A Talk call ringing.
    Call,
}

impl Chime {
    /// New mail's: the system's new mail sound, unless `sound` is off.
    pub(crate) fn new_mail(sound: bool) -> Chime {
        if sound { Chime::NewMail } else { Chime::Silent }
    }

    /// The sound put on a notification, by its name on this system.
    #[cfg(not(windows))]
    pub(crate) fn put_on(self, n: &mut notify_rust::Notification) {
        if let Some(name) = self.name_on(cfg!(target_os = "macos")) {
            n.sound_name(name);
        }
    }

    /// The sound's name as notify-rust takes it: on a Mac its default notification sound for
    /// any; elsewhere the freedesktop sound theme's names, which the notification server plays.
    #[cfg_attr(windows, allow(dead_code))]
    pub(super) fn name_on(self, mac: bool) -> Option<&'static str> {
        match self {
            Chime::Silent => None,
            _ if mac => Some("NSUserNotificationDefaultSoundName"),
            Chime::NewMail => Some("message-new-email"),
            Chime::Reminder => Some("alarm-clock-elapsed"),
            Chime::Call => Some("phone-incoming-call"),
        }
    }

    /// Windows' sound event for it (the sound its settings call New Mail Notification, for new
    /// mail); none is a toast marked silent.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(super) fn toast_sound(self) -> Option<&'static str> {
        Some(match self {
            Chime::Silent => return None,
            Chime::NewMail => "ms-winsoundevent:Notification.Mail",
            Chime::Reminder => "ms-winsoundevent:Notification.Reminder",
            Chime::Call => "ms-winsoundevent:Notification.Looping.Call",
        })
    }
}

/// The most notifications waited on for a click at once: each holds a thread until it's clicked
/// or gone, which on macOS is when it's cleared from Notification Center, and in GNOME's list
/// when it's taken out of it. One past them is shown all the same, its click not followed.
#[cfg(not(windows))]
const WAITING_MAX: usize = 32;

/// Show a notification, off the window's thread (the notification service can be slow, or
/// missing), sounding `chime`; clicked, Quatrelle comes forward (issue #273).
pub(crate) fn show(d: &Desktop, title: &str, body: &str, chime: Chime) {
    show_for(d, title, body, Target::Window, chime);
}

/// Whether the computer is locked, as far as it can be told (`locked.rs`).
pub(super) type Locked = fn() -> Option<bool>;

/// What a notification is about, brought forward when it's clicked.
pub(crate) enum Target {
    /// Nothing in particular.
    Window,
    /// A conversation, and the words of its buttons (macOS' has none).
    Chat(ChatSpot, #[cfg_attr(target_os = "macos", allow(dead_code))] Option<ChatButtons>),
    /// New mail, with the buttons of the one message it shows ([`quatrelle_ui_egui::MailNote`]).
    #[cfg_attr(not(windows), allow(dead_code))]
    Mail { opens: Option<Told>, buttons: Vec<(MailButton, String)> },
}

impl Target {
    /// The account whose mail it's about (none known: empty); none when it isn't about mail.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub(super) fn mail_of(&self) -> Option<&str> {
        match self {
            Target::Mail { opens, .. } => Some(opens.as_ref().map_or("", |told| told.key.account.as_str())),
            _ => None,
        }
    }

    /// Whether its buttons are held back: whoever is in front of a locked screen isn't its user. A
    /// message's change the mailbox: they are when it can't be told, too.
    fn held_back(&self, locked: Locked) -> bool {
        match self {
            Target::Window => false,
            Target::Chat(..) => locked() == Some(true),
            Target::Mail { .. } => locked() != Some(false),
        }
    }

    /// The buttons it has, each by what it answers and its words; none while the computer is
    /// locked. (`locked` asks the desktop: only when there are some.)
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(super) fn buttons(&self, locked: Locked) -> Vec<(&'static str, String)> {
        let buttons: Vec<(&'static str, String)> = match self {
            Target::Window | Target::Chat(_, None) => Vec::new(),
            Target::Chat(_, Some(words)) => {
                let read = words.read.iter().map(|w| ("read", w.clone()));
                std::iter::once(("reply", words.reply.clone())).chain(read).collect()
            }
            Target::Mail { buttons, .. } => buttons.iter().map(|(b, words)| (b.code(), words.clone())).collect(),
        };
        if buttons.is_empty() || self.held_back(locked) { Vec::new() } else { buttons }
    }
}

impl Clicks {
    fn click(&self, target: Target) {
        match target {
            Target::Window => self.clicked(None),
            Target::Mail { opens, .. } => self.clicked(opens),
            Target::Chat(chat, _) => self.chat_answered(chat, ChatNoteAction::Open),
        }
    }

    /// What was pressed on a notification about `target`, by the name its action was given. A click
    /// brings the window forward, behind the lock if there is one; a button pressed while the
    /// computer is locked does nothing.
    pub(super) fn pressed(&self, target: Target, action: &str, locked: Locked) {
        if action == "default" {
            log::info!("notification clicked");
            return self.click(target);
        }
        // Closed (no action), or one it wasn't given.
        let known = match &target {
            Target::Window => false,
            Target::Chat(..) => matches!(action, "reply" | "read"),
            Target::Mail { buttons, .. } => buttons.iter().any(|(b, _)| b.code() == action),
        };
        if !known {
            return;
        }
        if target.held_back(locked) {
            log::info!("notification: {action} pressed while the computer is locked, or may be: nothing done");
            return;
        }
        match target {
            Target::Chat(chat, _) if action == "reply" => self.chat_answered(chat, ChatNoteAction::Reply),
            Target::Chat(chat, _) => self.chat_answered(chat, ChatNoteAction::Read),
            Target::Mail { opens: Some(told), .. } => {
                if let Some(what) = MailButton::from_code(action) {
                    self.mail_pressed(told, what);
                }
            }
            _ => {}
        }
    }
}

/// Whether the notification server draws buttons: its `actions` capability, asked once, away from
/// the window (a click on the notification itself is asked for all the same: a server without it
/// lets it go).
#[cfg(all(unix, not(target_os = "macos")))]
fn has_buttons() -> bool {
    static ACTIONS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if let Some(known) = ACTIONS.get() {
        return *known;
    }
    match notify_rust::get_capabilities() {
        Ok(list) => *ACTIONS.get_or_init(|| list.iter().any(|c| c == "actions")),
        // Not running yet, perhaps: asked again with the next notification.
        Err(e) => {
            log::warn!("notification: {e}");
            false
        }
    }
}

/// [`show`] for any [`Target`].
#[cfg(not(windows))]
pub(crate) fn show_for(d: &Desktop, title: &str, body: &str, opens: Target, chime: Chime) {
    let (title, body) = (title.to_string(), shown_as_text(body));
    let clicks = d.clicks.clone();
    // Said here: the language is each thread's own.
    #[cfg(all(unix, not(target_os = "macos")))]
    let (open, locked): (_, Locked) = (tl!("Open"), super::locked::locked);
    #[cfg(target_os = "macos")]
    let locked: Locked = || None;
    off_thread(std::thread::Builder::new().name("notify".into()), "notification", move || {
        let mut n = notify_rust::Notification::new();
        n.summary(&title).body(&body).appname("Quatrelle");
        chime.put_on(&mut n);
        // A click on the notification is its default action (the freedesktop spec); on a Mac
        // it's reported by itself, and an action would be a button.
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            // Whose it is, as new mail's say (`mail_notes.rs`).
            n.hint(notify_rust::Hint::DesktopEntry(quatrelle_ui_egui::APP_ID.into()));
            n.action("default", open);
            if matches!(opens, Target::Chat(_, Some(_))) && has_buttons() {
                for (answer, words) in opens.buttons(locked) {
                    n.action(answer, &words);
                }
            }
        }
        match n.show() {
            // The click is waited for, up to [`WAITING_MAX`] notifications at once.
            Ok(shown) => {
                use std::sync::atomic::{AtomicUsize, Ordering};
                static WAITING: AtomicUsize = AtomicUsize::new(0);
                if WAITING.fetch_add(1, Ordering::SeqCst) >= WAITING_MAX {
                    WAITING.fetch_sub(1, Ordering::SeqCst);
                    log::info!("notification: {WAITING_MAX} already wait for a click; this one's isn't followed");
                    // Dropped: on a Mac it goes out then, by itself.
                    return;
                }
                shown.wait_for_action(|action| clicks.pressed(opens, action, locked));
                WAITING.fetch_sub(1, Ordering::SeqCst);
            }
            Err(e) => log::warn!("notification: {e}"),
        }
    });
}

/// The most answers kept for the window; past it the oldest go.
const ANSWERS_MAX: usize = 100;

/// The click waiting for the window, and the window to wake.
#[derive(Clone, Default)]
pub(crate) struct Clicks {
    inner: Arc<Mutex<Inner>>,
}

#[derive(Default)]
struct Inner {
    /// Clicked: the message it was about (`None`: nothing in particular).
    clicked: Option<Option<Told>>,
    /// The conversations' notifications answered, oldest first, at most [`ANSWERS_MAX`].
    chats: Vec<(ChatSpot, ChatNoteAction)>,
    /// The buttons pressed on new mail's, the same way.
    mail: Vec<(Told, MailButton)>,
    wake: Option<egui::Context>,
}

impl Clicks {
    /// Clicks that wake `ctx`'s window.
    pub(crate) fn waking(ctx: &egui::Context) -> Clicks {
        let c = Clicks::default();
        c.inner.lock().unwrap_or_else(PoisonError::into_inner).wake = Some(ctx.clone());
        c
    }

    /// What wakes the window.
    pub(crate) fn waker(&self) -> Option<egui::Context> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner).wake.clone()
    }

    /// A notification about `opens` clicked: kept (the latest), the window woken.
    pub(crate) fn clicked(&self, opens: Option<Told>) {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        inner.clicked = Some(opens);
        if let Some(ctx) = &inner.wake {
            ctx.request_repaint();
        }
    }

    /// A notification about `chat` answered: kept, the window woken.
    fn chat_answered(&self, chat: ChatSpot, what: ChatNoteAction) {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if inner.chats.len() >= ANSWERS_MAX {
            inner.chats.remove(0);
        }
        inner.chats.push((chat, what));
        if let Some(ctx) = &inner.wake {
            ctx.request_repaint();
        }
    }

    /// The button `what` of a notification about the message `told` pressed: kept, the window woken.
    fn mail_pressed(&self, told: Told, what: MailButton) {
        log::info!("notification: {} pressed", what.code());
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if inner.mail.len() >= ANSWERS_MAX {
            inner.mail.remove(0);
        }
        inner.mail.push((told, what));
        if let Some(ctx) = &inner.wake {
            ctx.request_repaint();
        }
    }

    /// The buttons pressed on new mail's notifications since last asked.
    pub(crate) fn take_mail(&self) -> Vec<(Told, MailButton)> {
        std::mem::take(&mut self.inner.lock().unwrap_or_else(PoisonError::into_inner).mail)
    }

    /// What was done on the conversations' notifications since last asked.
    pub(crate) fn take_chat(&self) -> Vec<(ChatSpot, ChatNoteAction)> {
        std::mem::take(&mut self.inner.lock().unwrap_or_else(PoisonError::into_inner).chats)
    }

    /// The click since last asked, if any.
    pub(crate) fn take(&self) -> Option<Option<Told>> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner).clicked.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each sound by its name on each system: Windows' toast sound events, a Mac's default
    /// sound, the freedesktop theme's new mail and alarm; none for a silent one, anywhere.
    #[test]
    fn each_chime_is_named_as_its_system_names_it() {
        let all = [Chime::Silent, Chime::NewMail, Chime::Reminder, Chime::Call];
        let mac = Some("NSUserNotificationDefaultSoundName");
        let event = |e: &'static str| Some(e);
        assert_eq!(
            all.map(Chime::toast_sound),
            [
                None,
                event("ms-winsoundevent:Notification.Mail"),
                event("ms-winsoundevent:Notification.Reminder"),
                event("ms-winsoundevent:Notification.Looping.Call")
            ]
        );
        assert_eq!(all.map(|c| c.name_on(true)), [None, mac, mac, mac]);
        assert_eq!(all.map(|c| c.name_on(false)), [None, Some("message-new-email"), Some("alarm-clock-elapsed"), Some("phone-incoming-call")]);
        assert_eq!((Chime::new_mail(true), Chime::new_mail(false)), (Chime::NewMail, Chime::Silent));
    }

    /// On Linux and the BSDs the sound goes to the notification server as the `sound-name` hint
    /// (no program is started to play it); a silent notification carries none.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn the_sound_goes_as_the_notifications_hint() {
        let hinted = |c: Chime| {
            let mut n = notify_rust::Notification::new();
            c.put_on(&mut n);
            n.hints.iter().find_map(|h| match h {
                notify_rust::Hint::SoundName(name) => Some(name.clone()),
                _ => None,
            })
        };
        assert_eq!(hinted(Chime::NewMail).as_deref(), Some("message-new-email"));
        assert_eq!(hinted(Chime::Reminder).as_deref(), Some("alarm-clock-elapsed"));
        assert_eq!(hinted(Chime::Call).as_deref(), Some("phone-incoming-call"));
        assert_eq!(hinted(Chime::Silent), None);
    }

    fn spot(chat: &str) -> ChatSpot {
        ChatSpot { service: quatrelle_engine::ChatService::Talk, chat: chat.into(), message: "7".into(), thread: None }
    }

    /// What is done on the conversations' notifications is kept apart from a message's click, each
    /// once and in order (two marked read before the window looks are both), within a bound.
    #[test]
    fn chat_answers_are_taken_once_in_order() {
        let c = Clicks::default();
        c.click(Target::Chat(spot("a:r1"), None));
        c.click(Target::Chat(spot("a:r2"), None));
        assert_eq!(c.take(), None);
        assert_eq!(c.take_chat(), [(spot("a:r1"), ChatNoteAction::Open), (spot("a:r2"), ChatNoteAction::Open)]);
        assert_eq!(c.take_chat(), []);
        for i in 0..ANSWERS_MAX + 5 {
            c.click(Target::Chat(spot(&i.to_string()), None));
        }
        let kept = c.take_chat();
        assert_eq!((kept.len(), kept.first().map(|(s, _)| s.chat.as_str())), (ANSWERS_MAX, Some("5")));
    }

    /// Each button by the name its action was given; a notification closed, or a button on one that
    /// isn't about a conversation, does nothing.
    #[test]
    fn each_button_does_its_own() {
        let c = Clicks::default();
        let unasked: Locked = || panic!("it doesn't matter");
        for action in ["default", "__closed", "other"] {
            c.pressed(Target::Chat(spot("a:r1"), None), action, unasked);
        }
        // Held back by a lock only when it's known to be there.
        for (action, locked) in [("reply", (|| None) as Locked), ("read", || Some(false)), ("reply", || Some(true)), ("read", || Some(true))] {
            c.pressed(Target::Chat(spot("a:r1"), None), action, locked);
        }
        let done: Vec<ChatNoteAction> = c.take_chat().into_iter().map(|(_, what)| what).collect();
        assert_eq!(done, [ChatNoteAction::Open, ChatNoteAction::Reply, ChatNoteAction::Read]);
        c.pressed(Target::Window, "reply", unasked);
        assert!(c.take_chat().is_empty() && c.take().is_none());
        c.pressed(Target::Window, "default", unasked);
        assert_eq!(c.take(), Some(None));
    }

    fn told(uid: u32) -> Told {
        let key = quatrelle_engine::model::MessageKey { account: "a".into(), folder: "INBOX".into(), validity: 1, uid };
        Told { key, message_id: format!("<{uid}@a.example>"), date: 1_000 }
    }

    /// New mail's buttons are about its own message, and only those it was given; none while the
    /// computer is locked or when it can't be told, whatever the notification shows.
    #[test]
    fn new_mails_buttons_are_about_its_own_message() {
        let c = Clicks::default();
        let mail = |uid| Target::Mail {
            opens: Some(told(uid)),
            buttons: vec![(MailButton::Read, "Mark as read".into()), (MailButton::Delete, "Delete".into())],
        };
        let (free, held, unknown): (Locked, Locked, Locked) = (|| Some(false), || Some(true), || None);
        let codes = |t: &Target, locked| t.buttons(locked).into_iter().map(|(code, _)| code).collect::<Vec<_>>();
        assert_eq!(codes(&mail(1), free), ["read", "delete"]);
        assert_eq!((codes(&mail(1), held).len(), codes(&mail(1), unknown).len()), (0, 0));
        let none = Target::Mail { opens: Some(told(1)), buttons: Vec::new() };
        assert!(codes(&none, || panic!("not asked: there is nothing to hold back")).is_empty());
        let words = ChatButtons { reply: "Reply".into(), read: None };
        let chat = Target::Chat(spot("a:r1"), Some(words));
        assert_eq!([codes(&chat, free).len(), codes(&chat, unknown).len(), codes(&chat, held).len()], [1, 1, 0]);
        for (uid, action, locked) in
            [(1, "delete", held), (2, "read", free), (3, "delete", unknown), (4, "flag", free), (5, "", free), (6, "delete", free)]
        {
            c.pressed(mail(uid), action, locked);
        }
        assert_eq!(c.take_mail(), [(told(2), MailButton::Read), (told(6), MailButton::Delete)]);
        c.pressed(mail(7), "default", held);
        assert_eq!(c.take(), Some(Some(told(7))), "a click only opens the message");
    }

    /// A click is kept until it's taken, once; the latest of two before then.
    #[test]
    fn a_click_is_taken_once() {
        let c = Clicks::default();
        assert_eq!(c.take(), None);
        c.clicked(Some(told(1)));
        c.clone().clicked(Some(told(2)));
        assert_eq!(c.take(), Some(Some(told(2))));
        assert_eq!(c.take(), None);
        c.clicked(None);
        assert_eq!(c.take(), Some(None));
    }
}
