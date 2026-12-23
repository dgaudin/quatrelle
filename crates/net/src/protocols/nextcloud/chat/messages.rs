// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A room's messages: read by long polling or as history, one sent, one found again by its
//! reference, the read marker; and a message read as hostile JSON.

use quatrelle_mime::rich::talk::{POLL, talk_text};
use quatrelle_model::pim::talk::{MAX_NAME, MAX_OBJECTS, MAX_SIDE, MAX_TEXT, POLL_QUESTION, POLLS_KEPT, Place, RichObject, poll_number};
use quatrelle_model::pim::teams::{Attachment, ChatMessage, MessageKind, THREAD_NAME, ThreadMark, short_line};

use super::gestures::{changed_of, quote_of, reactions_of};
use super::*;

/// The most messages Talk gives at once.
const MAX_LIMIT: u32 = 200;
/// The longest wait Talk's long polling takes, in seconds.
const MAX_WAIT: u32 = 30;
/// The messages looked through to find a send again.
const LOOK_BACK: u32 = 100;
/// The most messages read of an answer, whatever the server sends.
const MAX_READ: usize = 500;

/// What to ask of a room's chat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ask {
    /// Wait for what comes after `last_known` (long polling); else read what came before it.
    pub future: bool,
    pub last_known: Option<i64>,
    /// How long the server may wait for a new message, in seconds (0 to 30).
    pub timeout: u32,
    pub limit: u32,
    /// The call may show the user as online (Talk's default).
    pub status_update: bool,
    /// The server keeps a message's notification when it is read here (`chat-keep-notifications`).
    pub keep_notifications: bool,
    /// The messages of this thread alone, its first one among them; one that is gone is
    /// [`NextcloudError::ThreadGone`], never the room's end.
    pub thread: Option<i64>,
    /// How far everyone was last said to have read: a wait ends when that changes too, and only then is
    /// it said (`lastCommonReadId`, `chat-read-status`).
    pub common: Option<i64>,
}

/// What a room's chat answered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    /// Oldest first.
    pub messages: Vec<ChatMessage>,
    /// The id of the last message given (`X-Chat-Last-Given`): where to go on from.
    pub last_given: Option<i64>,
    /// The highest id of what the server gave, the messages left out as well: the copy goes on
    /// from there, so a message not shown is not asked for again.
    pub reached: i64,
    /// How many messages the server gave, those left out as well (a full page may have more before it).
    pub given: usize,
    /// The wait ended with nothing new (304).
    pub nothing_new: bool,
    /// The messages the system messages of the page speak of (a reaction, an edit, a deletion),
    /// as they are now, each with the number of the system message that says it: one per id, the
    /// highest system message wins. They are not messages of the page.
    pub changed: Vec<(i64, ChatMessage)>,
    /// The messages of the page whose text the server worded for the reader at the time
    /// (`{actor} …`, not a system message): worded again later, they may read differently.
    pub unsettled: Vec<i64>,
    /// The polls the page says someone voted in, or that ended, by number: at most
    /// [`POLLS_KEPT`], each once. Read again only while the window shows them (`gestures/polls.rs`).
    pub polls: Vec<i64>,
    /// The messages of the page, by number, that only say a thread was begun or renamed.
    pub threads_moved: Vec<i64>,
    /// How far the others have read (`X-Chat-Last-Common-Read`), when the server says it.
    pub common_read: Option<i64>,
    /// The room's lobby is closed to the user (412): there is nothing to read.
    pub lobby: bool,
}

/// How far everyone who shares it has read, by a chat answer's header.
fn common_read_said(r: &Answer) -> Option<i64> {
    r.header("X-Chat-Last-Common-Read").and_then(|v| v.trim().parse::<i64>().ok()).filter(|n| *n >= 0)
}

impl Nextcloud {
    /// A room's messages. A room that is gone is [`NextcloudError::Gone`]. The read marker and the
    /// message's notifications are left as they are, whatever `ask` says.
    pub fn talk_messages(&self, token: &str, ask: &Ask) -> Result<Page, NextcloudError> {
        let path = chat_path(token)?;
        let (limit, timeout) = (ask.limit.clamp(1, MAX_LIMIT).to_string(), ask.timeout.min(MAX_WAIT));
        let (last, wait) = (ask.last_known.map(|n| n.max(0).to_string()), timeout.to_string());
        let thread = ask.thread.map(|t| t.to_string());
        let mut fields = vec![
            ("lookIntoFuture", if ask.future { "1" } else { "0" }),
            ("limit", limit.as_str()),
            // Reading is not telling the sender the message was read, nor clearing its notification.
            ("setReadMarker", "0"),
            ("markNotificationsAsRead", "0"),
            ("includeLastKnown", "0"),
        ];
        if let Some(last) = &last {
            fields.push(("lastKnownMessageId", last));
        }
        if let Some(thread) = &thread {
            fields.push(("threadId", thread));
        }
        if ask.future {
            fields.push(("timeout", &wait));
        }
        let common = ask.common.map(|id| id.max(0).to_string());
        fields.extend(common.as_deref().map(|id| ("lastCommonReadId", id)));
        if !ask.status_update {
            fields.push(("noStatusUpdate", "1"));
        }
        // The wait is the server's to end; the request gets a little longer than it.
        let within = if ask.future { Duration::from_secs(u64::from(timeout) + 5) } else { WITHIN };
        let r = match self.ocs("GET", &path, &fields, within) {
            Err(NextcloudError::Refused { status: 404, .. }) => return Err(gone_of(ask.thread)),
            r => r?,
        };
        match r.status {
            304 => Ok(Page { nothing_new: true, ..Page::default() }),
            412 => Ok(Page { lobby: true, ..Page::default() }),
            _ => {
                let last_given = r.header("X-Chat-Last-Given").and_then(|v| v.trim().parse::<i64>().ok()).filter(|n| *n >= 0);
                let read = read_of(&r.body, token)?;
                Ok(Page {
                    messages: read.messages,
                    changed: read.changed,
                    unsettled: read.unsettled,
                    polls: read.polls,
                    threads_moved: read.threads_moved,
                    common_read: common_read_said(&r),
                    last_given,
                    reached: read.reached,
                    given: read.given,
                    ..Page::default()
                })
            }
        }
    }

    /// Send a message; `reference` ([`talk_reference`]) comes back with it, so a send whose answer
    /// was lost is found again by [`talk_sent`](Self::talk_sent). The id of the message made.
    /// Longer than the server takes: [`NextcloudError::TooLong`]. `place`: what it answers, the
    /// thread it is in or begins, and whether anyone is notified.
    pub fn talk_send(&self, token: &str, text: &str, reference: &str, place: &Place) -> Result<Option<i64>, NextcloudError> {
        self.talk_post(token, text, reference, place).map(|(id, _)| id)
    }

    /// [`talk_send`](Self::talk_send), with how far everyone had read as the server answered
    /// (`X-Chat-Last-Common-Read`), when it says it.
    pub(super) fn talk_post(&self, token: &str, text: &str, reference: &str, place: &Place) -> Result<(Option<i64>, Option<i64>), NextcloudError> {
        let path = chat_path(token)?;
        if text.trim().is_empty() {
            return Err(NextcloudError::Failed("There is nothing to send".into()));
        }
        if text.chars().count() > MAX_TEXT {
            return Err(NextcloudError::TooLong);
        }
        let reference = word(reference, 64);
        let place = place.clone().kept();
        let (reply, thread) = (place.reply_to.map(|id| id.to_string()), place.thread_sent().map(|id| id.to_string()));
        let mut fields = vec![("message", text), ("referenceId", reference.as_str())];
        fields.extend(reply.as_deref().map(|id| ("replyTo", id)));
        fields.extend(thread.as_deref().map(|id| ("threadId", id)));
        fields.extend(place.title_sent().map(|title| ("threadTitle", title)));
        if place.silent {
            fields.push(("silent", "true"));
        }
        let r = match self.ocs("POST", &path, &fields, WITHIN) {
            Err(NextcloudError::Refused { status: 413, .. }) => return Err(NextcloudError::TooLong),
            Err(NextcloudError::Refused { status: 404, .. }) => return Err(gone_of(place.thread)),
            r => r?,
        };
        let id = ocs_data(&r.body).map(|data| int(data.get("id"))).unwrap_or(0);
        Ok(((id > 0).then_some(id), common_read_said(&r)))
    }

    /// The id of the message sent with `reference`, if it got there: the last messages are read
    /// and those after `since` (the last id known before the send) looked through.
    pub fn talk_sent(&self, token: &str, reference: &str, since: i64) -> Result<Option<i64>, NextcloudError> {
        let path = chat_path(token)?;
        let limit = LOOK_BACK.to_string();
        let fields =
            [("lookIntoFuture", "0"), ("limit", limit.as_str()), ("setReadMarker", "0"), ("markNotificationsAsRead", "0"), ("noStatusUpdate", "1")];
        let r = match self.ocs("GET", &path, &fields, WITHIN) {
            Err(NextcloudError::Refused { status: 404, .. }) => return Err(NextcloudError::Gone),
            r => r?,
        };
        if r.status != 200 || reference.is_empty() {
            return Ok(None);
        }
        let data = ocs_data(&r.body)?;
        let found = data.as_array().into_iter().flatten().take(MAX_READ).find(|m| {
            let id = int(m.get("id"));
            id > since && id > 0 && text(m.get("referenceId")) == reference
        });
        Ok(found.map(|m| int(m.get("id"))))
    }

    /// Tell the server the user has read the room up to message `last`.
    pub fn talk_mark_read(&self, token: &str, last: i64) -> Result<(), NextcloudError> {
        let path = format!("{}/read", chat_path(token)?);
        if last <= 0 {
            return Ok(());
        }
        match self.ocs("POST", &path, &[("lastReadMessage", &last.to_string())], WITHIN) {
            Err(NextcloudError::Refused { status: 404, .. }) => Err(NextcloudError::Gone),
            r => r.map(|_| ()),
        }
    }
}

/// What a 404 says isn't there: the thread the request named, when it named one (the room may well be:
/// the list of rooms says when it is gone), else the room.
fn gone_of(thread: Option<i64>) -> NextcloudError {
    if thread.is_some() { NextcloudError::ThreadGone } else { NextcloudError::Gone }
}

/// The messages of a chat answer for room `token`, oldest first, at most [`MAX_READ`]; one that
/// can't be read is left out. Nothing for a token out of Talk's pattern. A fuzz target.
pub fn messages_of(body: &[u8], token: &str) -> Result<Vec<ChatMessage>, NextcloudError> {
    Ok(read_of(body, token)?.messages)
}

/// The messages that system messages of a chat answer speak of (a reaction, an edit, a deletion),
/// as they are now, one per message, at most [`MAX_CHANGES`]. A fuzz target.
pub fn changes_of(body: &[u8], token: &str) -> Result<Vec<ChatMessage>, NextcloudError> {
    Ok(read_of(body, token)?.changed.into_iter().map(|(_, m)| m).collect())
}

/// The most messages of changes kept together (a page's worth).
pub(super) const MAX_CHANGES: usize = MAX_READ;

/// `more` (each with the number of the system message that says it) put in `kept`, by message:
/// for one message the change of the highest system message wins, whichever was read first. At
/// most [`MAX_CHANGES`] messages are kept; one more is left out.
pub(super) fn merge_changes(kept: &mut std::collections::BTreeMap<i64, (i64, ChatMessage)>, more: Vec<(i64, ChatMessage)>) {
    for (at, change) in more {
        let Ok(id) = change.id.parse::<i64>() else { continue };
        use std::collections::btree_map::Entry;
        let room = kept.len() < MAX_CHANGES;
        match kept.entry(id) {
            Entry::Occupied(mut old) if old.get().0 < at => {
                old.insert((at, change));
            }
            Entry::Vacant(free) if room => {
                free.insert((at, change));
            }
            _ => {}
        }
    }
}

/// System messages that speak of another message and change it: Talk's own site doesn't show
/// them as lines, nor does Quatrelle; their `parent` is the message as it is now.
const CHANGES: [&str; 5] = ["reaction", "reaction_deleted", "reaction_revoked", "message_edited", "message_deleted"];
/// Other system messages that are not shown (a vote).
const HIDDEN: [&str; 1] = ["poll_voted"];
/// The system messages that say a poll changed (a vote, its end), told by their name: what type
/// their `poll` has is not relied on.
const POLL_CHANGES: [&str; 2] = ["poll_voted", "poll_closed"];
/// The system messages that say a thread was begun, or renamed: only that they came is read, the
/// threads are then asked for (`reading/threads.rs`).
const THREAD_CHANGES: [&str; 2] = ["thread_created", "thread_renamed"];
/// The system message that shares an object, and the kind of message a voice message is.
const OBJECT_SHARED: &str = "object_shared";
const VOICE_MESSAGE: &str = "voice-message";

/// What a chat answer holds.
#[derive(Default)]
pub(super) struct Read {
    pub(super) messages: Vec<ChatMessage>,
    pub(super) changed: Vec<(i64, ChatMessage)>,
    pub(super) unsettled: Vec<i64>,
    pub(super) polls: Vec<i64>,
    pub(super) threads_moved: Vec<i64>,
    pub(super) reached: i64,
    pub(super) given: usize,
}

/// What [`messages_of`] gives, with the highest id read, how many messages were read (those that
/// are not shown included) and the messages the system messages speak of.
pub(super) fn read_of(body: &[u8], token: &str) -> Result<Read, NextcloudError> {
    let data = ocs_data(body)?;
    if !valid_token(token) {
        return Ok(Read::default());
    }
    let mut read: Vec<(ChatMessage, Option<ChatMessage>, bool)> = data
        .as_array()
        .map(|all| {
            all.iter()
                .filter_map(|m| {
                    let system = text(m.get("systemMessage"));
                    let change = if CHANGES.contains(&system) { changed_of(token, m) } else { None };
                    Some((message_of(token, m)?, change, CHANGES.contains(&system) || HIDDEN.contains(&system)))
                })
                .take(MAX_READ)
                .collect()
        })
        .unwrap_or_default();
    read.sort_by_key(|(m, ..)| m.id.parse::<i64>().unwrap_or(0));
    let numbers = |of: fn(&Value) -> bool| {
        let said = data.as_array().into_iter().flatten().take(MAX_READ).filter(|m| of(m));
        let mut ids: Vec<i64> = said.map(|m| int(m.get("id"))).filter(|id| *id > 0).collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    };
    let unsettled = numbers(worded_for_reader);
    let threads_moved = numbers(|m| THREAD_CHANGES.contains(&text(m.get("systemMessage"))));
    let reached = read.last().and_then(|(m, ..)| m.id.parse::<i64>().ok()).unwrap_or(0);
    let given = read.len();
    let mut latest = std::collections::BTreeMap::new();
    for (at, change) in read.iter_mut().filter_map(|(m, change, _)| Some((m.id.parse::<i64>().ok()?, change.take()?))) {
        merge_changes(&mut latest, vec![(at, change)]);
    }
    let messages = read.into_iter().filter(|(.., hidden)| !hidden).map(|(m, ..)| m).collect();
    Ok(Read { messages, changed: latest.into_values().collect(), unsettled, polls: polls_said(&data), threads_moved, reached, given })
}

/// The polls the system messages of a chat answer speak of (a vote, an end), by number, each once,
/// at most [`POLLS_KEPT`]: the newest ones, whichever way the page goes.
fn polls_said(data: &Value) -> Vec<i64> {
    let mut said: Vec<(i64, i64)> = data
        .as_array()
        .into_iter()
        .flatten()
        .take(MAX_READ)
        .filter(|m| POLL_CHANGES.contains(&text(m.get("systemMessage"))))
        .filter_map(|m| {
            let poll = match m.pointer("/messageParameters/poll/id")? {
                Value::String(id) => poll_number(id),
                Value::Number(id) => id.as_i64().filter(|id| *id > 0),
                _ => None,
            };
            Some((int(m.get("id")), poll?))
        })
        .collect();
    said.sort_unstable_by(|a, b| b.cmp(a));
    let mut polls = Vec::new();
    for (_, poll) in said {
        if polls.len() < POLLS_KEPT && !polls.contains(&poll) {
            polls.push(poll);
        }
    }
    polls
}

/// The marker Talk leaves in a text it words for the reader at the time it is read.
const ACTOR_MARKER: &str = "{actor}";

/// Whether a message's text was worded by the server for its reader: not a system message, not
/// deleted, and the text names the `{actor}`. What it says can change (a file shared a moment
/// ago may not be visible to this account yet), so it is read again later.
pub(super) fn worded_for_reader(v: &Value) -> bool {
    text(v.get("systemMessage")).is_empty()
        && !matches!(text(v.get("messageType")), "system" | "comment_deleted")
        && text(v.get("message")).contains(ACTOR_MARKER)
}

/// One message of room `token`; `None` without a number or for a token out of Talk's pattern.
pub(super) fn message_of(token: &str, v: &Value) -> Option<ChatMessage> {
    let id = int(v.get("id"));
    if id <= 0 || !valid_token(token) {
        return None;
    }
    let created = millis(v.get("timestamp"));
    let objects = objects_of(v.get("messageParameters"));
    let deleted = text(v.get("messageType")) == "comment_deleted";
    let mut said = if deleted { Default::default() } else { talk_text(text(v.get("message")), &objects, markdown_of(v)) };
    if text(v.get("messageType")) == VOICE_MESSAGE {
        for file in &mut said.files {
            if let Attachment::Shared { audio, voice, .. } = file {
                (*audio, *voice) = (true, true);
            }
        }
    }
    let edited = Some(millis(v.get("lastEditTimestamp"))).filter(|at| *at > 0);
    // A poll put in the conversation is someone's message, however the server names it.
    let shared_poll = || said.files.iter().any(|a| matches!(a, Attachment::Poll { .. }));
    let system = match text(v.get("systemMessage")) {
        "" => false,
        OBJECT_SHARED => !shared_poll(),
        _ => true,
    };
    Some(ChatMessage {
        id: id.to_string(),
        chat: token.into(),
        sender: sender_of(text(v.get("actorType")), text(v.get("actorId")), text(v.get("actorDisplayName"))),
        created,
        modified: edited.unwrap_or(created).max(created),
        edited,
        deleted: deleted.then_some(created),
        expires: expires_of(v),
        kind: if system { MessageKind::System } else { MessageKind::Message },
        body: said.body,
        mentions: said.mentions,
        reactions: if deleted { Vec::new() } else { reactions_of(v) },
        attachments: said.files,
        unshowable: false,
        silent: flag(v.get("silent")),
        quoted: if system || deleted { None } else { quote_of(v) },
        replyable: !system && flag(v.get("isReplyable")),
        // Talk's link to a message is built from the room's token, never taken from the server.
        web_url: None,
        thread: thread_of(id, v),
    })
}

/// The thread message `id` says it is in, or begins: `threadId`, and, when the server says there is
/// one (`isThread`), its title and how many replies it has. Who begins one may say it in `metaData`
/// alone. A number the server can't have given is no thread, a title that shows nothing none.
fn thread_of(id: i64, v: &Value) -> Option<ThreadMark> {
    let begun = v.get("metaData");
    let titled = |v: Option<&Value>| Some(short_line(text(v), THREAD_NAME)).filter(|t| !t.is_empty());
    let title = titled(v.get("threadTitle")).or_else(|| titled(begun.and_then(|b| b.get("threadTitle"))));
    let said = flag(v.get("isThread"));
    let root = [int(v.get("threadId")), int(begun.and_then(|b| b.get("threadId")))].into_iter().find(|n| *n > 0);
    let root = root.or_else(|| said.then_some(id))?;
    Some(ThreadMark { root: root.to_string(), title, replies: said.then(|| count(v.get("threadReplies"))) })
}

/// When a message expires (`expirationTimestamp`, in seconds; 0: never), in milliseconds. What
/// isn't a date after the message's own (a negative number, one past the year 9999, a text) is no
/// end: the message stays.
pub(super) fn expires_of(v: &Value) -> Option<i64> {
    let end = int(v.get("expirationTimestamp"));
    (end > secs(v.get("timestamp")) && end <= MAX_SECS).then(|| end.saturating_mul(1000))
}

/// Whether a message's text is Markdown: its `markdown` flag, true when the server doesn't say
/// (a server before the flag writes Markdown).
pub(super) fn markdown_of(v: &Value) -> bool {
    v.get("markdown").is_none_or(|m| flag(Some(m)))
}

/// The objects a message's `messageParameters` name (an object, `[]` when there are none): at
/// most [`MAX_OBJECTS`], their keys as they are (the text points at them), the rest cleaned.
pub(super) fn objects_of(v: Option<&Value>) -> Vec<RichObject> {
    let Some(Value::Object(all)) = v else { return Vec::new() };
    all.iter()
        .filter(|(key, _)| key.chars().count() <= 128 && !key.chars().any(char::is_control))
        .take(MAX_OBJECTS)
        .map(|(key, o)| {
            let id = match o.get("id") {
                Some(Value::String(s)) => word(s, MAX_WORD),
                Some(Value::Number(n)) => n.to_string(),
                _ => String::new(),
            };
            let optional = |name: &str| Some(word(text(o.get(name)), MAX_WORD)).filter(|s| !s.is_empty());
            let size = match o.get("size") {
                Some(Value::Number(n)) => n.as_u64(),
                Some(Value::String(s)) => s.trim().parse().ok(),
                _ => None,
            };
            let kind = word(text(o.get("type")), 64);
            // A poll's name is its question: whole, it is what its card says until it is read.
            let name = if kind == POLL {
                short_line(text(o.get("name")), POLL_QUESTION)
            } else {
                one_line(text(o.get("name"))).chars().take(MAX_NAME).collect()
            };
            RichObject {
                key: key.clone(),
                kind,
                id,
                name,
                path: optional("path"),
                link: optional("link"),
                size,
                mime: optional("mimetype").map(|m| m.chars().take(255).collect()),
                server: optional("server"),
                // Only the word `yes`: a preview is not asked for on anything else.
                preview: text(o.get("preview-available")) == "yes",
                width: side(o.get("width")),
                height: side(o.get("height")),
                // Asked for in any of the ways a server writes a yes: it only takes an offer away.
                no_save: text(o.get("hide-download")) == "yes" || flag(o.get("hide-download")),
            }
        })
        .collect()
}

/// An image's side out of JSON: a whole number from 1 to [`MAX_SIDE`], as a number or a string of
/// digits; anything else (zero, a negative, a fraction, a huge number, a word) is none.
fn side(v: Option<&Value>) -> Option<u32> {
    let n = match v {
        Some(Value::Number(n)) => n.as_u64()?,
        Some(Value::String(s)) if !s.is_empty() && s.len() <= 10 && s.bytes().all(|b| b.is_ascii_digit()) => s.parse().ok()?,
        _ => return None,
    };
    u32::try_from(n).ok().filter(|n| (1..=MAX_SIDE).contains(n))
}
