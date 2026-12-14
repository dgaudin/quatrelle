// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a message carries of the gestures made on it: its reactions, the message it answers, and
//! who reacted so. All of it read as hostile JSON.

use quatrelle_mime::rich::talk::talk_text;
use quatrelle_model::pim::teams::{ChatMessage, Quote, Reaction, Sender, one_line, reactable, short_line};

use super::messages::{markdown_of, message_of, objects_of};
use super::*;

/// The most kinds of reaction kept on a message.
pub(super) const MAX_KINDS: usize = 50;
/// The longest line of a quoted message, in characters.
pub(super) const QUOTE_CHARS: usize = 200;
/// The most names kept of who reacted.
pub(super) const MAX_REACTORS: usize = 100;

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
    let deleted = text(parent.get("messageType")) == "comment_deleted";
    let line = if deleted {
        String::new()
    } else {
        let said = talk_text(text(parent.get("message")), &objects_of(parent.get("messageParameters")), markdown_of(parent));
        short_line(&said.body.plain(), QUOTE_CHARS)
    };
    Some(Quote {
        id: id.to_string(),
        sender: sender_of(text(parent.get("actorType")), text(parent.get("actorId")), text(parent.get("actorDisplayName"))),
        line,
        deleted,
    })
}

/// The message a system message speaks of (a reaction, an edit, a deletion), as it is now.
pub(super) fn changed_of(token: &str, v: &Value) -> Option<ChatMessage> {
    message_of(token, v.get("parent").filter(|p| p.is_object())?)
}

/// Who reacted, out of the answer to a read, an add or a removal of a reaction (`reaction/<token>/<id>`):
/// an object of emoji to the actors. `users` are their names (at most [`MAX_REACTORS`]), `count`
/// all of them, `mine` whether an actor is the user `me`.
pub fn reactors_of(body: &[u8], me: &str) -> Result<Vec<Reaction>, NextcloudError> {
    let data = ocs_data(body)?;
    let Value::Object(all) = data else { return Ok(Vec::new()) };
    let reactions = all
        .iter()
        .filter(|(emoji, _)| reactable(emoji))
        .take(MAX_KINDS)
        .map(|(emoji, actors)| {
            let actors: Vec<&Value> = actors.as_array().into_iter().flatten().filter(|a| a.is_object()).take(MAX_READ_ACTORS).collect();
            let users = actors.iter().take(MAX_REACTORS).map(|a| name_of(a)).collect();
            let mine = !me.is_empty()
                && actors.iter().any(|a| text(a.get("actorType")) == "users" && word(text(a.get("actorId")), MAX_WORD).eq_ignore_ascii_case(me));
            let count = u32::try_from(actors.len()).unwrap_or(u32::MAX);
            Reaction { emoji: emoji.clone(), users, count, mine }
        })
        .filter(|r| r.count > 0)
        .collect();
    Ok(reactions)
}

/// The most actors counted of one reaction.
const MAX_READ_ACTORS: usize = 10_000;

/// An actor's name as it's shown, a guest or a user of another server marked as such.
fn name_of(actor: &Value) -> String {
    let sender = sender_of(text(actor.get("actorType")), text(actor.get("actorId")), text(actor.get("actorDisplayName")));
    let marked = match sender {
        Sender::User { name, .. } | Sender::App { name, .. } => name,
        Sender::Guest { name, .. } => format!("{name} (guest)").trim().to_string(),
        Sender::Federated { name, server, .. } if !server.is_empty() => format!("{name} ({server})"),
        Sender::Federated { name, .. } => name,
        Sender::Deleted | Sender::Nobody => String::new(),
    };
    one_line(&marked)
}
