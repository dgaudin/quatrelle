// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! New mail on the desktop: one notification for what came together, with buttons when it is about
//! one message and says which; what is pressed on it, done to that message
//! (`mail.fromNotification`); and the notifications taken back once their mail is read.

use quatrelle_engine::{MailButton, Told};

use super::*;

/// A button's words: Quatrelle's, never the sender's.
pub(crate) fn mail_button_words(b: MailButton) -> &'static str {
    match b {
        MailButton::Read => tl!("Mark as read"),
        MailButton::Delete => tl!("Delete"),
        MailButton::Flag => crate::i18n::tc("notification", "Flag"),
    }
}

/// A notification's text, which a stranger wrote most of: on one line, nothing in it that turns
/// the text around or that a desktop refuses (a NUL costs the whole notification), and no longer
/// than one shows.
pub(super) fn said(text: &str) -> String {
    quatrelle_engine::model::pim::teams::short_line(text, 300)
}

impl MailApp {
    /// The buttons of a notification about this message alone, as chosen in the options, where
    /// it can be acted on ([`quatrelle_engine::Session::told_buttons`]).
    pub(super) fn note_buttons(&mut self, told: &Told) -> Vec<(MailButton, String)> {
        self.session.told_buttons(told).into_iter().map(|b| (b, mail_button_words(b).to_string())).collect()
    }

    /// `note` shown on the desktop.
    pub(super) fn show_mail_note(&mut self, note: &MailNote) {
        self.ui.mail_noted_of.extend(note.opens.iter().map(|told| told.key.account.clone()));
        self.services.notify_mail(note);
    }

    /// New mail's notification, and those shown before taken back once what they told is read.
    pub(super) fn announce_mail(&mut self, ctx: &egui::Context) {
        // An account taken off since: its notifications name mail that isn't here, by an id
        // another account can be given.
        let gone: Vec<String> = self.ui.mail_noted_of.iter().filter(|a| self.session.account(a).is_none()).cloned().collect();
        for account in gone {
            self.ui.mail_noted_of.remove(&account);
            self.services.withdraw_mail_of(&account);
        }
        let news = self.session.take_new_mail();
        if !news.is_empty() {
            // Issue #4: the system keeps its notifications (Windows, in its history): one for an
            // account kept online only names neither sender nor subject.
            let private = news.iter().any(|m| self.session.account(&m.key.account).is_some_and(|a| a.config.keeps_online()));
            let (title, body) = match news.as_slice() {
                _ if private => (
                    if news.len() == 1 { tl!("New message").to_string() } else { tf!("{n} new messages", n = news.len()) },
                    tl!("Open Quatrelle to read it.").to_string(),
                ),
                [m] if !self.session.prefs.notifying.mail_text => (m.from.display().to_string(), tl!("New message").to_string()),
                [m] => (m.from.display().to_string(), if m.subject.is_empty() { tl!("(no subject)").to_string() } else { m.subject.clone() }),
                many => {
                    let mut who: Vec<&str> = Vec::new();
                    for m in many.iter().rev() {
                        let n = m.from.display();
                        if !who.contains(&n) {
                            who.push(n);
                        }
                    }
                    let names = match who.as_slice() {
                        [a] => (*a).to_string(),
                        [a, b] => tf!("{a} and {b}", a = a, b = b),
                        [a, b, ..] => tf!("{a}, {b} and others", a = a, b = b),
                        [] => String::new(),
                    };
                    (tf!("{n} new messages", n = many.len()), tf!("From {names}", names = names))
                }
            };
            // Only the system notification and the title's unread count announce mail. No
            // RequestUserAttention: Windows keeps that highlight on the taskbar until focus returns.
            // Clicked, it shows the newest of them (issue #273). With the system's new mail sound
            // unless that's turned off (issue #308). Buttons only where what they'd act on is shown:
            // one message, and which.
            let buttons = match news.as_slice() {
                [m] if !private => self.note_buttons(&Told::of(m)),
                _ => Vec::new(),
            };
            self.show_mail_note(&MailNote {
                title: said(&title),
                body: said(&body),
                opens: news.iter().max_by_key(|m| m.date).map(Told::of),
                buttons,
                sound: self.session.prefs.notify_sound,
            });
            self.ui.mail_noted.extend(news.iter().map(|m| m.key.clone()));
            let excess = self.ui.mail_noted.len().saturating_sub(200);
            self.ui.mail_noted.drain(..excess);
        }
        // The new-mail notifications go once the mail they announced is read (here or
        // elsewhere), deleted or moved away: a dock counts the notifications left up.
        if !self.ui.mail_noted.is_empty() {
            let now = ctx.input(|i| i.time);
            if now - self.ui.mail_checked >= 1.0 {
                self.ui.mail_checked = now;
                if !self.session.still_unread(&self.ui.mail_noted) {
                    self.ui.mail_noted.clear();
                    self.services.withdraw_mail();
                }
            }
        }
    }

    /// Every wake: the buttons pressed on new-mail notifications since the last. The window stays
    /// where it is; what couldn't be done is said in it, and on the desktop too when nobody is
    /// looking at it.
    pub(crate) fn mail_notices(&mut self, ctx: &egui::Context) {
        for (told, what) in self.services.take_mail_answers() {
            ctx.request_repaint();
            let Err(e) = self.session.run("mail.fromNotification", &told.params(json!({"action": what.code()}))) else { continue };
            let said = e.to_string();
            if self.ui.put_away || !ctx.input(|i| i.focused) {
                self.services.notify(tl!("Nothing was done"), &crate::i18n::error(&said));
            }
            self.session.notice(said, true);
        }
    }
}
