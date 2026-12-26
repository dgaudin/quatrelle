// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The desktop notifications shown off the window's thread, with their sound (issue #308); and
//! one clicked (issue #273): what it was about, kept for the window's next frame, and the window
//! woken for it (minimized or in the notification area, it draws none by itself).
//!
//! Windows: the toast's click while it shows. Linux and the BSDs: the notification's default
//! action, a click on it, while the notification server keeps it (its list of them too). macOS:
//! a click, in Notification Center too, until it's cleared.
//!
//! A notification can be about a conversation, Talk's or Teams' ([`Target::Chat`]): clicked, the
//! window comes forward at its message ([`Clicks::take_chat`]). On Linux and the BSDs it has the
//! buttons Reply and Mark as read where the notification server says it draws buttons
//! ([`has_buttons`]); Windows' and macOS' have none without unsafe code. New mail's own, there, are
//! `mail_notes.rs`'s.

use std::sync::{Arc, Mutex, PoisonError};

use quatrelle_engine::MailButton;
use quatrelle_engine::model::MessageKey;

use quatrelle_ui_egui::{ChatButtons, ChatNoteAction, ChatSpot};

use super::super::{Desktop, off_thread, shown_as_text};
#[cfg(windows)]
use crate::toast;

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
    pub(crate) fn put_on(self, n: &mut notify_rust::Notification) {
        if let Some(name) = self.name_on(cfg!(windows), cfg!(target_os = "macos")) {
            n.sound_name(name);
        }
    }

    /// The sound's name as notify-rust takes it: on Windows a toast's sound event (`Mail` is
    /// written `ms-winsoundevent:Notification.Mail`, the sound Windows' settings call New Mail
    /// Notification; none is a toast marked silent); on a Mac its default notification sound for
    /// either; elsewhere the freedesktop sound theme's names, which the notification server plays.
    pub(super) fn name_on(self, windows: bool, mac: bool) -> Option<&'static str> {
        match self {
            Chime::Silent => None,
            _ if windows => Some(match self {
                Chime::NewMail => "Mail",
                Chime::Call => "Call",
                _ => "Reminder",
            }),
            _ if mac => Some("NSUserNotificationDefaultSoundName"),
            Chime::NewMail => Some("message-new-email"),
            Chime::Reminder => Some("alarm-clock-elapsed"),
            Chime::Call => Some("phone-incoming-call"),
        }
    }
}

/// The most notifications waited on for a click at once: each holds a thread until it's clicked
/// or gone, which on macOS is when it's cleared from Notification Center, and in GNOME's list
/// when it's taken out of it. One past them is shown all the same, its click not followed.
#[cfg(not(windows))]
const WAITING_MAX: usize = 32;

/// Show a notification, off the window's thread (the notification service can be slow, or
/// missing), sounding `chime`; clicked, Quatrelle comes forward at `opens` (issue #273).
pub(crate) fn show(d: &Desktop, title: &str, body: &str, opens: Option<MessageKey>, chime: Chime) {
    show_for(d, title, body, Target::Message(opens), chime);
}

/// What a notification is about, brought forward when it's clicked.
pub(crate) enum Target {
    /// A message (or nothing in particular).
    Message(Option<MessageKey>),
    /// A conversation, and the words of its buttons (Linux and the BSDs alone have some).
    Chat(ChatSpot, #[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))] Option<ChatButtons>),
}

impl Clicks {
    fn click(&self, target: Target) {
        match target {
            Target::Message(opens) => self.clicked(opens),
            Target::Chat(chat, _) => self.chat_answered(chat, ChatNoteAction::Open),
        }
    }

    /// What was pressed on a notification about `target`, by the name its action was given.
    #[cfg(not(windows))]
    fn pressed(&self, target: Target, action: &str) {
        match (target, action) {
            (target, "default") => {
                log::info!("notification clicked");
                self.click(target);
            }
            (Target::Chat(chat, _), "reply") => self.chat_answered(chat, ChatNoteAction::Reply),
            (Target::Chat(chat, _), "read") => self.chat_answered(chat, ChatNoteAction::Read),
            // Closed, or an action it wasn't given.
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
pub(crate) fn show_for(d: &Desktop, title: &str, body: &str, opens: Target, chime: Chime) {
    let (title, body) = (title.to_string(), shown_as_text(body));
    let clicks = d.clicks.clone();
    #[cfg(windows)]
    let portable = d.portable;
    off_thread(std::thread::Builder::new().name("notify".into()), "notification", move || {
        let mut n = notify_rust::Notification::new();
        n.summary(&title).body(&body).appname("Quatrelle");
        chime.put_on(&mut n);
        // A click on the notification is its default action (the freedesktop spec); on a Mac
        // it's reported by itself, and an action would be a button.
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            n.action("default", tl!("Open"));
            if let Target::Chat(_, Some(words)) = &opens
                && has_buttons()
            {
                n.action("reply", &words.reply);
                if let Some(read) = &words.read {
                    n.action("read", read);
                }
            }
        }
        // Windows names a toast after its app id (PowerShell's when none is given). A portable
        // copy writes nothing to the registry: it uses an installed Quatrelle's.
        #[cfg(windows)]
        if (!portable && toast::registered()) || (portable && toast::installed()) {
            n.app_id(toast::APP_ID);
        }
        match n.show() {
            // Clicked on Windows, Quatrelle comes forward at the message (issue #273): the toast
            // tells this thread, which waits for that or the toast going away.
            #[cfg(windows)]
            Ok(shown) => {
                let _ = shown.wait_for_response(|r: &notify_rust::NotificationResponse| {
                    if matches!(r, notify_rust::NotificationResponse::Default | notify_rust::NotificationResponse::Action(_)) {
                        log::info!("notification clicked");
                        clicks.click(opens);
                    } else {
                        log::info!("notification gone unclicked: {r:?}");
                    }
                });
            }
            // Elsewhere the click is waited for too, up to [`WAITING_MAX`] notifications at once.
            #[cfg(not(windows))]
            Ok(shown) => {
                use std::sync::atomic::{AtomicUsize, Ordering};
                static WAITING: AtomicUsize = AtomicUsize::new(0);
                if WAITING.fetch_add(1, Ordering::SeqCst) >= WAITING_MAX {
                    WAITING.fetch_sub(1, Ordering::SeqCst);
                    log::info!("notification: {WAITING_MAX} already wait for a click; this one's isn't followed");
                    // Dropped: on a Mac it goes out then, by itself.
                    return;
                }
                shown.wait_for_action(|action| clicks.pressed(opens, action));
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
    clicked: Option<Option<MessageKey>>,
    /// The conversations' notifications answered, oldest first, at most [`ANSWERS_MAX`].
    chats: Vec<(ChatSpot, ChatNoteAction)>,
    /// The buttons pressed on new mail's, the same way.
    mail: Vec<(MessageKey, MailButton)>,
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
    pub(crate) fn clicked(&self, opens: Option<MessageKey>) {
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

    /// The button `what` of a notification about the message `key` pressed: kept, the window woken.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub(super) fn mail_pressed(&self, key: MessageKey, what: MailButton) {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if inner.mail.len() >= ANSWERS_MAX {
            inner.mail.remove(0);
        }
        inner.mail.push((key, what));
        if let Some(ctx) = &inner.wake {
            ctx.request_repaint();
        }
    }

    /// The buttons pressed on new mail's notifications since last asked.
    pub(crate) fn take_mail(&self) -> Vec<(MessageKey, MailButton)> {
        std::mem::take(&mut self.inner.lock().unwrap_or_else(PoisonError::into_inner).mail)
    }

    /// What was done on the conversations' notifications since last asked.
    pub(crate) fn take_chat(&self) -> Vec<(ChatSpot, ChatNoteAction)> {
        std::mem::take(&mut self.inner.lock().unwrap_or_else(PoisonError::into_inner).chats)
    }

    /// The click since last asked, if any.
    pub(crate) fn take(&self) -> Option<Option<MessageKey>> {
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
        let names = |windows, mac| [Chime::Silent, Chime::NewMail, Chime::Reminder, Chime::Call].map(|c| c.name_on(windows, mac));
        let mac = Some("NSUserNotificationDefaultSoundName");
        assert_eq!(names(true, false), [None, Some("Mail"), Some("Reminder"), Some("Call")]);
        assert_eq!(names(false, true), [None, mac, mac, mac]);
        assert_eq!(names(false, false), [None, Some("message-new-email"), Some("alarm-clock-elapsed"), Some("phone-incoming-call")]);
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
    #[cfg(not(windows))]
    #[test]
    fn each_button_does_its_own() {
        let c = Clicks::default();
        for action in ["default", "reply", "read", "__closed", "other"] {
            c.pressed(Target::Chat(spot("a:r1"), None), action);
        }
        let done: Vec<ChatNoteAction> = c.take_chat().into_iter().map(|(_, what)| what).collect();
        assert_eq!(done, [ChatNoteAction::Open, ChatNoteAction::Reply, ChatNoteAction::Read]);
        c.pressed(Target::Message(None), "reply");
        assert!(c.take_chat().is_empty() && c.take().is_none());
        c.pressed(Target::Message(None), "default");
        assert_eq!(c.take(), Some(None));
    }

    /// A click is kept until it's taken, once; the latest of two before then.
    #[test]
    fn a_click_is_taken_once() {
        let c = Clicks::default();
        assert_eq!(c.take(), None);
        let key = |uid| MessageKey { account: "a".into(), folder: "INBOX".into(), validity: 1, uid };
        c.clicked(Some(key(1)));
        c.clone().clicked(Some(key(2)));
        assert_eq!(c.take(), Some(Some(key(2))));
        assert_eq!(c.take(), None);
        c.clicked(None);
        assert_eq!(c.take(), Some(None));
    }
}
