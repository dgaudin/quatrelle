// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A Teams meeting as an agent's question says it: which appointment, and who comes in to it without
//! waiting in its lobby and who presents, each choice in words; what isn't chosen is said to be the
//! organisation's to decide.

use quatrelle_model::pim::teams::MeetingAccess;

use super::*;

impl<'a> Asking<'a> {
    /// `event.teamsMeeting`: a meeting made, let go, or who comes in to one read or changed.
    pub(super) fn meeting(&mut self) {
        match (self.v.get("add"), self.v.get("remove"), self.v.get("access")) {
            (Some(add), None, None) => self.making(add),
            (None, Some(left), None) => self.removing(left),
            (None, None, Some(access)) => self.changing(access),
            _ => self.unknown("`add`, `remove`, `access`"),
        }
        self.account();
    }

    /// Both choices, one not made said as the organisation's to decide.
    fn who_comes_in(&mut self, access: MeetingAccess) {
        self.say(Said::Lobby(access.lobby));
        self.say(Said::Presenters(access.presenters));
    }

    fn event(&mut self, title: &str, start: i64) {
        self.say(Said::Meeting { name: one_line(title), start });
    }

    /// A meeting to make for an appointment; its end, and whether it lasts all day, are left to the params.
    fn making(&mut self, add: &Value) {
        match crate::cmd::meeting_given(self.s, add) {
            Some((name, start)) => self.event(&name, start),
            None => self.unknown("`summary`, `start`"),
        }
        let (account, calendar) = (p::str(add, "account").unwrap_or_default(), p::str(add, "calendar").unwrap_or_default());
        match self.s.pim.get(account).and_then(|p| p.calendars.iter().find(|c| c.id == calendar)) {
            Some(c) => {
                let of = self.s.account(account).map(|a| a.config.email.as_str()).unwrap_or(account);
                self.say(Said::Calendar { name: one_line(&c.name), account: short_line(of, MAX_NAME) });
            }
            None => self.unknown("`account`, `calendar`"),
        }
        match crate::cmd::meeting_access_given(add.get("access").unwrap_or(&Value::Null)) {
            Ok(access) => self.who_comes_in(access),
            Err(_) => self.unknown("`access`"),
        }
        let said = ["summary", "start", "account", "calendar", "access"];
        if add.as_object().is_some_and(|o| o.keys().all(|k| said.contains(&k.as_str()))) {
            self.params.push("add");
        }
    }

    /// One made in this session and not saved, by its id, or by its number while it is made.
    fn removing(&mut self, left: &Value) {
        let made = &self.s.teams_meetings;
        let by_ask = p::u64(left, "ask").and_then(|ask| made.asks.get(&ask)).map(|a| &a.fields);
        let fields = by_ask.or_else(|| p::str(left, "id").and_then(|id| made.sent.get(id)));
        match fields {
            Some(f) => self.event(&f.title, f.start),
            None => self.unknown("`remove`"),
        }
        self.params.push("remove");
        self.does(Does::DeletesMeeting);
    }

    /// Who comes in to a meeting of the user's, read or changed: only what is chosen changes.
    fn changing(&mut self, access: &Value) {
        let meeting = crate::cmd::meeting_named(access).ok();
        match meeting.as_ref().and_then(|m| self.s.teams_meeting_of_mine(m)) {
            Some((title, start)) => self.event(&title, start),
            None => self.unknown("`access`"),
        }
        self.params.push("access");
        match crate::cmd::meeting_access_given(access) {
            Ok(a) if a.is_unset() => self.does(Does::OnlyReads),
            Ok(a) => {
                if a.lobby.is_some() {
                    self.say(Said::Lobby(a.lobby));
                }
                if a.presenters.is_some() {
                    self.say(Said::Presenters(a.presenters));
                }
            }
            Err(_) => self.unknown("`access`"),
        }
    }

    /// `calendar.teamsMeetingAccess`: every meeting made from then on.
    pub(super) fn meetings_to_come(&mut self) {
        self.params.extend(["lobby", "presenters"]);
        self.does(Does::MeetingsToCome);
        match crate::cmd::meeting_access_given(self.v) {
            Ok(access) => self.who_comes_in(access),
            Err(_) => self.unknown("`lobby`, `presenters`"),
        }
    }
}
