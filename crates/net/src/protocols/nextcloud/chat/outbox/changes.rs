// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The gestures on a message (an edit, a deletion, a reaction) going out through the outbox, in
//! their order with the messages sent: a message still going out is aimed at as `local:<local>` and
//! the gesture follows it to the id the server gives it, or is refused; it is never put on another
//! message. A refusal of the server is told on the message and not tried again.

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::{Event, MAX_TEXT, Place, TalkReactors, row_id};
use quatrelle_model::pim::teams::{ChatMessage, OutKind, OutState, Outgoing, Reaction, Unsent, reactable};

use super::super::Nextcloud;
use super::super::files::Look;
use super::super::store::id_of;
use super::super::worker::{Worker, token_of};
use super::threads::sent_before;
use super::{MAX_LOCAL, MAX_OUTBOX, OutRecord};

/// What a gesture's target says of a message going out.
const LOCAL: &str = "local:";
/// The longest target kept.
const MAX_TARGET: usize = MAX_LOCAL + LOCAL.len();

/// The message a gesture is on: its id, or `local:<local>` for one still going out.
fn target_of(what: &OutKind) -> Option<&str> {
    match what {
        OutKind::Send => None,
        OutKind::Edit { message, .. } | OutKind::Delete { message, .. } | OutKind::React { message, .. } | OutKind::Undelete { message, .. } => {
            Some(message)
        }
    }
}

fn target_mut(what: &mut OutKind) -> Option<&mut String> {
    match what {
        OutKind::Send => None,
        OutKind::Edit { message, .. } | OutKind::Delete { message, .. } | OutKind::React { message, .. } | OutKind::Undelete { message, .. } => {
            Some(message)
        }
    }
}

/// Whether a target is an id (a positive whole number) or a message going out.
fn usable_target(t: &str) -> bool {
    match t.strip_prefix(LOCAL) {
        Some(local) => !local.is_empty() && t.chars().count() <= MAX_TARGET,
        None => t.len() <= 20 && t.parse::<i64>().is_ok_and(|id| id > 0),
    }
}

/// Whether what an outbox item does makes sense: what the copy keeps is hostile too.
pub(super) fn sound(what: &OutKind) -> bool {
    match what {
        OutKind::Send => true,
        OutKind::Edit { message, .. } | OutKind::Delete { message, .. } => usable_target(message),
        OutKind::React { message, emoji, .. } => usable_target(message) && reactable(emoji),
        // Teams' alone: Talk can't bring a message back.
        OutKind::Undelete { .. } => false,
    }
}

/// Whether the server lacks what a gesture needs (it says so; one that can't be asked is trusted).
fn lacks(n: &Nextcloud, what: &OutKind) -> bool {
    let Ok(caps) = n.capabilities() else { return false };
    match what {
        OutKind::Send => false,
        OutKind::Edit { .. } => !caps.edit_messages,
        OutKind::Delete { .. } => !caps.delete_messages,
        OutKind::React { .. } => !caps.reactions,
        OutKind::Undelete { .. } => true,
    }
}

/// Whether a gesture ends in something being gone (a deletion, a reaction taken back).
fn undoes(what: &OutKind) -> bool {
    matches!(what, OutKind::Delete { .. } | OutKind::React { on: false, .. })
}

/// Message `id` of room `token` as the server has it, when it reads back deleted. Not read, or
/// read but not deleted: `None`.
fn deleted_on(n: &Nextcloud, token: &str, id: i64) -> Option<ChatMessage> {
    let wanted = id.to_string();
    n.talk_context(token, id, None).ok()?.messages.into_iter().find(|m| m.id == wanted && m.deleted.is_some())
}

impl Worker {
    /// An edit, a deletion or a reaction: kept, then sent in its turn. One that can't be is told as not sent.
    pub(in super::super) fn change_job(&mut self, room: &str, local: String, what: OutKind, text: String) {
        if self.outbox.iter().any(|r| r.local == local) {
            return;
        }
        let token = token_of(room);
        let empty_edit = matches!(what, OutKind::Edit { .. }) && text.trim().is_empty();
        let reason = if token.is_none() || what == OutKind::Send || !sound(&what) || empty_edit {
            Some(Unsent::Refused)
        } else if text.chars().count() > MAX_TEXT {
            Some(Unsent::TooLong)
        } else if self.outbox.len() >= MAX_OUTBOX {
            Some(Unsent::TooMany)
        } else {
            None
        };
        let text = if matches!(what, OutKind::Edit { .. }) { text } else { String::new() };
        let (Some(token), None) = (token.clone(), reason) else {
            // Not taken: shown as not sent, without a place in the outbox.
            let r = OutRecord {
                seq: 0,
                token: token.unwrap_or_default(),
                local: local.chars().take(MAX_LOCAL).collect(),
                text: String::new(),
                reference: String::new(),
                since: 0,
                state: OutState::NotSent { reason: reason.unwrap_or(Unsent::Refused), code: None },
                posted: false,
                what: if sound(&what) { what } else { OutKind::Send },
                place: Place::default(),
            };
            let shown = Outgoing { chat: row_id(&self.account, &r.token), ..self.outgoing(&r) };
            return self.emit_outbox(Some(shown));
        };
        let r = OutRecord {
            seq: self.next_seq,
            token,
            local,
            text,
            reference: String::new(),
            since: 0,
            state: OutState::Waiting,
            posted: false,
            what,
            place: Place::default(),
        };
        self.next_seq = self.next_seq.saturating_add(1);
        self.save_out(&r);
        self.outbox.push(r);
        self.emit_outbox(None);
    }

    /// A new text for a message that is not being sent: one waiting, or one not sent (a refused
    /// one goes out with the new text when it is sent again). A request that went without an
    /// answer is still looked for by its reference first ([`Worker::deliver`]): if the room has it,
    /// that is what was sent, and the room says so.
    pub(in super::super) fn revise_job(&mut self, local: &str, text: String) {
        if text.trim().is_empty() || text.chars().count() > MAX_TEXT {
            return;
        }
        let revisable = |r: &OutRecord| matches!(r.state, OutState::Waiting | OutState::NotSent { .. });
        let Some(i) = self.outbox.iter().position(|r| r.local == local && r.what == OutKind::Send && revisable(r)) else { return };
        self.outbox[i].text = text;
        let r = self.outbox[i].clone();
        self.save_out(&r);
        self.emit_outbox(None);
    }

    /// The gestures that waited on the message `sent` (still going out) now aim at `id`; with none
    /// (the server didn't say, or it was never sent), they are refused.
    pub(in super::super) fn retarget(&mut self, sent: &OutRecord, id: Option<i64>) {
        if sent.what != OutKind::Send {
            return;
        }
        let aim = format!("{LOCAL}{}", sent.local);
        let mut any = false;
        for i in 0..self.outbox.len() {
            if self.outbox[i].token != sent.token || target_of(&self.outbox[i].what) != Some(aim.as_str()) {
                continue;
            }
            match id.filter(|id| *id > 0) {
                Some(id) => {
                    if let Some(t) = target_mut(&mut self.outbox[i].what) {
                        *t = id.to_string();
                    }
                }
                None => self.outbox[i].state = OutState::NotSent { reason: Unsent::Refused, code: None },
            }
            let kept = self.outbox[i].clone();
            self.save_out(&kept);
            any = true;
        }
        if any {
            self.emit_outbox(None);
        }
    }

    /// The id a gesture is on: its target, or what a message going out got; `None`: refused.
    /// `Err(())`: it waits (the server can't be reached).
    fn aimed_at(&mut self, n: &Nextcloud, r: &OutRecord) -> Result<Option<i64>, ()> {
        let Some(target) = target_of(&r.what).filter(|t| usable_target(t)) else { return Ok(None) };
        let Some(local) = target.strip_prefix(LOCAL) else { return Ok(target.parse::<i64>().ok().filter(|id| *id > 0)) };
        // Still in the outbox: if it went and its answer was lost, the room tells.
        let sent = self.outbox.iter().find(|o| o.what == OutKind::Send && o.local == local && o.token == r.token).cloned();
        let Some(sent) = sent.filter(|s| s.posted) else { return Ok(None) };
        match sent_before(n, &sent) {
            Ok(Look::There(id)) => {
                self.succeeded();
                self.delivered(sent.seq, Some(id));
                Ok(Some(id))
            }
            Ok(Look::NotThere | Look::Unsure) => {
                self.succeeded();
                Ok(None)
            }
            Err(NextcloudError::Gone) => {
                self.gone(&sent.token);
                Ok(None)
            }
            Err(e) => {
                self.trouble(&e);
                Err(())
            }
        }
    }

    /// Send a gesture; `false` when it goes on waiting (the server asked, or can't be reached).
    pub(in super::super) fn deliver_change(&mut self, r: OutRecord) -> bool {
        let Some(n) = self.client() else { return false };
        // What the server takes is checked again here: the gesture may have waited a long while.
        if lacks(&n, &r.what) {
            self.not_sent(r.seq, Unsent::Refused, None);
            return true;
        }
        let id = match self.aimed_at(&n, &r) {
            Err(()) => return false,
            Ok(None) => {
                // The room may have left in the meantime: then it was told as left already.
                if self.outbox.iter().any(|o| o.seq == r.seq && !matches!(o.state, OutState::NotSent { .. })) {
                    self.not_sent(r.seq, Unsent::Refused, None);
                }
                return true;
            }
            Ok(Some(id)) => id,
        };
        // The id may have just been put in the record: go on from the record, not from the copy of it.
        let Some(r) = self.outbox.iter().find(|o| o.seq == r.seq).cloned() else { return true };
        // Sending already: the worker ended in the request, or its answer was lost.
        let replayed = r.state == OutState::Sending;
        if let Some(i) = self.outbox.iter().position(|o| o.seq == r.seq).filter(|i| self.outbox[*i].state != OutState::Sending) {
            self.outbox[i].state = OutState::Sending;
            let kept = self.outbox[i].clone();
            self.save_out(&kept);
            self.emit_outbox(None);
        }
        match self.make(&n, &r, id) {
            Ok(()) => {
                self.succeeded();
                self.delivered(r.seq, None);
            }
            Err(NextcloudError::TooLong) => self.not_sent(r.seq, Unsent::TooLong, None),
            Err(NextcloudError::Gone) => self.gone(&r.token),
            // Taken back or deleted by the request whose answer was lost: nothing is left to do.
            Err(NextcloudError::Refused { status: 404, .. }) if replayed && undoes(&r.what) => {
                self.succeeded();
                self.delivered(r.seq, None);
            }
            Err(NextcloudError::Refused { status, .. }) if (400..500).contains(&status) => {
                self.succeeded();
                // Talk keeps a message it deleted and refuses deleting it again (405, or 400 by
                // version): when the request whose answer was lost made it, read back, it's done.
                match matches!(r.what, OutKind::Delete { .. }).then(|| deleted_on(&n, &r.token, id)).flatten() {
                    Some(deleted) => {
                        self.keep_changes(&r.token, &[deleted]);
                        self.delivered(r.seq, None);
                    }
                    None => self.not_sent(r.seq, Unsent::Refused, Some(format!("HTTP {status}"))),
                }
            }
            Err(NextcloudError::Failed(_)) => self.not_sent(r.seq, Unsent::Refused, None),
            Err(e) => {
                self.trouble(&e);
                return false;
            }
        }
        true
    }

    /// The request of a gesture, and what the copy takes of its answer.
    fn make(&mut self, n: &Nextcloud, r: &OutRecord, id: i64) -> Result<(), NextcloudError> {
        match &r.what {
            OutKind::Send => {}
            OutKind::Edit { .. } => {
                let said = n.talk_edit(&r.token, id, &r.text)?;
                self.keep_changes(&r.token, &said.into_iter().collect::<Vec<_>>());
            }
            OutKind::Delete { .. } => {
                let said = n.talk_delete_message(&r.token, id)?;
                self.keep_changes(&r.token, &said.into_iter().collect::<Vec<_>>());
            }
            OutKind::React { emoji, on, .. } => {
                let list = n.talk_react(&r.token, id, emoji, *on, &self.me())?;
                self.keep_reactions(&r.token, id, &list);
            }
            // Never sound for Talk ([`sound`]): refused here should one come.
            OutKind::Undelete { .. } => return Err(NextcloudError::Failed("Talk can't bring a message back".into())),
        }
        Ok(())
    }

    /// The message of the copy takes the reactions the server counts (at most a hundred names
    /// come back, the exact count follows with the system message the wait brings).
    fn keep_reactions(&mut self, token: &str, id: i64, list: &[TalkReactors]) {
        let Some(rec) = self.rooms.get(token) else { return };
        let Some(mut m) = self.copy.before(rec, id.saturating_add(1), 1).pop().filter(|m| id_of(m) == id) else { return };
        m.reactions = list.iter().map(|t| Reaction { emoji: t.emoji.clone(), users: Vec::new(), count: t.count, mine: t.mine }).collect();
        let changed: Vec<ChatMessage> = vec![m];
        self.keep_changes(token, &changed);
    }

    /// Who reacted to a message, asked once: at most a hundred names; none when the server doesn't say.
    pub(in super::super) fn reactors_job(&mut self, room: &str, message: i64, ask: u64) {
        let account = self.account.clone();
        let me = self.me();
        let list = match (token_of(room), self.asking()) {
            (Some(_), Ok(n)) if lacks(&n, &OutKind::React { message: String::new(), created: 0, emoji: String::new(), on: true }) => Vec::new(),
            (Some(token), Ok(n)) => match n.talk_reactors(&token, message, &me) {
                Ok(list) => {
                    self.succeeded();
                    list
                }
                Err(e) => {
                    self.trouble_unless_refused(&e);
                    Vec::new()
                }
            },
            _ => Vec::new(),
        };
        self.emit(Event::Reactors { account, ask, room: room.to_string(), message: message.to_string(), list });
    }
}
