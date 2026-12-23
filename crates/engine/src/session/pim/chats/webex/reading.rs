// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The list as filtered, the space opened, its older messages, and how far it is read, which this
//! computer alone knows: Webex says nothing of it. Partly written: the list and the space opened are.

use quatrelle_model::pim::teams::Sender;
use quatrelle_model::pim::webex::{Mark, is_internal};

use super::super::actions::shows;
use super::*;

/// What `reading.rs` keeps.
#[derive(Default)]
pub(super) struct Reading {}

impl Session {
    /// The rows the list shows: those of the filter chosen ([`WebexChats::filter`]), in their order.
    pub fn webex_listed(&self) -> Vec<&ChatRow> {
        let filter = self.webex_chats.filter;
        self.webex_chats.rows.iter().filter(|r| shows(filter, r)).collect()
    }

    /// `chat` (a listed space, or none) on screen: its window filled again by the worker.
    pub(crate) fn webex_show(&mut self, chat: Option<String>) {
        let c = &mut self.webex_chats;
        (c.newer_left_out, c.more_before, c.unread_kept, c.may_write) = (false, false, None, MayWrite::default());
        (c.window, c.members, c.outgoing) = Default::default();
        c.open.clone_from(&chat);
        let focused = !c.background;
        self.push_job(Job::WebexChat { job: webex::Job::Open { chat, focused } });
    }

    /// The page before the open space's window asked for, unless it was asked already.
    pub(crate) fn webex_older(&mut self) -> Result<bool, CmdError> {
        Err(not_yet())
    }

    /// Whether the window has the focus, as it says each frame.
    pub fn webex_focus(&mut self, focused: bool) {
        self.webex_chats.background = !focused;
    }

    /// `chat` read as far as `mark` says.
    pub(crate) fn webex_mark(&mut self, _chat: &str, _mark: Mark) -> Result<(), CmdError> {
        Err(not_yet())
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
