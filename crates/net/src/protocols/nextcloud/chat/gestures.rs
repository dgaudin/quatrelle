// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a message carries of the gestures made on it: its reactions, the message it answers, and
//! who reacted so. All of it read as hostile JSON.

use quatrelle_mime::rich::talk::talk_text;
use quatrelle_model::pim::talk::{MAX_TEXT, TalkReactors, valid_token};
use quatrelle_model::pim::teams::{Attachment, ChatMessage, QUOTE_CHARS, Quote, QuotedImage, Reaction, reactable, short_line};

use super::messages::{Page, expires_of, markdown_of, message_of, objects_of, read_of};
use super::*;

/// The most kinds of reaction kept on a message.
pub(super) const MAX_KINDS: usize = 50;
/// The most names kept of who reacted.
pub(super) const MAX_REACTORS: usize = 100;

/// How many messages a message's context is asked with.
pub(super) const CONTEXT: u32 = 50;

/// A reaction's count out of JSON: a whole number from 1 up, saturated at `u32::MAX` (a float
/// too big is still a count); anything else is `None`.
fn reaction_count(v: &Value) -> Option<u32> {
    let Value::Number(n) = v else { return None };
    let at = if let Some(n) = n.as_u64() {
        u32::try_from(n).unwrap_or(u32::MAX)
    } else if n.as_i64().is_some() {
        return None;
    } else {
        let f = n.as_f64().filter(|f| f.is_finite() && *f >= 1.0)?;
        // A float to an integer saturates; it never panics.
        f as u32
    };
    (at > 0).then_some(at)
}

/// A message's reactions: `reactions` is an object, emoji to count (PHP says `[]` for none);
/// `reactionsSelf` lists the user's own. Unusable ones are left out, at most [`MAX_KINDS`] kept.
pub(super) fn reactions_of(v: &Value) -> Vec<Reaction> {
    let Some(Value::Object(all)) = v.get("reactions") else { return Vec::new() };
    let mine: Vec<&str> =
        v.get("reactionsSelf").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).take(MAX_KINDS * 2).collect();
    all.iter()
        .filter(|(emoji, _)| reactable(emoji))
        .filter_map(|(emoji, n)| {
            Some(Reaction { emoji: emoji.clone(), users: Vec::new(), count: reaction_count(n)?, mine: mine.contains(&emoji.as_str()) })
        })
        .take(MAX_KINDS)
        .collect()
}

/// The message a message answers (`parent`, which may be missing, `null`, `[]` or a message that
/// was deleted): `None` without an id. Its text is one short line.
pub(super) fn quote_of(v: &Value) -> Option<Quote> {
    let parent = v.get("parent").filter(|p| p.is_object())?;
    let id = int(parent.get("id"));
    if id <= 0 {
        return None;
    }
    // One no longer there is its id and `deleted` alone.
    let deleted = text(parent.get("messageType")) == "comment_deleted" || flag(parent.get("deleted"));
    let mut image = None;
    let line = if deleted {
        String::new()
    } else {
        let said = talk_text(text(parent.get("message")), &objects_of(parent.get("messageParameters")), markdown_of(parent));
        image = said.files.iter().find_map(|a| match a {
            Attachment::Shared { id, preview: Some(preview), .. } => Some(QuotedImage { file: id.clone(), preview: *preview }),
            _ => None,
        });
        short_line(&if said.body.plain().trim().is_empty() { names_of(&said.files) } else { said.body.plain() }, QUOTE_CHARS)
    };
    Some(Quote {
        id: id.to_string(),
        sender: sender_of(text(parent.get("actorType")), text(parent.get("actorId")), text(parent.get("actorDisplayName"))),
        line,
        deleted,
        image,
        expires: expires_of(parent),
    })
}

/// The names of the files a message shares and the questions of its polls, for a line that has no
/// words.
fn names_of(files: &[Attachment]) -> String {
    let names: Vec<&str> = files
        .iter()
        .filter_map(|a| match a {
            Attachment::Shared { name, .. } => Some(name.as_str()),
            Attachment::Poll { question, .. } => Some(question.as_str()),
            _ => None,
        })
        .collect();
    names.join(", ")
}

/// The message a system message speaks of (a reaction, an edit, a deletion), as it is now.
pub(super) fn changed_of(token: &str, v: &Value) -> Option<ChatMessage> {
    message_of(token, v.get("parent").filter(|p| p.is_object())?)
}

/// Who reacted, out of the answer to a read, an add or a removal of a reaction (`reaction/<token>/<id>`):
/// an object of emoji to the actors. At most [`MAX_REACTORS`] names in all are kept (`count` is every actor), at most
/// [`MAX_KINDS`] emoji; `mine` is whether an actor is the user `me`.
pub fn reactors_of(body: &[u8], me: &str) -> Result<Vec<TalkReactors>, NextcloudError> {
    let data = ocs_data(body)?;
    let Value::Object(all) = data else { return Ok(Vec::new()) };
    let mut room = MAX_REACTORS;
    let mut out = Vec::new();
    for (emoji, actors) in all.iter().filter(|(emoji, _)| reactable(emoji)).take(MAX_KINDS) {
        let actors: Vec<&Value> = actors.as_array().into_iter().flatten().filter(|a| a.is_object()).take(MAX_READ_ACTORS).collect();
        let mine = !me.is_empty()
            && actors.iter().any(|a| text(a.get("actorType")) == "users" && word(text(a.get("actorId")), MAX_WORD).eq_ignore_ascii_case(me));
        let people: Vec<Sender> =
            actors.iter().take(room).map(|a| sender_of(text(a.get("actorType")), text(a.get("actorId")), text(a.get("actorDisplayName")))).collect();
        room = room.saturating_sub(people.len());
        let count = u32::try_from(actors.len()).unwrap_or(u32::MAX);
        if count > 0 {
            out.push(TalkReactors { emoji: emoji.clone(), people, count, mine });
        }
    }
    Ok(out)
}

impl Nextcloud {
    /// Edit message `id` of room `token`: its text is now `text`. The message as it is now, when
    /// the server says (`parent` of its answer); none on 202 (done, to be seen later). A refusal
    /// (too old, not the user's own, unknown) is [`NextcloudError::Refused`], the message's, not the room's.
    pub fn talk_edit(&self, token: &str, id: i64, text: &str) -> Result<Option<ChatMessage>, NextcloudError> {
        let path = format!("{}/{}", chat_path(token)?, message_id(id)?);
        if text.trim().is_empty() {
            return Err(NextcloudError::Failed("There is nothing to send".into()));
        }
        if text.chars().count() > MAX_TEXT {
            return Err(NextcloudError::TooLong);
        }
        match self.ocs("PUT", &path, &[("message", text)], WITHIN) {
            Err(NextcloudError::Refused { status: 413, .. }) => Err(NextcloudError::TooLong),
            r => changed_by(token, r?),
        }
    }

    /// Delete message `id` of room `token`; as [`talk_edit`](Self::talk_edit) says what it is now.
    pub fn talk_delete_message(&self, token: &str, id: i64) -> Result<Option<ChatMessage>, NextcloudError> {
        let path = format!("{}/{}", chat_path(token)?, message_id(id)?);
        changed_by(token, self.ocs("DELETE", &path, &[], WITHIN)?)
    }

    /// Set (`on`) or take back the user's (`me`) reaction `emoji` on message `id`; the reactions of
    /// the message now, with who reacted (at most [`MAX_REACTORS`] names in all). A reaction
    /// already set is not an error.
    pub fn talk_react(&self, token: &str, id: i64, emoji: &str, on: bool, me: &str) -> Result<Vec<TalkReactors>, NextcloudError> {
        let path = reaction_path(token, id)?;
        if !reactable(emoji) {
            return Err(NextcloudError::Failed("Not a reaction".into()));
        }
        match self.ocs(if on { "POST" } else { "DELETE" }, &path, &[("reaction", emoji)], WITHIN) {
            Err(NextcloudError::Refused { status: 409, .. }) if on => self.talk_reactors(token, id, me),
            r => reactors_of(&r?.body, me),
        }
    }

    /// Message `id` of room `token` with the ones around it (Talk's `…/chat/<token>/<id>/context`,
    /// `chat-get-context`), read as a page of messages. A message the room doesn't have is an empty
    /// page, a room that is gone is [`NextcloudError::Gone`] as for any read. The messages are not
    /// the copy's to keep: they leave a hole between its pages. In `thread` alone, when it is given:
    /// a thread that is gone reads as a message that is.
    pub fn talk_context(&self, token: &str, id: i64, thread: Option<i64>) -> Result<Page, NextcloudError> {
        let path = format!("{}/{}/context", chat_path(token)?, message_id(id)?);
        let (limit, thread) = (CONTEXT.to_string(), thread.map(|t| t.to_string()));
        let mut fields = vec![("limit", limit.as_str()), ("setReadMarker", "0")];
        fields.extend(thread.as_deref().map(|t| ("threadId", t)));
        let r = match self.ocs("GET", &path, &fields, WITHIN) {
            Err(NextcloudError::Refused { status: 404, .. }) => return Ok(Page::default()),
            r => r?,
        };
        if matches!(r.status, 304 | 412) {
            return Ok(Page::default());
        }
        let read = read_of(&r.body, token)?;
        Ok(Page {
            messages: read.messages,
            changed: read.changed,
            unsettled: read.unsettled,
            polls: read.polls,
            threads_moved: read.threads_moved,
            reached: read.reached,
            given: read.given,
            ..Page::default()
        })
    }

    /// Who reacted to message `id`, with what; at most [`MAX_REACTORS`] names.
    pub fn talk_reactors(&self, token: &str, id: i64, me: &str) -> Result<Vec<TalkReactors>, NextcloudError> {
        let path = reaction_path(token, id)?;
        reactors_of(&self.ocs("GET", &path, &[], WITHIN)?.body, me)
    }
}

/// A message's number as a path part: positive only.
fn message_id(id: i64) -> Result<i64, NextcloudError> {
    if id > 0 { Ok(id) } else { Err(NextcloudError::Failed("not a Talk message".into())) }
}

fn reaction_path(token: &str, id: i64) -> Result<String, NextcloudError> {
    if !valid_token(token) {
        return Err(NextcloudError::Failed("not a Talk conversation".into()));
    }
    Ok(format!("apps/spreed/api/v1/reaction/{token}/{}", message_id(id)?))
}

/// The message an edit or a deletion made, out of its answer: 202 says nothing, 200 gives the
/// system message with the message as it is now.
fn changed_by(token: &str, r: Answer) -> Result<Option<ChatMessage>, NextcloudError> {
    if r.status != 200 {
        return Ok(None);
    }
    Ok(changed_of(token, &ocs_data(&r.body)?))
}

/// The most actors looked through for one reaction.
const MAX_READ_ACTORS: usize = 10_000;

mod polls;

pub(super) use polls::Ballots;
pub use polls::{poll_begun, poll_of};

#[cfg(test)]
mod around;
#[cfg(test)]
mod outgoing;
#[cfg(test)]
mod polls_tests;
#[cfg(test)]
mod tests;
