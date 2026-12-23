// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The presence of the people of Talk's conversations: the status a one-to-one room carries, the
//! list of a room's participants, and the worker's reading of the open room's participants.
//!
//! Hostile: a stranger's text is brought to one line and capped, an unknown status word draws no
//! dot, a guest never has a status, and at most [`MAX_PEOPLE`] participants are read.

use std::collections::BTreeMap;
use std::time::Duration;

use quatrelle_model::pim::talk::{Event, MAX_PEOPLE, STATUS_ICON, STATUS_TEXT, StatusKind, TalkOwn, TalkPerson, TalkStatus};
use quatrelle_model::pim::teams::{is_invisible, short_line};

use super::super::worker::{Worker, kind};
use super::*;

impl Nextcloud {
    /// The participants of a conversation, with their status (at most [`MAX_PEOPLE`]), and how
    /// many there are in all: only this list says it, a room listed doesn't. A conversation the
    /// user can't list (403) or that is gone (404) has none: it isn't left for that.
    pub fn talk_people(&self, token: &str) -> Result<(Vec<TalkPerson>, u32), NextcloudError> {
        Ok(people_and_count(&self.talk_participants(token)?))
    }

    /// The list itself; nothing for a conversation that has none to give.
    fn talk_participants(&self, token: &str) -> Result<Value, NextcloudError> {
        if !valid_token(token) {
            return Err(NextcloudError::Failed("not a Talk conversation".into()));
        }
        let path = format!("apps/spreed/api/v4/room/{token}/participants");
        let r = match self.ocs_small("GET", &path, &[("includeStatus", "1")], WITHIN, "talk participants", MAX_CAPABILITIES) {
            Err(NextcloudError::Refused { status: 403 | 404, .. }) => return Ok(Value::Null),
            r => r?,
        };
        ocs_data(&r.body)
    }
}

fn people_and_count(data: &Value) -> (Vec<TalkPerson>, u32) {
    let count = data.as_array().into_iter().flatten().filter(|v| person_of(v).is_some()).count();
    (people_in(data), u32::try_from(count).unwrap_or(u32::MAX))
}

/// When someone else than the user (`own`, their id on the server) last had the conversation open, of
/// those who have it open still, as its list says it; 0: nobody.
fn there_at(data: &Value, own: &str) -> i64 {
    let others =
        data.as_array().into_iter().flatten().take(MAX_PEOPLE).filter(|v| text(v.get("actorType")) != "users" || text(v.get("actorId")) != own);
    let open = others.filter(|v| v.get("sessionIds").and_then(Value::as_array).is_some_and(|s| !s.is_empty()));
    open.map(|v| secs(v.get("lastPing"))).max().unwrap_or(0)
}

/// The participants of a `…/participants` answer: at most [`MAX_PEOPLE`], of the first
/// `MAX_PEOPLE * 4` entries (what is neither a user, a guest, a federated user nor an app is left
/// out). Only a user of this server has a status. A fuzz target.
pub fn people_of(body: &[u8]) -> Result<Vec<TalkPerson>, NextcloudError> {
    Ok(people_in(&ocs_data(body)?))
}

fn people_in(data: &Value) -> Vec<TalkPerson> {
    data.as_array().into_iter().flatten().take(MAX_PEOPLE.saturating_mul(4)).filter_map(person_of).take(MAX_PEOPLE).collect()
}

/// The id a sender is known by.
fn sender_id(who: &Sender) -> &str {
    match who {
        Sender::User { id, .. } | Sender::Guest { id, .. } | Sender::Federated { id, .. } | Sender::App { id, .. } => id,
        Sender::Deleted | Sender::Nobody => "",
    }
}

fn person_of(v: &Value) -> Option<TalkPerson> {
    let actor_type = text(v.get("actorType"));
    let who = match sender_of(actor_type, text(v.get("actorId")), text(v.get("displayName"))) {
        Sender::User { id, name, identity_type, tenant_id } if !id.is_empty() => {
            // A user with no name is called by their id.
            let name = if name.is_empty() { one_line(&id) } else { name };
            Sender::User { id, name, identity_type, tenant_id }
        }
        who @ (Sender::Guest { .. } | Sender::Federated { .. } | Sender::App { .. }) if !sender_id(&who).is_empty() => who,
        _ => return None,
    };
    // A guest, a federated user or an app has no status here: never a dot, never an "offline".
    let status = if matches!(who, Sender::User { .. }) { status_of(v) } else { None };
    Some(TalkPerson { who, status })
}

/// The status a room or a participant carries: the kind the server's word names (a word nobody
/// knows draws no dot, so none), the icon and the message cut and brought to one line, the time
/// the message clears within the calendar. `None` without a kind.
pub(super) fn status_of(v: &Value) -> Option<TalkStatus> {
    let kind = StatusKind::of_server(text(v.get("status")))?;
    Some(shaped(kind, text(v.get("statusIcon")), text(v.get("statusMessage")), secs(v.get("statusClearAt"))))
}

/// A status of `kind` whose icon and message, as a server wrote them, are cut and brought to
/// one line: the icon without a control, space or invisible character, at most [`STATUS_ICON`]
/// characters; the message at most [`STATUS_TEXT`].
pub(super) fn shaped(kind: StatusKind, icon: &str, message: &str, clear_at: i64) -> TalkStatus {
    let icon: String = icon
        .chars()
        .take(STATUS_ICON.saturating_mul(4))
        .filter(|c| !c.is_control() && !c.is_whitespace() && !is_invisible(*c))
        .take(STATUS_ICON)
        .collect();
    let message = short_line(&message.chars().take(MAX_WORD).collect::<String>(), STATUS_TEXT);
    TalkStatus { kind, icon, message, clear_at }
}

/// What the worker watches of the presence: the open room's participants, and the user's own
/// status (`own.rs`).
#[derive(Default)]
pub(in super::super) struct Watch {
    /// The soonest the participants are read again.
    pub(in super::super) people_due: Duration,
    /// The room last told of, and the people said then.
    pub(in super::super) last: Option<(String, Vec<TalkPerson>)>,
    /// The room open has more people than are kept, or a list too long to be read: it isn't read
    /// again until the room is opened again.
    pub(in super::super) crowd: bool,
    /// For each room, how far the user had read when its mark was last seen to count someone besides
    /// them, and when that was, by the server's clock.
    pub(in super::super) counted: BTreeMap<String, (i64, i64)>,
    /// The user's own status as last told, none until it is or when the server has no such app.
    pub(in super::super) own: Option<TalkOwn>,
    /// The soonest it is read again.
    pub(in super::super) own_due: Duration,
    /// The soonest the heartbeat goes out.
    pub(in super::super) beat_due: Duration,
    /// The engine says the user is idle.
    pub(in super::super) away: bool,
    /// The server has no user status app, and said so.
    pub(in super::super) missing: bool,
    /// The wait after a failure of the status's own.
    pub(in super::super) delay: Duration,
}

impl Worker {
    /// The token of the open room when its participants are worth reading: its messages are
    /// read, it isn't kept behind a lobby, and its list, read once, didn't say it is bigger than
    /// [`MAX_PEOPLE`] (a room of a thousand isn't read each minute for its dots).
    pub(in super::super) fn watched(&self) -> Option<String> {
        self.open.as_ref().filter(|o| o.loaded && !o.lobby && !self.watch.crowd).map(|o| o.token.clone())
    }

    /// The open room's participants, read every [`Timing::people`](super::super::worker::Timing)
    /// and told when they differ from what was told last. A room that can't be listed has none;
    /// a network cut, a busy server or a lost sign-in slow everything down as for any request.
    pub(in super::super) fn people(&mut self) {
        let Some(token) = self.watched() else { return };
        let now = self.now();
        if now < self.watch.people_due {
            return;
        }
        self.watch.people_due = now + self.d.timing.people;
        let Some(n) = self.client() else { return };
        match n.talk_participants(&token) {
            Ok(data) => {
                self.succeeded();
                if self.open.as_ref().is_none_or(|o| o.token != token) {
                    return;
                }
                let (mut people, count) = people_and_count(&data);
                // Who else is there can't be told before the user's own id is known.
                self.seen_there(&token, self.user_id.as_deref().map_or(0, |own| there_at(&data, own)));
                self.watch.crowd = usize::try_from(count).unwrap_or(usize::MAX) > MAX_PEOPLE;
                if self.watch.crowd {
                    // Not read again, so no dot: it would grow old.
                    people.iter_mut().for_each(|p| p.status = None);
                }
                if self.watch.last.as_ref().is_some_and(|(t, last)| *t == token && *last == people) {
                    return;
                }
                self.watch.last = Some((token.clone(), people.clone()));
                self.emit(Event::People { account: self.account.clone(), room: token, people, count });
            }
            Err(e @ (NextcloudError::Network(_) | NextcloudError::Busy { .. } | NextcloudError::SignIn)) => self.trouble(&e),
            Err(e) => {
                // The first list since the room opened can't be read (too long): not asked for again.
                self.watch.crowd = self.watch.last.is_none() && matches!(e, NextcloudError::Failed(_));
                log::info!("{}: talk: the participants aren't known: {}", self.account, kind(&e));
            }
        }
    }
}
