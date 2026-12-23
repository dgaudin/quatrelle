// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the desktop is told of Webex's new messages, as the engine decides ([`announce`]), and the way
//! from a notification to its message ([`go_to`]). Webex's spaces are opened at their last messages, never
//! at one of them: the message is looked for among those by the screen, as one a quote leads to.
//!
//! What is hostile here: a name and a line are the sender's: the engine put them on one line and cut them;
//! a name is cut again so that "External" after it always shows.

use quatrelle_engine::{ChatService, Session, TeamsAnnouncement};

use crate::panes::conversations::{self, ConversationsUi, Reading};
use crate::{ChatSpot, Services, widgets};

/// The most characters of a sender's name in a notification's title: the mark after it always shows, even
/// where the desktop cuts a long title.
const SENDER_CHARS: usize = 24;

/// Webex's new messages the engine announces, as desktop notifications. Called every wake, the engine told
/// first whether the window is looked at (`away`: nobody looks at the module), which tells the worker
/// whether the open space is on screen; and the window wakes again when the next one held is due.
pub(crate) fn announce(s: &mut Session, c: &mut ConversationsUi, services: &mut dyn Services, ctx: &egui::Context, away: bool) {
    s.webex_focus(conversations::looked_at(ctx, away));
    let_go(s, c);
    let own = s.prefs.chat_notify(ChatService::Webex);
    for a in s.take_webex_announcements() {
        tell(services, if own.text { a } else { conversations::without_words(a) }, own.sound);
    }
    if let Some(due) = s.webex_next_announcement() {
        ctx.request_repaint_after(conversations::repaint_in(due, s.clock.now));
    }
}

/// One notification: about its message, with its buttons.
pub(crate) fn tell(services: &mut dyn Services, a: TeamsAnnouncement, sound: bool) {
    let about = ChatSpot { service: ChatService::Webex, chat: a.chat.clone(), message: a.message.clone(), thread: None };
    services.notify_chat(&title_of(&a), &conversations::body_of(&a), &about, conversations::buttons(&about).as_ref(), sound);
}

/// A notification's title: who wrote, "(External)" after someone from outside, whether it names the user,
/// and in which space (a group's name); "Webex" for the summary of a burst.
pub(crate) fn title_of(a: &TeamsAnnouncement) -> String {
    let service = || tl!("Webex").to_string();
    if a.chats > 1 {
        return service();
    }
    let name = widgets::shorten(&a.sender, SENDER_CHARS);
    let who = if a.external { tf!("{name} (External)", name = name) } else { name };
    let who = who.trim();
    if who.is_empty() {
        return a.chat_name.clone().unwrap_or_else(service);
    }
    match (&a.chat_name, a.mentioned) {
        (Some(chat), true) => tf!("{sender} mentioned you in {chat}", sender = who, chat = chat),
        (None, true) => tf!("{sender} mentioned you", sender = who),
        (Some(chat), false) => tf!("{sender} in {chat}", sender = who, chat = chat),
        (None, false) => who.to_string(),
    }
}

/// The space `chat`, just opened, is to be shown at `message`: scrolled to and tinted a moment once its last
/// messages hold it. They don't (it was deleted, or many came since): the newest are shown, as ever.
pub(crate) fn go_to(c: &mut ConversationsUi, chat: &str, message: &str) {
    if c.reading.hosted_for.as_deref() != Some(chat) {
        // What was being done with the last one's messages doesn't hold.
        c.reading = Reading { hosted_for: Some(chat.to_string()), ..Reading::default() };
        c.viewing = None;
    }
    c.reading.quote_target = Some(message.to_string());
    // Again, when it is the same one; and its last messages are read again from here.
    c.reading.opening_for = None;
    c.reading.older_asked = None;
}

/// A message to go to that the last ones don't hold is let go once older ones are asked for: found among
/// those later, it would take the screen from what is being read.
fn let_go(s: &Session, c: &mut ConversationsUi) {
    let w = &s.webex_chats;
    let here = w.open.is_some() && c.reading.hosted_for == w.open;
    if here && c.reading.older_asked.is_some() && c.reading.quote_target.as_deref().is_some_and(|m| w.message(m).is_none()) {
        c.reading.quote_target = None;
    }
}
