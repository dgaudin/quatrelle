// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Nextcloud's Talk chat: rooms with their messages, the long poll (it never waits more
//! than [`Chat::wait_ms`], so a test never sleeps), a send (idempotent by `referenceId`, 413 past
//! the server's length), the read marker, invitations of other servers, a room that is gone, a
//! lobby (412), and a 429 on demand.

use super::*;

mod avatars;
mod entering;
mod gestures;
mod later;
mod members;
mod pins;
mod polls;
mod rooms;
mod rules;
mod shared;
mod threads;

pub use avatars::Avatars;
pub use entering::Doors;
pub use later::{FakeLater, Scheduling};
pub use members::Membership;
pub use polls::{FakePoll, Polls};
pub use rules::{Mishap, RuleBook};
pub use shared::SharedLists;
pub(super) use threads::Aim;
pub use threads::{FakeThread, ThreadBook};

/// The path every chat call starts with.
const SPREED: &str = "/ocs/v2.php/apps/spreed/api/";

/// A message of a room, as Talk gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub id: i64,
    pub actor_type: String,
    pub actor_id: String,
    pub actor_name: String,
    /// Seconds since 1970.
    pub timestamp: i64,
    pub text: String,
    pub parameters: Value,
    /// A system message's kind (`conversation_created`), empty for a comment.
    pub system: String,
    pub reference: String,
    /// The message this one replies to, as Talk's `parent`; null for none.
    pub parent: Value,
    /// The reactions, emoji and how many; Talk says `[]` for none.
    pub reactions: Vec<(String, u32)>,
    /// Which of them the user (`LOGIN`) set.
    pub mine: Vec<String>,
    /// The message was deleted: Talk keeps it as `comment_deleted`, its text and files gone.
    pub deleted: bool,
    /// When it was edited, seconds since 1970 (`lastEditTimestamp`); 0: never.
    pub edited: i64,
    /// When it expires, seconds since 1970 (`expirationTimestamp`); 0: never.
    pub expires: i64,
    /// It was sent as a voice message (`messageType` is `voice-message`).
    pub voice: bool,
    /// Nobody was notified of it (`silent`).
    pub silent: bool,
    /// The thread it is in, or begins (its own number); in none, the message it quotes, which it
    /// names all the same (`threadId`); 0: neither.
    pub thread: i64,
}

impl Message {
    /// A comment of a user of the server.
    pub fn said(id: i64, actor: &str, text: &str) -> Message {
        Message {
            id,
            actor_type: "users".into(),
            actor_id: actor.into(),
            actor_name: actor.into(),
            timestamp: 1_793_520_000 + id,
            text: text.into(),
            parameters: json!([]),
            system: String::new(),
            reference: String::new(),
            parent: Value::Null,
            reactions: Vec::new(),
            mine: Vec::new(),
            deleted: false,
            edited: 0,
            expires: 0,
            voice: false,
            silent: false,
            thread: 0,
        }
    }

    fn json(&self, token: &str) -> Value {
        let mut v = json!({
            "id": self.id, "token": token, "actorType": self.actor_type, "actorId": self.actor_id,
            "actorDisplayName": self.actor_name, "timestamp": self.timestamp, "message": self.text,
            "messageParameters": self.parameters, "systemMessage": self.system,
            "messageType": if self.system.is_empty() { "comment" } else { "system" }, "referenceId": self.reference,
            "expirationTimestamp": self.expires,
        });
        if !self.parent.is_null() {
            v["parent"] = self.parent.clone();
        }
        v["reactions"] =
            if self.reactions.is_empty() { json!([]) } else { Value::Object(self.reactions.iter().map(|(e, n)| (e.clone(), json!(n))).collect()) };
        if !self.mine.is_empty() {
            v["reactionsSelf"] = json!(self.mine);
        }
        if self.voice {
            v["messageType"] = json!("voice-message");
        }
        if self.silent {
            v["silent"] = json!(true);
        }
        if self.edited > 0 {
            v["lastEditTimestamp"] = json!(self.edited);
        }
        if self.deleted {
            v["messageType"] = json!("comment_deleted");
            v["message"] = json!("");
            v["messageParameters"] = json!([]);
        }
        v
    }
}

/// A room with its messages.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatRoom {
    pub token: String,
    pub name: String,
    pub kind: i64,
    /// Nothing can be written in it (`readOnly`).
    pub read_only: bool,
    /// The server a federated room is on, empty for a room of this one.
    pub remote: String,
    pub lobby: bool,
    /// The room was removed: every call about it is 404.
    pub gone: bool,
    pub last_read: i64,
    /// How far the others have read (`lastCommonReadMessage`); 0: the server says nothing of it.
    pub common_read: i64,
    /// Who of its members has it open, by their id, and when they last said so, in seconds since 1970
    /// (`sessionIds`, `lastPing`).
    pub open_at: Vec<(String, i64)>,
    /// Nobody but the user is counted in it: their own message is read by all as it is made.
    pub read_alone: bool,
    /// When the call in progress began, seconds since 1970; 0: no call.
    pub call_started: i64,
    pub messages: Vec<Message>,
    /// The other account of a conversation of two (kind 1): its status goes with the room.
    pub peer: String,
    /// The participants, as (actor type, actor id, name): what the participants list says (a room
    /// listed doesn't say how many there are).
    pub members: Vec<(String, String, String)>,
    /// The number (`attendeeId`) and the role (`participantType`) of each of `members`, in their
    /// order; one without is numbered by its place and has role 3.
    pub attendees: Vec<(i64, u8)>,
    /// The participants list is answered with this status (403…) instead; 0: as usual.
    pub people_refused: u16,
    /// The user's settings of the room, as Talk keeps them for a participant.
    pub favorite: bool,
    pub archived: bool,
    /// `notificationLevel` as set: 0 default (shown as 1), 1 always, 2 mentions, 3 never.
    pub level: u8,
    /// `notificationCalls` on.
    pub calls: bool,
    /// The user's `participantType`: 1 owner, 2 moderator, 3 user, 4 guest, 5 link guest, 6 guest moderator.
    pub participant_type: u8,
    pub can_leave: bool,
    pub can_delete: bool,
    pub description: String,
    /// When the sourdine ends, seconds since 1970; 0: none.
    pub muted_until: i64,
    /// The ids of the pinned messages, in the order they were pinned (the last is the newest).
    pub pinned: Vec<i64>,
    /// The reminders the user set here, as (message id, when it is due in seconds since 1970).
    pub reminders: Vec<(i64, i64)>,
    /// Every write to this room (a setting, leaving, deleting, clearing) is answered with this status.
    pub refuse: Option<u16>,
    /// The password asked of who comes by the link; empty: none.
    pub password: String,
    /// When the lobby ends (`lobbyTimer`), seconds since 1970; 0: when it is taken off.
    pub lobby_until: i64,
    /// `messageExpiration`, in seconds; 0: messages stay.
    pub expire_after: i64,
    /// `mentionPermissions`: 0 everyone writes to all, 1 moderators.
    pub mention_permissions: i64,
    /// `listable`: 0 its participants, 1 the server's users, 2 the guests' accounts too.
    pub listable: i64,
    /// `attributes`: 2 preserved, 4 classified, 8 channel, 16 announcement.
    pub attributes: i64,
    /// What it belongs to (`objectType`, `objectId`); empty: nothing.
    pub object: (String, String),
    /// `permissions`, what the user may do in it (128: write); 0: the room says nothing of it.
    pub permissions: i64,
    /// The user's messages to be sent later.
    pub laters: Vec<FakeLater>,
    /// What it says of them, in place of how many there are.
    pub scheduled_says: Option<Value>,
    /// `avatarVersion`; empty: the room says nothing of it.
    pub avatar_version: String,
    /// `isCustomAvatar`.
    pub custom_avatar: bool,
    /// Its threads.
    pub threads: Vec<FakeThread>,
}

impl Default for ChatRoom {
    fn default() -> ChatRoom {
        ChatRoom {
            token: String::new(),
            name: String::new(),
            kind: 0,
            read_only: false,
            remote: String::new(),
            lobby: false,
            gone: false,
            last_read: 0,
            common_read: 0,
            open_at: Vec::new(),
            read_alone: false,
            call_started: 0,
            messages: Vec::new(),
            peer: String::new(),
            members: Vec::new(),
            attendees: Vec::new(),
            people_refused: 0,
            favorite: false,
            archived: false,
            level: 0,
            calls: true,
            participant_type: 3,
            can_leave: true,
            can_delete: false,
            description: String::new(),
            muted_until: 0,
            pinned: Vec::new(),
            reminders: Vec::new(),
            refuse: None,
            password: String::new(),
            lobby_until: 0,
            expire_after: 0,
            mention_permissions: 0,
            listable: 0,
            attributes: 0,
            object: Default::default(),
            permissions: 0,
            laters: Vec::new(),
            scheduled_says: None,
            avatar_version: String::new(),
            custom_avatar: false,
            threads: Vec::new(),
        }
    }
}

impl ChatRoom {
    pub fn new(token: &str, name: &str, kind: i64) -> ChatRoom {
        ChatRoom { token: token.into(), name: name.into(), kind, ..ChatRoom::default() }
    }

    fn last_activity(&self) -> i64 {
        self.messages.iter().map(|m| m.timestamp).max().unwrap_or(0)
    }

    /// The room as Talk lists it; `statuses`: the status of the other of a conversation of two
    /// goes with it (what `includeStatus=1` asks for); `off`: the features the server lacks, whose
    /// fields it doesn't write.
    fn json(&self, statuses: Option<&Statuses>, off: &[&str]) -> Value {
        let last = self.messages.iter().max_by_key(|m| m.id);
        let unread = self.messages.iter().filter(|m| m.id > self.last_read).count();
        let mut room = json!({
            "token": self.token, "name": self.name, "displayName": self.name, "type": self.kind, "readOnly": i32::from(self.read_only),
            "hasCall": self.call_started > 0, "callStartTime": self.call_started.max(0), "lobbyState": i32::from(self.lobby), "notificationLevel": if self.level == 0 { 1 } else { self.level }, "lastReadMessage": self.last_read,
            "unreadMessages": unread, "unreadMention": false, "lastActivity": self.last_activity(),
            "lastMessage": last.map_or(json!([]), |m| self.said(m, off)),
        });
        if !self.remote.is_empty() {
            room["remoteServer"] = json!(self.remote);
        }
        room["participantType"] = json!(self.participant_type);
        room["canLeaveConversation"] = json!(self.can_leave);
        room["canDeleteConversation"] = json!(self.can_delete);
        let has = |feature: &str| !off.contains(&feature);
        if has("chat-read-status") {
            room["lastCommonReadMessage"] = json!(self.common_read);
        }
        if has("favorites") {
            room["isFavorite"] = json!(self.favorite);
        }
        if has("archived-conversations-v2") {
            room["isArchived"] = json!(self.archived);
        }
        if has("notification-calls") {
            room["notificationCalls"] = json!(i32::from(self.calls));
        }
        if has("room-description") {
            room["description"] = json!(self.description);
        }
        if has("pinned-messages") {
            room["lastPinnedId"] = json!(self.pinned.last().copied().unwrap_or(0));
        }
        if has("mute-conversations") {
            room["muteUntil"] = json!(self.muted_until);
        }
        room["hasPassword"] = json!(!self.password.is_empty());
        (room["objectType"], room["objectId"], room["attributes"]) = (json!(self.object.0), json!(self.object.1), json!(self.attributes));
        if self.permissions != 0 {
            room["permissions"] = json!(self.permissions);
        }
        if has("webinary-lobby") {
            room["lobbyTimer"] = json!(self.lobby_until);
        }
        if has("message-expiration") {
            room["messageExpiration"] = json!(self.expire_after);
        }
        if has("mention-permissions") {
            room["mentionPermissions"] = json!(self.mention_permissions);
        }
        if has("listable-rooms") {
            room["listable"] = json!(self.listable);
        }
        if has("scheduled-messages") {
            room["hasScheduledMessages"] = self.scheduled_said();
        }
        if has("avatar") && !self.avatar_version.is_empty() {
            (room["avatarVersion"], room["isCustomAvatar"]) = (json!(self.avatar_version), json!(self.custom_avatar));
        }
        if let (Some(statuses), 1, false) = (statuses, self.kind, self.peer.is_empty()) {
            for (k, v) in statuses.fields(&self.peer) {
                room[k] = v;
            }
        }
        room
    }

    /// The participants as Talk lists them, with their status when asked for; a guest has none.
    fn participants_json(&self, statuses: Option<&Statuses>) -> Value {
        let people: Vec<Value> = self
            .members
            .iter()
            .enumerate()
            .map(|(i, (kind, id, name))| {
                let (attendee, role) = self.attendee(i);
                let mut p = json!({"actorType": kind, "actorId": id, "displayName": name, "attendeeId": attendee, "participantType": role});
                let ping = self.open_at.iter().find(|(who, _)| who == id).map(|(_, at)| *at);
                (p["sessionIds"], p["lastPing"]) = (ping.map_or(json!([]), |_| json!(["one"])), json!(ping.unwrap_or(0)));
                if let (Some(statuses), "users") = (statuses, kind.as_str()) {
                    for (k, v) in statuses.fields(id) {
                        p[k] = v;
                    }
                }
                p
            })
            .collect();
        json!(people)
    }
}

/// An invitation to a room of another server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Invitation {
    pub id: i64,
    pub server: String,
    pub room: String,
    pub inviter: String,
    pub remote_token: String,
}

/// What the fake keeps of Talk's chat.
pub struct Chat {
    /// The capabilities say the chat can be used (and a few more).
    pub caps: bool,
    /// The server doesn't have `chat-get-context` (the rest of `caps` is there).
    pub no_context: bool,
    /// The server doesn't have `chat-read-last`.
    pub no_read_last: bool,
    /// What the user set for how far they have read (`config.chat.read-privacy`): 0 shown to the
    /// others, 1 kept to themselves; null: the server doesn't say.
    pub read_privacy: Value,
    /// The server deletes one's own message whatever its age (`delete-messages-unlimited`).
    pub delete_unlimited: bool,
    /// The server puts every room's files in one folder: `conversation-subfolders` is `false`
    /// among its attachments' settings (Talk writes it there, never among its features).
    pub no_subfolders: bool,
    /// The longest message taken, in characters.
    pub max_length: usize,
    pub rooms: Vec<ChatRoom>,
    pub invitations: Vec<Invitation>,
    /// Given as `X-Nextcloud-Talk-Modified-Before`, when not 0.
    pub modified_before: i64,
    /// How many calls, first, are answered 429 (`Retry-After: 7`).
    pub busy: usize,
    /// How long a wait with nothing new lasts, in milliseconds, whatever the timeout asked.
    pub wait_ms: u64,
    /// A wait that says how far everyone had read is ended at once, though that hasn't changed.
    pub hasty_marks: bool,
    /// The next send is kept but its answer is lost: the connection closes.
    pub lose_next_send: bool,
    /// A message with this in it breaks the server (500), which keeps none of it: a database that can't
    /// write an emoji.
    pub breaks_on: Option<&'static str>,
    /// The list of rooms redirects to this address.
    pub redirect_rooms_to: Option<String>,
    /// The id of the next message.
    pub next_message: i64,
    /// What time it is for the limits on editing (a day) and deleting (six hours) one's own
    /// message, seconds since 1970; 0: no limit.
    pub now: i64,
    /// The next edit or deletion is made but answered 202, with nothing to say of it.
    pub answer_202: bool,
    /// The next edit or deletion is made but its answer is lost: the connection closes.
    pub lose_next_change: bool,
    /// What `…/chat/<token>/mentions` offers, as Talk writes each (`id`, `label`, `source`,
    /// `mentionId`…), those whose label starts with the search first.
    pub mentionable: Vec<Value>,
    /// The features (capabilities) this server lacks: its capabilities leave them out, their
    /// routes are a 404 and the room's fields for them are not written.
    pub features_off: Vec<&'static str>,
    /// The server is Talk 26 or later and has `mute-conversations` (only the development branch
    /// does, as of Talk 25.0.9).
    pub mute: bool,
    /// Every write asked for, as (method, path after `…/api/`), refused or not.
    pub written: Vec<(String, String)>,
    /// How many conversations of two the server has made (a second `POST` finds the first).
    pub rooms_made: u32,
    /// The polls.
    pub polls: Polls,
    /// How groups are made and people taken in.
    pub membership: Membership,
    /// A room open to guests must have a password (`config.conversations.force-passwords`).
    pub force_passwords: bool,
    /// `config.conversations.description-length`; none: the server doesn't say.
    pub description_max: Option<u64>,
    /// How messages to be sent later are taken.
    pub scheduling: Scheduling,
    /// How what is shared is listed.
    pub shared: SharedLists,
    /// How a room's settings are changed.
    pub rules: RuleBook,
    /// How the user is let in open rooms.
    pub doors: Doors,
    /// The rooms' avatars.
    pub avatars: Avatars,
    /// How threads are begun and changed.
    pub threads: ThreadBook,
}

impl Chat {
    /// The writes asked for, (method, path), in order.
    /// The features the server lacks, the sourdine (Talk 26) among them unless [`Chat::mute`].
    pub(super) fn absent(&self) -> Vec<&'static str> {
        let mut off = self.features_off.clone();
        if !self.mute {
            off.push("mute-conversations");
        }
        off
    }

    pub(crate) fn writes(&self) -> Vec<(String, String)> {
        self.written.clone()
    }
}

impl Default for Chat {
    fn default() -> Chat {
        Chat {
            caps: false,
            no_context: false,
            no_read_last: false,
            read_privacy: json!(0),
            delete_unlimited: false,
            no_subfolders: false,
            max_length: 32_000,
            rooms: Vec::new(),
            invitations: Vec::new(),
            modified_before: 0,
            busy: 0,
            wait_ms: 0,
            hasty_marks: false,
            lose_next_send: false,
            breaks_on: None,
            redirect_rooms_to: None,
            next_message: 1_000,
            now: 0,
            answer_202: false,
            lose_next_change: false,
            mentionable: Vec::new(),
            features_off: Vec::new(),
            mute: false,
            written: Vec::new(),
            rooms_made: 0,
            polls: Polls::default(),
            membership: Membership::default(),
            force_passwords: false,
            description_max: None,
            scheduling: Scheduling::default(),
            shared: SharedLists::default(),
            rules: RuleBook::default(),
            doors: Doors::default(),
            avatars: Avatars::default(),
            threads: ThreadBook::default(),
        }
    }
}

/// The parameters of a request: its query, then its form.
pub(super) fn params(target: &str, body: &[u8]) -> Vec<(String, String)> {
    let query = target.split_once('?').map_or("", |(_, q)| q);
    let form = String::from_utf8_lossy(body);
    query.split('&').chain(form.split('&')).filter_map(|kv| kv.split_once('=')).map(|(k, v)| (unpct(k), unpct(&v.replace('+', " ")))).collect()
}

fn field<'a>(sent: &'a [(String, String)], name: &str) -> Option<&'a str> {
    sent.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

pub(super) fn form_pairs(body: &[u8]) -> Vec<(String, String)> {
    params("", body)
}

pub(super) fn form_json(body: &[u8]) -> Value {
    Value::Object(params("", body).into_iter().map(|(k, v)| (k, Value::String(v))).collect())
}

impl Data {
    /// Whether this path is Talk's chat (and not the conversations of an appointment).
    pub(super) fn is_chat(method: &str, path: &str) -> bool {
        path.starts_with(&format!("{SPREED}v1/"))
            || (method == "GET" && path == format!("{SPREED}v4/room"))
            || (method == "GET"
                && path.strip_prefix(&format!("{SPREED}v4/room/")).is_some_and(|t| {
                    let t = t.strip_suffix("/participants").unwrap_or(t);
                    !t.is_empty() && !t.contains('/')
                }))
            || (method != "GET" && Data::is_room_write(method, path))
            || path
                .strip_prefix(&format!("{SPREED}v4/room/"))
                .is_some_and(|rest| Data::is_member_write(method, rest) || Data::is_rule_write(method, rest))
            || path.strip_prefix(SPREED).is_some_and(|rest| Data::is_entering(method, rest))
    }

    /// A call to Talk's chat.
    pub(super) fn chat_call(&mut self, method: &str, path: &str, target: &str, body: &[u8]) -> (u16, Value) {
        if self.chat.busy > 0 {
            self.chat.busy -= 1;
            self.headers_out.push(("Retry-After".into(), "7".into()));
            return ocs(429, json!({}));
        }
        let rest = path.strip_prefix(SPREED).unwrap_or_default();
        if method != "GET" {
            self.chat.written.push((method.to_string(), rest.to_string()));
        }
        let parts: Vec<&str> = rest.split('/').collect();
        let sent = params(target, body);
        let get = |name: &str| field(&sent, name);
        match (method, parts.as_slice()) {
            (_, ["v4", which @ ..]) if Data::is_entering(method, rest) => self.entering_call(method, which, &sent),
            ("GET", ["v1", "room", token, "avatar"]) => self.avatar_call(token),
            ("GET", ["v4", "room"]) => self.rooms_list(get("modifiedSince"), get("includeStatus") == Some("1")),
            ("GET", ["v4", "room", token]) => match self.chat.rooms.iter().find(|r| r.token == *token && !r.gone) {
                Some(room) => ocs(200, room.json((get("includeStatus") == Some("1")).then_some(&self.statuses), &self.chat.absent())),
                None => ocs(404, json!({})),
            },
            ("GET", ["v4", "room", token, "participants"]) => match self.chat.rooms.iter().find(|r| r.token == *token && !r.gone) {
                Some(room) if room.people_refused != 0 => ocs(room.people_refused, json!({})),
                Some(room) => ocs(200, room.participants_json((get("includeStatus") == Some("1")).then_some(&self.statuses))),
                None => ocs(404, json!({})),
            },
            ("POST", ["v4", "room"]) if members::is_group(body) => self.make_group(body),
            ("POST", ["v4", "room"]) => self.one_to_one(&sent),
            (_, ["v4", "room", token, what @ ("participants" | "attendees" | "moderators")]) => self.member_call(method, token, what, &sent, body),
            ("GET", ["v1", "federation", "invitation"]) => {
                let all: Vec<Value> = self.chat.invitations.iter().map(invitation_json).collect();
                ocs(200, json!(all))
            }
            (_, ["v1", "federation", "invitation", id]) => self.answer_invitation(method, id),
            (_, ["v4", "room", token, what @ ..]) if rest.strip_prefix("v4/room/").is_some_and(|r| Data::is_rule_write(method, r)) => {
                self.rule_call(method, token, what, &sent, body)
            }
            (_, ["v4", "room", token, rest @ ..]) => self.room_write(method, token, rest, &sent),
            ("GET", ["v1", "chat", "subscribed-threads"]) => self.followed_threads(&sent),
            (_, ["v1", "poll", token, rest @ ..]) => self.poll_call(method, token, rest, body),
            (_, ["v1", "reaction", token, id]) => self.reaction_call(method, token, id, &sent),
            (_, ["v1", "chat", token, rest @ ..]) => {
                let Some(at) = self.chat.rooms.iter().position(|r| r.token == *token && !r.gone) else { return ocs(404, json!({})) };
                match (method, rest) {
                    ("GET", []) => self.receive(at, &sent),
                    ("POST", []) => self.send(at, &sent),
                    ("GET", [id, "context"]) => self.context(at, id, &sent),
                    ("POST" | "DELETE", [id, "pin"]) => self.pin_call(at, method, id, &sent),
                    ("DELETE", [id, "pin", "self"]) => self.hide_pin(at, id),
                    ("GET", ["share"]) if get("objectType") == Some("pinned") => self.shared(at, &sent),
                    ("GET", ["share"]) => self.share_items(at, &sent),
                    ("GET", ["share", "overview"]) => self.share_overview(at, &sent),
                    (_, ["threads", rest @ ..]) => self.thread_call(at, method, rest, &sent),
                    ("POST", ["attachment"]) => self.attachment_call(at, false, body),
                    ("POST", ["attachment", "folder"]) => self.attachment_call(at, true, body),
                    (_, ["schedule"]) => self.schedule_call(at, method, None, &sent, body),
                    (_, ["schedule", id]) => self.schedule_call(at, method, Some(id), &sent, body),
                    ("POST" | "GET" | "DELETE", [id, "reminder"]) => self.reminder_call(at, method, id, &sent),
                    ("PUT", [id]) => self.edit_mine(at, id, &sent),
                    ("DELETE", []) => self.clear_history(at),
                    ("DELETE", ["read"]) => self.mark_unread(at),
                    ("DELETE", [id]) => self.delete_mine(at, id),
                    ("GET", ["mentions"]) => {
                        let search = get("search").unwrap_or_default().to_lowercase();
                        let limit = get("limit").and_then(|n| n.parse().ok()).unwrap_or(20);
                        let label = |v: &Value| v["label"].as_str().unwrap_or_default().to_lowercase();
                        let found: Vec<&Value> = self.chat.mentionable.iter().filter(|v| label(v).starts_with(&search)).take(limit).collect();
                        ocs(200, json!(found))
                    }
                    ("POST", ["read"]) if self.chat.rooms[at].lobby && !self.chat.rooms[at].moderated() => ocs(412, json!({})),
                    ("POST", ["read"]) => {
                        let last = get("lastReadMessage").and_then(|n| n.parse().ok()).unwrap_or(0);
                        self.chat.rooms[at].last_read = last;
                        ocs(200, json!([]))
                    }
                    _ => ocs(405, json!({})),
                }
            }
            _ => ocs(405, json!({})),
        }
    }

    fn rooms_list(&mut self, since: Option<&str>, with_status: bool) -> (u16, Value) {
        if let Some(to) = self.chat.redirect_rooms_to.clone() {
            self.headers_out.push(("Location".into(), format!("{to}{SPREED}v4/room?format=json")));
            return (302, Value::Null);
        }
        let since: i64 = since.and_then(|s| s.parse().ok()).unwrap_or(-1);
        let statuses = with_status.then_some(&self.statuses);
        let rooms: Vec<Value> =
            self.chat.rooms.iter().filter(|r| !r.gone && r.last_activity() > since).map(|r| r.json(statuses, &self.chat.absent())).collect();
        if self.chat.modified_before != 0 {
            self.headers_out.push(("X-Nextcloud-Talk-Modified-Before".into(), self.chat.modified_before.to_string()));
        }
        self.headers_out.push(("X-Nextcloud-Talk-Federation-Invites".into(), self.chat.invitations.len().to_string()));
        ocs(200, json!(rooms))
    }

    /// A room's messages. How far everyone has read goes with an answer to who said what they knew of it
    /// (`lastCommonReadId`) alone; another value than that ends a wait, with no message. A 304 has no
    /// header to say it in.
    fn receive(&mut self, at: usize, sent: &[(String, String)]) -> (u16, Value) {
        let get = |name: &str| field(sent, name);
        let off = self.chat.absent();
        let room = &self.chat.rooms[at];
        if room.lobby {
            return ocs(412, json!({}));
        }
        let thread = match self.asked_thread(at, sent) {
            Ok(thread) => thread,
            Err(gone) => return gone,
        };
        let number = |name: &str| get(name).and_then(|n| n.parse::<i64>().ok());
        let said = number("lastCommonReadId").filter(|_| room.common_read > 0 && !off.contains(&"chat-read-status"));
        let mark = said.map(|_| ("X-Chat-Last-Common-Read".to_string(), room.common_read.to_string()));
        let limit = usize::try_from(number("limit").unwrap_or(100).clamp(1, 200)).unwrap_or(100);
        let known = number("lastKnownMessageId").unwrap_or(0);
        let mut sorted: Vec<&Message> = room.messages.iter().collect();
        Data::only_of(&mut sorted, thread);
        sorted.sort_by_key(|m| m.id);
        if get("lookIntoFuture") == Some("1") {
            let fresh: Vec<&Message> = sorted.into_iter().filter(|m| m.id > known).take(limit).collect();
            let Some(last) = fresh.last().map(|m| m.id) else {
                if said.is_some_and(|said| said != room.common_read || self.chat.hasty_marks) {
                    self.headers_out.extend(mark);
                    return ocs(200, json!([]));
                }
                std::thread::sleep(std::time::Duration::from_millis(self.chat.wait_ms));
                return (304, Value::Null);
            };
            self.headers_out.extend(mark);
            self.headers_out.push(("X-Chat-Last-Given".into(), last.to_string()));
            return ocs(200, json!(fresh.iter().map(|m| room.said(m, &off)).collect::<Vec<_>>()));
        }
        // History: the newest first, those before `lastKnownMessageId` when it is given.
        self.headers_out.extend(mark);
        let older: Vec<&Message> = sorted.into_iter().rev().filter(|m| known == 0 || m.id < known).take(limit).collect();
        if let Some(oldest) = older.last() {
            self.headers_out.push(("X-Chat-Last-Given".into(), oldest.id.to_string()));
        }
        ocs(200, json!(older.iter().map(|m| room.said(m, &off)).collect::<Vec<_>>()))
    }

    /// A message with the ones around it, as Talk's `…/chat/<token>/<id>/context`: `limit` of them
    /// (half before it), 404 for one the room, or the thread asked for, doesn't have.
    fn context(&mut self, at: usize, id: &str, sent: &[(String, String)]) -> (u16, Value) {
        let off = self.chat.absent();
        let thread = match self.asked_thread(at, sent) {
            Ok(thread) => thread,
            Err(gone) => return gone,
        };
        let room = &self.chat.rooms[at];
        let limit = field(sent, "limit").and_then(|n| n.parse::<usize>().ok()).unwrap_or(50).clamp(1, 200);
        let mut sorted: Vec<&Message> = room.messages.iter().collect();
        Data::only_of(&mut sorted, thread);
        sorted.sort_by_key(|m| m.id);
        let Some(i) = id.parse::<i64>().ok().and_then(|id| sorted.iter().position(|m| m.id == id)) else { return ocs(404, json!({})) };
        let from = i.saturating_sub(limit / 2);
        let around: Vec<Value> = sorted.iter().skip(from).take(limit).map(|m| room.said(m, &off)).collect();
        ocs(200, json!(around))
    }

    fn send(&mut self, at: usize, sent: &[(String, String)]) -> (u16, Value) {
        let get = |name: &str| field(sent, name);
        let text = get("message").unwrap_or_default().to_string();
        let reference = get("referenceId").unwrap_or_default().to_string();
        if text.chars().count() > self.chat.max_length {
            return ocs(413, json!({}));
        }
        if self.chat.breaks_on.is_some_and(|it| text.contains(it)) {
            return (500, Value::Null);
        }
        let off = self.chat.absent();
        let room = &self.chat.rooms[at];
        // Whoever waits outside writes nothing.
        if room.lobby && !room.moderated() {
            return ocs(412, json!({}));
        }
        if let Some(m) = room.messages.iter().find(|m| !reference.is_empty() && m.reference == reference) {
            return ocs(200, room.said(m, &off));
        }
        self.chat.next_message += 1;
        let mut message = Message::said(self.chat.next_message, LOGIN, &text);
        message.reference = reference;
        message.silent = matches!(get("silent"), Some("true" | "1"));
        let number = |name: &str| get(name).and_then(|n| n.parse::<i64>().ok()).filter(|n| *n > 0);
        let aim = Aim { reply_to: number("replyTo"), thread: number("threadId"), title: get("threadTitle").map(str::to_string) };
        let id = match self.chat.put_message(at, message, &aim) {
            Ok(id) => id,
            Err(refused) => return refused,
        };
        let room = &mut self.chat.rooms[at];
        room.last_read = id;
        if room.read_alone {
            room.common_read = id;
        }
        if room.common_read > 0 {
            self.headers_out.push(("X-Chat-Last-Common-Read".into(), room.common_read.to_string()));
        }
        if std::mem::take(&mut self.chat.lose_next_send) {
            return (0, Value::Null);
        }
        let room = &self.chat.rooms[at];
        ocs(201, room.messages.iter().find(|m| m.id == id).map_or(Value::Null, |m| room.said(m, &off)))
    }

    fn answer_invitation(&mut self, method: &str, id: &str) -> (u16, Value) {
        let Some(at) = id.parse::<i64>().ok().and_then(|id| self.chat.invitations.iter().position(|i| i.id == id)) else {
            return ocs(404, json!({}));
        };
        let invitation = self.chat.invitations.remove(at);
        match method {
            "POST" => {
                let mut room = ChatRoom::new(&invitation.remote_token, &invitation.room, 2);
                room.remote = invitation.server;
                let json = room.json(None, &self.chat.absent());
                self.chat.rooms.push(room);
                ocs(200, json)
            }
            "DELETE" => ocs(200, json!([])),
            _ => ocs(405, json!({})),
        }
    }
}

fn invitation_json(i: &Invitation) -> Value {
    json!({
        "id": i.id, "state": 0, "remoteServerUrl": i.server, "remoteToken": i.remote_token, "roomName": i.room,
        "inviterDisplayName": i.inviter, "inviterCloudId": format!("{}@{}", i.inviter, i.server),
    })
}
