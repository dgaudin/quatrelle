// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Nextcloud's notifications (the `notifications` app, API v2) of Talk: calls, messages,
//! invitations and reminders due, read as hostile JSON. Only the structured fields are read,
//! never `subject`, `message` or `link`: what comes out is ids, a date, a room's token and plain
//! names.

use quatrelle_model::pim::plain_name;
use quatrelle_model::pim::talk::{
    MAX_NOTES, MAX_SUGGESTIONS, NOTE_NAME, NOTE_TEXT, NoteActor, NoteKind, TalkNote, TalkRoom, TalkSuggestion, iso_seconds, mention_id_ok,
};
use quatrelle_model::pim::teams::ThreadMark;

use super::messages::message_of;
use super::rooms::room_of;
use super::*;

/// The notifications' path (the `notifications` app, API v2).
const NOTIFICATIONS: &str = "apps/notifications/api/v2/notifications";
/// The longest ETag kept to be sent back.
const MAX_ETAG: usize = 200;
/// The most users kept of those a message mentions.
pub(super) const MAX_MENTIONED: usize = 20;
/// The messages of a page read to find one: only the one asked for.
const ONE: &str = "1";

/// What the server answered to a read of the notifications.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotesAnswer {
    /// Nothing changed since the ETag given (304).
    Same,
    /// The whole list, and the ETag to send next time (kept only if it is a plain short word).
    Listed { etag: Option<String>, notes: Vec<TalkNote> },
    /// The `notifications` app isn't there (404).
    Missing,
}

/// What a notification's message says of the user, read at the server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteMessage {
    /// The ids of the users the message mentions, at most [`MAX_MENTIONED`].
    pub mentioned: Vec<String>,
    /// It mentions everyone (`@all`).
    pub everyone: bool,
    /// The user id of the author of the message it replies to, when that author is a user.
    pub parent_actor: Option<String>,
    /// Its first line in plain text, at most [`NOTE_TEXT`] characters.
    pub text: String,
    /// The thread it answers in, when the message says it is in one.
    pub thread: Option<i64>,
}

impl Nextcloud {
    /// The user's notifications, unless they are as `etag` says. Neither the ETag nor the
    /// notifications are logged.
    pub fn talk_notes(&self, etag: Option<&str>) -> Result<NotesAnswer, NextcloudError> {
        let sent: Vec<(&str, &str)> = etag.filter(|e| usable_etag(e)).map(|e| ("If-None-Match", e)).into_iter().collect();
        let r = match self.ocs_with("GET", NOTIFICATIONS, &[], WITHIN, "talk notifications", &sent) {
            Err(NextcloudError::Refused { status: 404, .. }) => return Ok(NotesAnswer::Missing),
            r => r?,
        };
        if r.status == 304 {
            return Ok(NotesAnswer::Same);
        }
        let etag = r.header("ETag").filter(|e| usable_etag(e)).map(str::to_string);
        Ok(NotesAnswer::Listed { etag, notes: notes_of(&r.body)? })
    }

    /// One conversation, for its call. A conversation that is gone is `None`.
    pub fn talk_room(&self, token: &str) -> Result<Option<TalkRoom>, NextcloudError> {
        if !valid_token(token) {
            return Err(NextcloudError::Failed("not a Talk conversation".into()));
        }
        let path = format!("apps/spreed/api/v4/room/{token}");
        let r = match self.ocs("GET", &path, &[("noStatusUpdate", "1")], WITHIN) {
            Err(NextcloudError::Refused { status: 404, .. }) => return Ok(None),
            r => r?,
        };
        Ok(room_of(&ocs_data(&r.body)?))
    }

    /// What message `id` of a conversation says of the user: read alone, as the page just before
    /// `id + 1`. A message that isn't there (gone, deleted, the room too) is `None`.
    pub fn talk_note_message(&self, token: &str, id: i64) -> Result<Option<NoteMessage>, NextcloudError> {
        let path = chat_path(token)?;
        if id <= 0 {
            return Ok(None);
        }
        let before = id.saturating_add(1).to_string();
        let fields = [
            ("lookIntoFuture", "0"),
            ("limit", ONE),
            ("lastKnownMessageId", before.as_str()),
            ("setReadMarker", "0"),
            ("markNotificationsAsRead", "0"),
            ("includeLastKnown", "0"),
            ("noStatusUpdate", "1"),
        ];
        let r = match self.ocs("GET", &path, &fields, WITHIN) {
            Err(NextcloudError::Refused { status: 404, .. }) => return Ok(None),
            r => r?,
        };
        if r.status != 200 {
            return Ok(None);
        }
        Ok(note_message_of(&r.body, token, id))
    }

    /// Who the server suggests to @mention in a conversation for `search` (at most
    /// [`MAX_SUGGESTIONS`]); the search is cut at [`SEARCH_CHARS`] characters.
    pub fn talk_mentions(&self, token: &str, search: &str) -> Result<Vec<TalkSuggestion>, NextcloudError> {
        let path = format!("{}/mentions", chat_path(token)?);
        let search: String = search.chars().filter(|c| !c.is_control()).take(SEARCH_CHARS).collect();
        let fields = [("search", search.as_str()), ("limit", "20"), ("includeStatus", "0")];
        let r = match self.ocs("GET", &path, &fields, WITHIN) {
            Err(NextcloudError::Refused { status: 404, .. }) => return Ok(Vec::new()),
            r => r?,
        };
        suggestions_of(&r.body)
    }
}

/// The most characters of a search sent to the server.
const SEARCH_CHARS: usize = 100;

/// The people a server suggests to @mention, read as hostile JSON: only users, guests, federated
/// users and everyone (`calls`); the id is `mentionId` or, without it, `id`, and one that can't be
/// written between quotes is left out; at most [`MAX_SUGGESTIONS`]; names on one line. A fuzz
/// target.
pub fn suggestions_of(body: &[u8]) -> Result<Vec<TalkSuggestion>, NextcloudError> {
    let data = ocs_data(body)?;
    let all = data.as_array().map(Vec::as_slice).unwrap_or_default();
    Ok(all.iter().take(MAX_SUGGESTIONS.saturating_mul(4)).filter_map(suggestion_of).take(MAX_SUGGESTIONS).collect())
}

fn suggestion_of(v: &Value) -> Option<TalkSuggestion> {
    let source = text(v.get("source"));
    if !["users", "guests", "calls", "federated_users"].contains(&source) {
        return None;
    }
    let mention = text(v.get("mentionId"));
    let id = if mention.is_empty() { text(v.get("id")) } else { mention };
    if id.len() > 255 || !mention_id_ok(id) {
        return None;
    }
    let name = short(text(v.get("label")));
    Some(TalkSuggestion { id: id.to_string(), name, source: source.to_string() })
}

/// An ETag worth keeping and sending back: visible ASCII, no longer than [`MAX_ETAG`].
pub(super) fn usable_etag(etag: &str) -> bool {
    !etag.is_empty()
        && etag.len() <= MAX_ETAG
        && etag.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
        && !etag.starts_with(' ')
        && !etag.ends_with(' ')
}

/// Message `id` among those of a chat answer, read as hostile JSON; `None` when it isn't there.
/// A fuzz target.
pub fn note_message_of(body: &[u8], token: &str, id: i64) -> Option<NoteMessage> {
    let data = ocs_data(body).ok()?;
    let v = data.as_array()?.iter().take(4).find(|m| int(m.get("id")) == id)?;
    let params = v.get("messageParameters").and_then(Value::as_object);
    let mut mentioned = Vec::new();
    let mut everyone = false;
    for (key, p) in params.into_iter().flatten().take(100) {
        match text(p.get("type")) {
            // A user of another server (`server` given, or a federated key) isn't the local account of the same id.
            "user" if key.starts_with("mention-") && !key.starts_with("mention-federated") && text(p.get("server")).is_empty() => {
                let user = word(text(p.get("id")), MAX_WORD);
                if !user.is_empty() && !mentioned.contains(&user) && mentioned.len() < MAX_MENTIONED {
                    mentioned.push(user);
                }
            }
            "call" if key.starts_with("mention-call") => everyone = true,
            _ => {}
        }
    }
    let parent = v.get("parent");
    let parent_actor =
        parent.filter(|p| text(p.get("actorType")) == "users").map(|p| word(text(p.get("actorId")), MAX_WORD)).filter(|a| !a.is_empty());
    let message = message_of(token, v);
    let said = message.as_ref().map(|m| m.body.plain()).unwrap_or_default();
    let first = said.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    let mark = message.and_then(|m| m.thread).filter(ThreadMark::sure);
    let thread = mark.and_then(|t| t.root.parse::<i64>().ok()).filter(|t| *t != id);
    Some(NoteMessage { mentioned, everyone, parent_actor, text: one_line(first).chars().take(NOTE_TEXT).collect(), thread })
}

/// The Talk notifications of an answer: at most [`MAX_NOTES`], those of another app, of a kind not
/// shown, with a token out of Talk's pattern, an id not above 0 or a date unreadable left out.
/// A fuzz target.
pub fn notes_of(body: &[u8]) -> Result<Vec<TalkNote>, NextcloudError> {
    let data = ocs_data(body)?;
    Ok(data.as_array().map(|all| all.iter().filter_map(note_of).take(MAX_NOTES).collect()).unwrap_or_default())
}

fn note_of(v: &Value) -> Option<TalkNote> {
    if text(v.get("app")) != "spreed" {
        return None;
    }
    let id = int(v.get("notification_id"));
    if id <= 0 {
        return None;
    }
    let object = text(v.get("object_id"));
    let (token, kind) = match text(v.get("object_type")) {
        "call" => (object, NoteKind::Call),
        "chat" => {
            let (token, rest) = object.split_once('/')?;
            let (message, thread) = named_message(rest)?;
            (token, NoteKind::Chat { message, thread })
        }
        "room" => (object, NoteKind::Room),
        // A reminder due: the server names its message after the token, as for a message, unless
        // the user keeps the conversation private (the token alone).
        "reminder" => match object.split_once('/') {
            Some((token, rest)) => (token, NoteKind::Reminder { message: named_message(rest)?.0 }),
            None => (object, NoteKind::Reminder { message: 0 }),
        },
        _ => return None,
    };
    if !valid_token(token) {
        return None;
    }
    let at = iso_seconds(text(v.get("datetime")))?;
    let params = v.get("subjectRichParameters");
    let named = |key: &str| params.and_then(|p| p.get(key));
    let actor = named("user")
        .filter(|u| text(u.get("type")) == "user")
        .map(|u| (u, false))
        .or_else(|| named("guest").filter(|g| text(g.get("type")) == "guest" || flag(g.get("guest"))).map(|g| (g, true)));
    let actor = actor.and_then(|(a, guest)| {
        let name = short(text(a.get("name")));
        let id = word(text(a.get("id")), MAX_WORD);
        // An account of another server: the parameter says its server, or the id is `user@server`.
        let server = Some(text(a.get("server")).trim()).filter(|s| !s.is_empty()).or_else(|| id.rsplit_once('@').map(|(_, s)| s));
        let federated = server.map(|s| short(s.trim_start_matches("https://").trim_start_matches("http://").split('/').next().unwrap_or_default()));
        (!name.is_empty()).then(|| NoteActor { id, name, guest, federated: federated.filter(|s| !guest && !s.is_empty()) })
    });
    let room_name = named("call").map(|c| short(text(c.get("name")))).unwrap_or_default();
    let should_notify = v.get("shouldNotify").is_none_or(|s| s.is_null() || flag(Some(s)));
    Some(TalkNote { id, token: token.into(), kind, at, actor, should_notify, room_name })
}

/// The message named after the token in an `object_id` (`token/message`), above 0, and the thread a
/// server that has them names after it (`token/message/thread`): one that can't be a thread is let go,
/// never the message.
fn named_message(rest: &str) -> Option<(i64, Option<i64>)> {
    let mut parts = rest.split('/');
    let mut number = || parts.next()?.parse::<i64>().ok().filter(|m| *m > 0);
    Some((number()?, number()))
}

/// A name on one line, without control or bidi characters, at most [`NOTE_NAME`] characters.
fn short(name: &str) -> String {
    plain_name(&name.chars().take(NOTE_NAME.saturating_mul(4)).collect::<String>()).chars().take(NOTE_NAME).collect::<String>().trim().to_string()
}
