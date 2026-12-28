// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Whom a command an agent asks for writes to, besides the message being written
//! (`compose.send`, which the window says whole): an invitation, a meeting changed or called off,
//! an answer to its organizer, a vote, the Outbox, a rule that sends mail on. Mail that leaves with no message shown: the
//! question names those it goes to, and it is asked whatever the user always allows.

use quatrelle_model::MessageKey;
use quatrelle_model::ical::{Attendee, CalEvent};
use quatrelle_model::organize::Rule;
use serde_json::Value;

use crate::session::Undo;
use crate::{Session, p};

/// The lists of people an event's params give.
const GUESTS: [&str; 3] = ["attendees", "optional", "rooms"];

/// The addresses in a list as typed; one that doesn't read is said as it was given.
fn listed(typed: &str) -> Vec<String> {
    match quatrelle_model::addr::parse_list(typed) {
        Ok(people) => people.iter().map(ToString::to_string).collect(),
        Err(_) => vec![typed.trim().to_string()],
    }
}

/// The guests given in an event's params.
fn given(v: &Value) -> Vec<String> {
    GUESTS.iter().filter_map(|k| p::str(v, k)).flat_map(listed).collect()
}

fn no(v: &Value, k: &str) -> bool {
    p::bool(v, k) == Some(false)
}

impl Session {
    /// Those the command `id` run with `v` writes to, as things are: mailed from here, or told by
    /// the account's own server. None for one that writes to nobody, or was asked not to.
    pub fn agent_writes_to(&self, id: &str, v: &Value) -> Vec<String> {
        let mut to = match id {
            "event.create" | "event.createMeeting" => given(v),
            "event.update" if !no(v, "send") => self.told_of_change(v, given(v)),
            "event.move" if !no(v, "send") => self.told_of_change(v, Vec::new()),
            "event.delete" if !no(v, "notify") => self.told_of_change(v, Vec::new()),
            "invite.respond" if !no(v, "send") => self.invited_here().map(|(a, e)| self.organizer_of(&a, &e)).unwrap_or_default(),
            "event.respond" if !no(v, "send") => self.named_event(v).map(|(a, e)| self.organizer_of(a, e)).unwrap_or_default(),
            "invite.propose" => {
                let event = self.named_event(v).map(|(a, e)| (a.to_string(), e.clone())).or_else(|| self.invited_here());
                event.map(|(a, e)| self.organizer_of(&a, &e)).unwrap_or_default()
            }
            "invite.acceptProposal" => self.told_of_proposal(),
            "invite.forward" => p::str(v, "to").map(listed).unwrap_or_default(),
            "mail.vote" => {
                let key = p::str(v, "key").and_then(MessageKey::from_id).or_else(|| self.reading.as_ref().map(|r| r.key.clone()));
                key.and_then(|k| self.summary(&k)).map(|m| m.from.to_string()).into_iter().collect()
            }
            "outbox.send" => self.told_from_the_outbox(p::str(v, "key")),
            "edit.undo" => self.told_of_a_move_back(),
            "rules.add" | "rules.server.save" => rules_in(v.get("rule")).map(|r| self.rules_write_to(&r)).unwrap_or_default(),
            "rules.set" => rules_in(v.get("rules")).map(|r| self.rules_write_to(&r)).unwrap_or_default(),
            "rules.run" => self.rules_run_writes_to(p::u64(v, "index").and_then(|i| usize::try_from(i).ok())),
            "rules.server.run" => self.server_rule_writes_to(p::str(v, "account").unwrap_or_default(), p::str(v, "id").unwrap_or_default()),
            "rules.server.enabled" if !no(v, "enabled") => {
                self.server_rule_writes_to(p::str(v, "account").unwrap_or_default(), p::str(v, "id").unwrap_or_default())
            }
            _ => Vec::new(),
        };
        let mut seen = std::collections::HashSet::new();
        to.retain(|a| !a.is_empty() && seen.insert(a.to_lowercase()));
        to
    }

    /// The event `uid` names, in the copy the command would take (`account`, `calendar`), and the
    /// account that has it.
    fn named_event(&self, v: &Value) -> Option<(&str, &CalEvent)> {
        let text = |k: &str| p::str(v, k).unwrap_or_default();
        self.find_event_copy(text("account"), text("calendar"), p::str(v, "uid")?).map(|(a, e)| (a, &e.event))
    }

    /// The guests of the user's meeting `uid` names, who hear of a change of it, with those the
    /// change invites. Nobody for a meeting someone else organizes.
    fn told_of_change(&self, v: &Value, invited: Vec<String>) -> Vec<String> {
        let Some((account, e)) = self.named_event(v) else { return invited };
        if self.organized_by_other(account, e) {
            return Vec::new();
        }
        self.guests_of(e).into_iter().chain(invited).collect()
    }

    /// The guests of the meeting whose guest proposes a new time in the open message.
    fn told_of_proposal(&self) -> Vec<String> {
        let Some(account) = self.reading.as_ref().map(|r| r.key.account.clone()) else { return Vec::new() };
        let Some(i) = self.invite().filter(|i| i.method == "COUNTER") else { return Vec::new() };
        let kept = self.kept_uid(Some(&account), &i.event.uid, i.event.recurrence_id.unwrap_or(i.event.start));
        kept.and_then(|uid| self.find_event_in(Some(&account), &uid)).map(|(_, e)| self.guests_of(&e.event)).unwrap_or_default()
    }

    /// The recipients of the message `key` in the Outbox, or of all that wait there.
    fn told_from_the_outbox(&self, key: Option<&str>) -> Vec<String> {
        match key {
            Some(k) => MessageKey::from_id(k).and_then(|k| self.outbox_entry(&k)).map(|(_, i)| i.recipients).unwrap_or_default(),
            None => self.outbox.iter().flat_map(|(_, i)| i.recipients.iter().cloned()).collect(),
        }
    }

    /// The guests of the meeting whose move is what Undo puts back: they hear of it again.
    fn told_of_a_move_back(&self) -> Vec<String> {
        let Some(Undo::EventMove { account, calendar, uid, send: true, .. }) = self.undo.last() else { return Vec::new() };
        let moved = self.find_event_copy(account, calendar, uid).filter(|(a, e)| !self.organized_by_other(a, &e.event)).map(|(_, e)| &e.event);
        moved.map(|e| self.guests_of(e)).unwrap_or_default()
    }

    /// Another of the user's accounts is one of them, as it is for an invitation: it may be a
    /// mailbox others read.
    fn guests_of(&self, e: &CalEvent) -> Vec<String> {
        self.guests_to_tell(e).map(address).collect()
    }

    /// The organizer of `e`, someone else for the copy `account` has.
    fn organizer_of(&self, account: &str, e: &CalEvent) -> Vec<String> {
        let theirs = self.organized_by_other(account, e);
        e.organizer.iter().filter(|_| theirs).map(address).collect()
    }

    /// The meeting of the invitation in the open message, and the account it came to.
    fn invited_here(&self) -> Option<(String, CalEvent)> {
        let account = self.reading.as_ref().map(|r| r.key.account.clone())?;
        self.invite().map(|i| (account, i.event))
    }
}

/// The rules given in a command's params, or the one.
fn rules_in(v: Option<&Value>) -> Option<Vec<Rule>> {
    match v? {
        Value::Array(list) => list.iter().map(|r| serde_json::from_value(r.clone()).ok()).collect(),
        one => serde_json::from_value(one.clone()).ok().map(|r| vec![r]),
    }
}

/// A guest or an organizer as a message's recipients are written.
fn address(a: &Attendee) -> String {
    quatrelle_model::EmailAddress::new(a.name.clone(), a.email.clone()).to_string()
}
