// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The list as filtered, the space opened, its messages, its older ones, and how far it is read, which
//! this computer alone knows: Webex says nothing of it.
//!
//! The mark is the worker's, in its copy: it counts the messages from others after it, and a row says how
//! many. What moves it from here:
//!
//! * The open space, on screen (the Webex module, in a window with the focus) and its last messages
//!   there (scrolled to its end), is read up to the last of them, once for each last message. A window
//!   that stops short of the newest (gone far back), or that waits for them still, marks nothing.
//! * The user's own word ([`Session::webex_mark`]), shown at once. Marked unread, the open space stays so
//!   on screen, whatever comes, until it is opened again.

use quatrelle_model::pim::teams::{OUTBOX_CHAT_MAX, OutState, Requote, Sender, WINDOW_MAX};
use quatrelle_model::pim::webex::{First, Mark, is_internal, webex_id_ok};

use super::super::actions::shows;
use super::super::talk::put_in;
use super::*;

/// What `reading.rs` keeps.
#[derive(Default)]
pub(super) struct Reading {
    /// The open space's newest messages were said since it was opened.
    fresh: bool,
    /// Its older messages were asked for: past the window's bound, the newest go.
    scrolled_back: bool,
    /// The page last asked for (its `before`): asked once.
    pub(super) asked_before: Option<i64>,
    /// The last message it was marked read up to from here.
    marked: Option<String>,
    /// The rows of the list on screen, by their spaces' ids, as the worker was last told.
    pub(super) rows_shown: Vec<String>,
    /// The space whose last messages were on screen when that was last noted: its news waiting are forgotten
    /// once, as it comes.
    pub(super) looked: Option<String>,
    /// The worker was last told that the open space is looked at.
    told_looked: bool,
    /// Everything going out, in every space, as the worker last said; whether it did since it was started;
    /// and for whom the first messages among it are.
    pub(super) outbox: Vec<Outgoing>,
    pub(super) told_outbox: bool,
    pub(super) firsts: Vec<First>,
    /// The space a new conversation was made in, for the window once.
    pub(super) started: Option<String>,
}

/// A message's place in the window: by creation, then by id.
fn place(m: &ChatMessage) -> (i64, String) {
    (m.created, m.id.clone())
}

impl WebexChats {
    /// The open space's messages going out, from everything that is: what the worker lists, then what it
    /// was handed since; and those no row leads to.
    pub(super) fn remake_outgoing(&mut self) {
        let open = self.open.as_deref();
        let all = || self.reading.outbox.iter().chain(self.writing.handed());
        let outgoing = all().filter(|o| Some(o.chat.as_str()) == open).take(OUTBOX_CHAT_MAX).cloned().collect();
        let listed: std::collections::HashSet<&str> = self.rows.iter().map(|r| r.id.as_str()).collect();
        let adrift = all().filter(|o| !listed.contains(o.chat.as_str())).take(OUTBOX_CHAT_MAX).cloned().collect();
        (self.outgoing, self.adrift) = (outgoing, adrift);
    }

    /// An edit or a deletion reaches the quotes of the message.
    fn requote(&mut self, messages: &[ChatMessage]) {
        let requote = Requote::of(messages);
        if !requote.is_empty() {
            self.window.iter_mut().for_each(|w| {
                requote.apply(w);
            });
        }
    }
}

impl Session {
    /// The rows the list shows: those of the filter chosen ([`WebexChats::filter`]), in their order.
    pub fn webex_listed(&self) -> Vec<&ChatRow> {
        let filter = self.webex_chats.filter;
        self.webex_chats.rows.iter().filter(|r| shows(filter, r)).collect()
    }

    /// The spaces, but for the open one, where something written wasn't sent, or isn't known to be: each
    /// with how many. Opened, they say what and why.
    pub fn webex_not_sent_in(&self) -> Vec<(&ChatRow, usize)> {
        let c = &self.webex_chats;
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for o in c.reading.outbox.iter().chain(c.writing.handed()).filter(|o| matches!(o.state, OutState::NotSent { .. })) {
            let n = counts.entry(o.chat.as_str()).or_default();
            *n = n.saturating_add(1);
        }
        let elsewhere = c.rows.iter().filter(|r| c.open.as_deref() != Some(r.id.as_str()));
        elsewhere.filter_map(|r| counts.get(r.id.as_str()).map(|n| (r, *n))).collect()
    }

    /// Refused when `chat` isn't a space of the list.
    pub(super) fn webex_listed_one(&self, chat: &str) -> Result<(), CmdError> {
        self.webex_chats.row(chat).map(|_| ()).ok_or_else(|| CmdError::Params("that conversation isn't listed".into()))
    }

    /// `chat` (a listed space, or none) on screen: its window filled again by the worker, the one open
    /// already too.
    pub(crate) fn webex_show(&mut self, chat: Option<String>) {
        let c = &mut self.webex_chats;
        (c.newer_left_out, c.more_before, c.unread_kept, c.may_write) = (false, false, None, MayWrite::default());
        (c.window, c.members, c.previews) = Default::default();
        let r = &mut c.reading;
        (r.fresh, r.scrolled_back, r.asked_before, r.marked, r.told_looked) = (false, false, None, None, !c.background);
        c.open = chat;
        c.remake_outgoing();
        self.webex_tell_open();
        self.webex_came_on_screen();
    }

    /// The worker told which space is open, and whether it is looked at.
    pub(super) fn webex_tell_open(&mut self) {
        let (chat, focused) = (self.webex_chats.open.clone(), self.webex_chats.reading.told_looked);
        self.push_job(Job::WebexChat { job: webex::Job::Open { chat, focused } });
    }

    /// The rows of the list on screen, as the window last said: the worker reads who is in those nobody
    /// checked.
    pub fn webex_rows_shown(&self) -> &[String] {
        &self.webex_chats.reading.rows_shown
    }

    /// The rows on screen are these now; the worker is told when they are others. Whether it was.
    pub(crate) fn webex_show_rows(&mut self, chats: Vec<String>) -> bool {
        if self.webex_chats.reading.rows_shown == chats {
            return false;
        }
        self.webex_chats.reading.rows_shown = chats;
        self.webex_tell_rows();
        true
    }

    /// The worker told which rows are on screen.
    pub(super) fn webex_tell_rows(&mut self) {
        let chats = self.webex_chats.reading.rows_shown.clone();
        self.push_job(Job::WebexChat { job: webex::Job::Shown { chats } });
    }

    /// The page before the open space's window asked for, unless it was asked already or there is none.
    pub(crate) fn webex_older(&mut self) -> Result<bool, CmdError> {
        let c = &mut self.webex_chats;
        let chat = c.open.clone().ok_or_else(|| CmdError::Disabled("open a conversation first".into()))?;
        let Some(before) = c.window.front().map(|m| m.created).filter(|b| c.more_before && c.reading.asked_before != Some(*b)) else {
            return Ok(false);
        };
        (c.reading.asked_before, c.reading.scrolled_back) = (Some(before), true);
        self.push_job(Job::WebexChat { job: webex::Job::Older { chat, before } });
        Ok(true)
    }

    /// Whether `chat` is on screen, looked at: open in the Webex module, in a window with the focus.
    pub(super) fn webex_on_screen(&self, chat: &str) -> bool {
        self.module == Module::Webex && !self.webex_chats.background && self.webex_chats.open.as_deref() == Some(chat)
    }

    /// Whether `chat`'s last messages are looked at: it is on screen, and neither scrolled up nor gone far
    /// back. They are then read, not announced.
    pub(super) fn webex_seen(&self, chat: &str) -> bool {
        self.webex_on_screen(chat) && self.webex_chats.end.of(chat) && !self.webex_chats.newer_left_out
    }

    /// Whether the window has the focus, as it says each frame. The open space come on screen is read;
    /// the worker, which asks for its messages more often while it is looked at, is told when that
    /// changes, whether the window lost the focus or shows another module.
    pub fn webex_focus(&mut self, focused: bool) {
        self.webex_chats.background = !focused;
        self.webex_chats.unmute_due(self.clock.now);
        let Some(looked) = self.webex_chats.open.as_deref().map(|o| self.webex_on_screen(o)) else { return self.webex_came_on_screen() };
        if self.webex_chats.reading.told_looked != looked {
            self.webex_chats.reading.told_looked = looked;
            self.webex_tell_open();
        }
        self.webex_came_on_screen();
    }

    /// The space whose last messages are on screen noted: its news waiting aren't announced once they come
    /// there, and it is read.
    pub(super) fn webex_came_on_screen(&mut self) {
        let on = self.webex_chats.open.as_deref().filter(|o| self.webex_seen(o));
        if on != self.webex_chats.reading.looked.as_deref() {
            let on = on.map(str::to_string);
            if let Some(chat) = &on {
                self.webex_chats.announcer.forget(chat);
            }
            self.webex_chats.reading.looked = on;
        }
        self.webex_mark_window_read();
    }

    /// The open space marked read up to its window's last message, when that is on screen and there are
    /// messages unread. Its row stays as it is until the worker says it's read.
    fn webex_mark_window_read(&mut self) {
        let c = &self.webex_chats;
        let Some(chat) = c.open.as_deref().filter(|o| self.webex_seen(o)) else { return };
        if !c.reading.fresh || c.unread_kept.as_deref() == Some(chat) || !c.row(chat).is_some_and(|r| r.unread > 0) {
            return;
        }
        let Some(last) = c.window.back().map(|m| m.id.as_str()).filter(|last| c.reading.marked.as_deref() != Some(last)) else { return };
        let (chat, last) = (chat.to_string(), last.to_string());
        self.webex_chats.reading.marked = Some(last.clone());
        self.push_job(Job::WebexChat { job: webex::Job::Mark { chat, mark: Mark::UpTo(last) } });
    }

    /// `chat` (a listed space) read as far as `mark` says, by the user's word: shown at once, but for how
    /// many are left after a message, which the worker counts.
    pub(crate) fn webex_mark(&mut self, chat: &str, mark: Mark) -> Result<(), CmdError> {
        self.webex_listed_one(chat)?;
        let c = &mut self.webex_chats;
        let open = c.open.as_deref() == Some(chat);
        let row = c.rows.iter_mut().find(|r| r.id == chat);
        match (&mark, row) {
            (Mark::All, Some(r)) => {
                r.unread = 0;
                c.announcer.forget(chat);
                c.unread_kept.take_if(|kept| kept == chat);
            }
            (Mark::Unread, Some(r)) => {
                r.unread = r.unread.max(1);
                if open {
                    c.unread_kept = Some(chat.to_string());
                }
            }
            _ => {}
        }
        self.push_job(Job::WebexChat { job: webex::Job::Mark { chat: chat.to_string(), mark } });
        Ok(())
    }

    /// Messages of a space, taken when it is the open one: its newest (`fresh`), or older ones it was
    /// asked for since it was opened (others would leave a gap before the window). `older`: there are some
    /// before them.
    pub(super) fn webex_messages(&mut self, chat: &str, messages: Vec<ChatMessage>, fresh: bool, older: bool) {
        let c = &mut self.webex_chats;
        if c.open.as_deref() != Some(chat) || !(fresh || c.reading.fresh && c.reading.scrolled_back) {
            return;
        }
        let mut page: Vec<ChatMessage> = messages.into_iter().filter(|m| m.chat == chat && webex_id_ok(&m.id)).collect();
        page.drain(..page.len().saturating_sub(WINDOW_MAX));
        c.requote(&page);
        c.reading.fresh |= fresh;
        let first = page.iter().map(place).min();
        let before = c.window.front().map(place).into_iter().chain(first.clone()).min();
        let nothing_before = first.is_none() && (!fresh || c.window.is_empty());
        put_in(&mut c.window, &mut c.newer_left_out, c.reading.scrolled_back, chat, page, !fresh);
        let front = c.window.front().map(place);
        if front > before {
            // The oldest went, for the window's bound.
            c.more_before = true;
        } else if nothing_before || front.is_some() && front == first {
            c.more_before = older;
        }
        self.webex_came_on_screen();
    }

    /// Messages of a space as they are now: those the window has are replaced, none is added.
    pub(super) fn webex_changed(&mut self, chat: &str, messages: Vec<ChatMessage>) {
        let c = &mut self.webex_chats;
        if c.open.as_deref() != Some(chat) {
            return;
        }
        let messages: Vec<ChatMessage> = messages.into_iter().filter(|m| m.chat == chat).take(WINDOW_MAX).collect();
        c.requote(&messages);
        for m in messages {
            let Some(w) = c.window.iter_mut().find(|w| w.id == m.id) else { continue };
            // A message deleted may say no more than when: who wrote it, and where it was, stay.
            let sender = if m.sender == Sender::Nobody { w.sender.clone() } else { m.sender.clone() };
            *w = ChatMessage { created: w.created, sender, ..m.in_place_of(w) };
        }
    }

    /// The number of unread messages over the module's button.
    pub fn webex_badge(&self) -> Option<String> {
        let n = self.webex_chats.rows.iter().fold(0u64, |n, r| n.saturating_add(u64::from(r.unread)));
        match n {
            0 => None,
            1..=99 => Some(n.to_string()),
            _ => Some("99+".into()),
        }
    }

    /// Whether message `m` of the open space is from someone outside the user's organisation; none for
    /// one nobody wrote, and while its members aren't known (the screen says who wrote by their address
    /// then).
    pub fn webex_outsider(&self, m: &ChatMessage) -> Option<bool> {
        let members = &self.webex_chats.members;
        let Sender::User { id, .. } = &m.sender else { return None };
        if members.is_empty() {
            return None;
        }
        // One who left isn't among them: nothing says they were of the organisation.
        let known = members.get(id).filter(|member| member.user_id == *id);
        Some(!known.is_some_and(|member| is_internal(member, &self.prefs.webex_chat.me.org)))
    }
}
