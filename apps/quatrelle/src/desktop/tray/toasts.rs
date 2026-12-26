// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Windows' notifications (toasts), with their buttons: a new message's Mark as read, Delete and
//! Flag, a conversation's Reply and Mark as read.
//!
//! Straight over WinRT ([Windows.UI.Notifications]), which the `windows` crate offers in safe
//! functions: only its Win32 half is `unsafe`. Each toast is kept here with what it is about,
//! under a tag of its own, while it's on the screen and then in the notification center: pressed
//! there an hour later, its button still finds its own message. What's pressed comes on a thread
//! of Windows', which leaves it for the window.
//!
//! What is hostile: the text is a stranger's. It goes into the toast's XML through its document
//! object, never as markup, without the characters XML refuses (one of them costs the whole
//! notification); the buttons and what they answer are Quatrelle's. While the computer is locked, or
//! not known to be unlocked, a new message has no buttons, and one pressed does nothing
//! ([`super::locked`]).
//!
//! They leave the notification center as Quatrelle closes, and a new message's once it's read:
//! Windows hands a click on one of an application that isn't running to nobody.
//!
//! [Windows.UI.Notifications]: https://learn.microsoft.com/uwp/api/windows.ui.notifications

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use windows::Data::Xml::Dom::{XmlDocument, XmlElement};
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastActivatedEventArgs, ToastDismissalReason, ToastNotification, ToastNotificationManager};
use windows::core::{HSTRING, IInspectable, Interface, h};

use super::notified::{Chime, Clicks, Target};
use super::on_their_way::OnTheirWay;
use crate::desktop::{Desktop, off_thread};
use crate::toast;

/// The most kept at once: past it the oldest is taken back.
const UP_MAX: usize = 50;
/// Their group in the notification center, where a tag is looked for.
const GROUP: &str = "quatrelle";
/// Windows PowerShell's id, which every Windows knows: a copy nothing has made known shows its
/// notifications under it. Pressed, they answer PowerShell, so they have no buttons.
const POWERSHELL: &str = r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe";

/// The toasts up; dropped with the window, they go with it.
#[derive(Default)]
pub(crate) struct Toasts(Shared);

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Kept>>);

#[derive(Default)]
struct Kept {
    up: Vec<Up>,
    leaving: OnTheirWay,
}

struct Up {
    tag: String,
    /// The app id it's shown under.
    app: &'static str,
    /// Kept: it's what tells of a click.
    _toast: ToastNotification,
    about: Target,
}

/// [`super::notified::show`] for any [`Target`], off the window's thread.
pub(crate) fn show_for(d: &Desktop, title: &str, body: &str, about: Target, chime: Chime) {
    let (me, clicks, portable) = (d.toasts.0.clone(), d.clicks.clone(), d.portable);
    let (title, body) = (title.to_string(), body.to_string());
    let number = me.leaves(&about);
    let shown = d.toasts.0.clone();
    let started = off_thread(std::thread::Builder::new().name("notify".into()), "notification", move || {
        // Named after its app id. A portable copy writes nothing to the registry: it uses an
        // installed Quatrelle's.
        let named = if portable { toast::installed() } else { toast::registered() };
        if let Err(e) = me.show(named, &title, &body, about, number, chime, &clicks) {
            log::warn!("notification: {e}");
        }
        me.held().leaving.comes(number);
    });
    if !started {
        shown.held().leaving.comes(number);
    }
}

impl Toasts {
    /// Take back the new messages': their mail is read.
    pub(crate) fn withdraw_mail(&self) {
        self.withdraw(|mail| mail.is_some());
    }

    /// Take back those about this account's mail.
    pub(crate) fn withdraw_mail_of(&self, account: &str) {
        self.withdraw(|mail| mail == Some(account));
    }

    fn withdraw(&self, which: impl Fn(Option<&str>) -> bool) {
        let gone = self.0.not_wanted(which);
        if !gone.is_empty() {
            off_thread(std::thread::Builder::new().name("notify-close".into()), "notification", move || take_back(&gone));
        }
    }
}

impl Drop for Toasts {
    /// A second at most: Quatrelle is closing.
    fn drop(&mut self) {
        let up = self.0.not_wanted(|_| true);
        if up.is_empty() && !self.0.held().leaving.any() {
            return;
        }
        let me = self.0.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let closing = off_thread(std::thread::Builder::new().name("notify-close".into()), "notification", move || {
            take_back(&up);
            // Those on their way are taken back by the thread that shows each.
            for _ in 0..50 {
                if !me.held().leaving.any() {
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

/// Out of the screen and of the notification center.
fn take_back(up: &[Up]) {
    for u in up {
        remove(&u.tag, u.app);
    }
}

fn remove(tag: &str, app: &str) {
    let gone = ToastNotificationManager::History()
        .and_then(|all| all.RemoveGroupedTagWithId(&HSTRING::from(tag), &HSTRING::from(GROUP), &HSTRING::from(app)));
    if let Err(e) = gone {
        log::info!("notification not taken back: {e}");
    }
}

/// What Windows calls back with runs here: a panic must not go through its code.
fn guarded(f: impl FnOnce()) {
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).is_err() {
        log::error!("notification: its answer couldn't be read");
    }
}

impl Shared {
    fn held(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The toast `tag` names, no longer kept.
    fn take(&self, tag: &str) -> Option<Up> {
        let mut kept = self.held();
        let at = kept.up.iter().position(|u| u.tag == tag)?;
        Some(kept.up.remove(at))
    }

    fn leaves(&self, about: &Target) -> u64 {
        self.held().leaving.leaves(about.mail_of().map(str::to_string))
    }

    /// Those `which` says, by the account whose mail they're about, aren't wanted: kept no more,
    /// and given back to be taken from the screen.
    fn not_wanted(&self, which: impl Fn(Option<&str>) -> bool) -> Vec<Up> {
        let mut kept = self.held();
        kept.leaving.take_back(&which);
        let (gone, stay) = std::mem::take(&mut kept.up).into_iter().partition(|u| which(u.about.mail_of()));
        kept.up = stay;
        gone
    }

    /// Show it, `number` among those on their way.
    #[allow(clippy::too_many_arguments)]
    fn show(&self, named: bool, title: &str, body: &str, about: Target, number: u64, chime: Chime, clicks: &Clicks) -> windows::core::Result<()> {
        let buttons = if named { about.buttons(super::locked::locked) } else { Vec::new() };
        let toast = ToastNotification::CreateToastNotification(&document(title, body, &buttons, chime)?)?;
        // One tag each, another run's too: a toast takes the place of one of the same tag.
        static SHOWN: AtomicU64 = AtomicU64::new(0);
        let tag = format!("{:x}-{:x}", std::process::id(), SHOWN.fetch_add(1, Ordering::Relaxed));
        toast.SetTag(&HSTRING::from(&tag))?;
        toast.SetGroup(&HSTRING::from(GROUP))?;
        let (me, clicks, mine) = (self.clone(), clicks.clone(), tag.clone());
        toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, args| {
            guarded(|| {
                let Some(up) = me.take(&mine) else { return };
                // Nothing said: the notification itself was clicked.
                let said = args.as_ref().and_then(|a| a.cast::<ToastActivatedEventArgs>().ok()?.Arguments().ok()).map(|a| a.to_string());
                let action = said.filter(|a| !a.is_empty()).unwrap_or_else(|| "default".into());
                clicks.pressed(up.about, &action, super::locked::locked);
            });
            Ok(())
        }))?;
        let (me, mine) = (self.clone(), tag.clone());
        toast.Dismissed(&TypedEventHandler::new(move |_, args: windows::core::Ref<'_, windows::UI::Notifications::ToastDismissedEventArgs>| {
            // Its time on the screen over, it waits in the notification center.
            guarded(|| {
                if args.as_ref().and_then(|a| a.Reason().ok()) != Some(ToastDismissalReason::TimedOut) {
                    drop(me.take(&mine));
                }
            });
            Ok(())
        }))?;
        let app = if named { toast::APP_ID } else { POWERSHELL };
        let past: Vec<Up> = {
            let mut kept = self.held();
            // Taken back while it was on its way: not shown.
            if !kept.leaving.comes(number) {
                return Ok(());
            }
            kept.up.push(Up { tag: tag.clone(), app, _toast: toast.clone(), about });
            let excess = kept.up.len().saturating_sub(UP_MAX);
            kept.up.drain(..excess).collect()
        };
        take_back(&past);
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app))
            .and_then(|n| n.Show(&toast))
            .inspect_err(|_| drop(self.take(&tag)))?;
        // Taken back, or answered, as it was shown: it isn't left up.
        if !self.held().up.iter().any(|u| u.tag == tag) {
            remove(&tag, app);
        }
        Ok(())
    }
}

/// The toast's document ([toast schema]): the title, the text, the sound, and a button for each of
/// `buttons` (what it answers, its words).
///
/// [toast schema]: https://learn.microsoft.com/uwp/schemas/tiles/toastschema/schema-root
fn document(title: &str, body: &str, buttons: &[(&'static str, String)], chime: Chime) -> windows::core::Result<XmlDocument> {
    let doc = XmlDocument::new()?;
    let element = |name: &HSTRING, attributes: &[(&HSTRING, &str)]| -> windows::core::Result<XmlElement> {
        let e = doc.CreateElement(name)?;
        for (k, v) in attributes {
            e.SetAttribute(k, &HSTRING::from(*v))?;
        }
        Ok(e)
    };
    let binding = element(h!("binding"), &[(h!("template"), "ToastGeneric")])?;
    for text in [title, body] {
        let e = element(h!("text"), &[])?;
        e.SetInnerText(&HSTRING::from(plain(text)))?;
        binding.AppendChild(&e)?;
    }
    let visual = element(h!("visual"), &[])?;
    visual.AppendChild(&binding)?;
    let toast = element(h!("toast"), &[])?;
    toast.AppendChild(&visual)?;
    if !buttons.is_empty() {
        let actions = element(h!("actions"), &[])?;
        for (answer, words) in buttons {
            actions.AppendChild(&element(h!("action"), &[(h!("content"), &plain(words)), (h!("arguments"), answer)])?)?;
        }
        toast.AppendChild(&actions)?;
    }
    toast.AppendChild(&match chime.toast_sound() {
        Some(event) => element(h!("audio"), &[(h!("src"), event)])?,
        None => element(h!("audio"), &[(h!("silent"), "true")])?,
    })?;
    doc.AppendChild(&toast)?;
    Ok(doc)
}

/// A text without what XML 1.0 has no way to write: the control characters but the line's end.
fn plain(text: &str) -> String {
    text.chars().filter(|c| *c == '\n' || !c.is_control() && !matches!(c, '\u{fffe}' | '\u{ffff}')).collect()
}

#[cfg(test)]
#[path = "toasts/tests.rs"]
mod tests;
