// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Microsoft Teams chats as Quatrelle keeps them (read through Microsoft Graph by the network
//! layer): the chats and their members, the messages, the rows of the list, presence, pictures,
//! where the connection stands, and the caps on what a server can make Quatrelle hold. Pure: no
//! clock (times come in, in milliseconds since 1970) and no I/O, so it builds for wasm.

use serde::{Deserialize, Serialize};

mod files;
mod job;
mod meeting;
mod op;
pub mod outside;
mod settings;
mod text;
mod threads;

pub use files::*;
pub use job::{Event, Job};
pub use meeting::*;
pub use op::*;
pub use outside::{
    OUTSIDE_MAX, OutsideAddress, Reached, chat_of_meeting, foreign_drive, member_person, once_each, outside_address, outside_address_ok, own_domains,
    own_drive, own_drive_page, person_key, person_ok, personal_address, plain_domain, same_meeting, shown_image, teams_new_chat_link, typed_person,
};
pub use settings::*;
pub use text::{Block, BlockKind, ChatText, Run};
pub use threads::*;

/// The store's pseudo-account the Teams copy is kept under: its file is `Teams.quatrelle`.
pub const TEAMS_ACCOUNT: &str = "Teams";
/// What the store's pseudo-accounts of the settings kept on this computer start with: one per
/// Teams identity, `TeamsLocal-` and eight hex digits of a hash of it (never the identity itself).
pub const TEAMS_LOCAL_PREFIX: &str = "TeamsLocal-";
/// The permission to leave a Teams chat (the user's own membership removed; the administrator's
/// to grant, maybe). Never part of the chats' own, for the reason the meetings' isn't: asked for
/// apart, at a sign-in the user asks it at ([`Job::SignIn`]'s `leave`). While it is missing, the
/// worker says so ([`Status::PermissionMissing`] with it) and leaving isn't offered.
pub const TEAMS_LEAVE_SCOPE: &str = "https://graph.microsoft.com/ChatMember.ReadWrite";
/// The most characters of a name or topic shown ([`one_line`]).
pub const NAME_CHARS: usize = 80;
/// The longest id (chat, message, user, hosted content) kept; a longer one is refused.
pub const MAX_ID: usize = 512;
/// The most bytes of a message's body read and kept.
pub const MAX_BODY: usize = 256 << 10;
/// The most blocks (paragraphs, quotes, list items) kept of a message's text, and drawn of one:
/// the window lays a message out whole, a block at a time.
pub const MAX_BLOCKS: usize = 500;
/// The most attachments kept of a message.
pub const MAX_ATTACHMENTS: usize = 20;
/// The most mentions kept of a message.
pub const MAX_MENTIONS: usize = 50;
/// The most reactions kept of a message, and the most people kept for each.
pub const MAX_REACTIONS: usize = 100;
pub const MAX_REACTION_USERS: usize = 200;
/// The most members kept of a chat.
pub const MAX_MEMBERS: usize = 5_000;
/// The most chats kept.
pub const MAX_CHATS: usize = 20_000;
/// The most pages of one chat's messages read in a pass, and of the list of chats.
pub const MESSAGE_PAGES: usize = 200;
pub const CHAT_PAGES: usize = 400;
/// The most items (rows, messages, presences) one event carries.
pub const EVENT_ITEMS: usize = 50;
/// The messages an opened chat shows first, and the most the engine holds of one chat.
pub const OPEN_WINDOW: usize = 200;
pub const WINDOW_MAX: usize = 500;
/// The most hosted images read of a message, and the most bytes of one picture.
pub const HOSTED_PER_MESSAGE: usize = 20;
pub const MAX_PICTURE: usize = 10 << 20;
/// The most people whose presence is asked at once.
pub const PRESENCE_IDS: usize = 650;
/// The most words indexed of a message, the longest word indexed, and the most bytes of the index.
pub const INDEX_WORDS: usize = 2_000;
pub const INDEX_WORD_CHARS: usize = 64;
pub const INDEX_MAX: u64 = 512 << 20;
/// How far past the server's own time (its `Date`) a time it gives may be (one hour): a later one
/// would hold the next reads back.
pub const CLOCK_TOLERANCE_MS: i64 = 3_600_000;

/// The name of a chat that has none to show, in English (the interface translates it).
pub const NO_NAME: &str = "Teams conversation";

/// File › Options › Teams: whether it's on, the application and organisation signed in with, and
/// who signed in (no secret: the refresh token is in the system's keychain).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TeamsSettings {
    pub on: bool,
    /// The application (client) id registered in the organisation.
    pub client_id: String,
    /// The organisation signed in to: its id or domain, or `organizations`.
    pub tenant: String,
    pub signed_in: bool,
    /// Who signed in: display name, address, Graph object id and organisation id.
    pub name: String,
    pub address: String,
    pub object_id: String,
    pub tenant_id: String,
    /// The host of the user's OneDrive, which shared files are sent from.
    pub drive_host: Option<String>,
    /// Announce new messages, and only those sent to the user alone or naming them.
    pub notify: bool,
    pub notify_only_direct: bool,
    /// List the chats whose messages Graph refuses (mostly old ones the user is no longer in).
    pub show_unreadable: bool,
    /// Teams meetings are allowed: the permission to make them was given.
    pub meetings: bool,
    /// Leaving a group chat is allowed: the permission to ([`LEAVE_SCOPE`]) was given.
    pub leave: bool,
    /// Files may be sent to people outside the organisation: off, nothing can be attached where there is
    /// one (an organisation may not allow it, and Graph doesn't say so).
    pub files_outside: bool,
}

impl Default for TeamsSettings {
    fn default() -> TeamsSettings {
        TeamsSettings {
            on: false,
            client_id: String::new(),
            tenant: String::new(),
            signed_in: false,
            name: String::new(),
            address: String::new(),
            object_id: String::new(),
            tenant_id: String::new(),
            drive_host: None,
            notify: true,
            notify_only_direct: false,
            show_unreadable: false,
            meetings: false,
            leave: false,
            files_outside: true,
        }
    }
}

impl TeamsSettings {
    pub fn is_default(&self) -> bool {
        *self == TeamsSettings::default()
    }
}

/// What kind of chat it is, as Graph's `chatType` says.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ChatKind {
    #[default]
    OneOnOne,
    Group,
    Meeting,
    /// A Talk conversation anyone with the link can join.
    Public,
    /// A Talk conversation with oneself, for notes.
    NoteToSelf,
    /// A kind Graph doesn't name (`unknownFutureValue` today), by the name it gives when that's
    /// a plain word, else `unreadable`.
    Other {
        name: String,
    },
}

impl ChatKind {
    pub fn of_graph(chat_type: &str) -> ChatKind {
        match chat_type {
            "oneOnOne" => ChatKind::OneOnOne,
            "group" => ChatKind::Group,
            "meeting" => ChatKind::Meeting,
            other => {
                let plain = !other.is_empty() && other.len() <= 32 && other.bytes().all(|b| b.is_ascii_alphanumeric());
                ChatKind::Other { name: if plain { other.to_string() } else { "unreadable".to_string() } }
            }
        }
    }
}

/// A member of a chat.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub user_id: String,
    pub name: String,
    pub address: String,
    /// Its `@odata.type` without `#microsoft.graph.` (`aadUserConversationMember`,
    /// `anonymousGuestConversationMember`, …).
    pub kind: String,
    pub tenant_id: Option<String>,
    /// `owner`, `guest`, …
    pub roles: Vec<String>,
}

/// Who sent a message: a user (with what Graph says of them when it does), an application such as
/// a bot, or no one (a system message).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "from", rename_all = "camelCase")]
pub enum Sender {
    User {
        id: String,
        name: String,
        /// Graph's `userIdentityType` (`aadUser`, `anonymousGuest`, …).
        identity_type: Option<String>,
        tenant_id: Option<String>,
    },
    App {
        id: String,
        name: String,
    },
    /// A guest of a Talk conversation (no account on the server).
    Guest {
        id: String,
        name: String,
    },
    /// A user of another server, in a federated Talk conversation.
    Federated {
        id: String,
        name: String,
        server: String,
    },
    /// A user whose account is deleted.
    Deleted,
    #[default]
    Nobody,
}

/// The last message of a chat as the list of chats gives it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preview {
    pub sender: Sender,
    /// On one line.
    pub text: String,
    /// Milliseconds since 1970.
    pub at: i64,
    /// When the message expires, as [`ChatMessage::expires`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<i64>,
    /// It answers in a thread, which the service says.
    #[serde(default, skip_serializing_if = "is_false")]
    pub thread: bool,
}

/// A chat. Times are milliseconds since 1970.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chat {
    pub id: String,
    pub kind: ChatKind,
    pub topic: Option<String>,
    pub members: Vec<Member>,
    /// When the user last read it; none: never.
    pub last_read: Option<i64>,
    pub hidden: bool,
    /// No longer in the user's list (left, or deleted): kept to read.
    pub left: bool,
    /// Its messages are refused: when that was last tried.
    pub unreadable: Option<i64>,
    pub preview: Option<Preview>,
    pub last_activity: Option<i64>,
    /// Graph's `lastUpdatedDateTime`: moves when it's renamed or its members change.
    pub updated: Option<i64>,
    pub web_url: Option<String>,
    pub tenant_id: Option<String>,
    /// The link its meeting is joined by, when it is a meeting's and Graph says so
    /// ([`outside::assumed::JOIN_URL`]): one of Teams' own ([`teams_meeting_url`]), or none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join_url: Option<String>,
}

/// A message, or an event of the chat (someone added, the topic changed).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MessageKind {
    #[default]
    Message,
    System,
}

/// A person named in a message: `id` is the one the body's `<at id>` gives.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mention {
    pub id: u32,
    pub text: String,
    pub user_id: Option<String>,
}

/// A reaction and who reacted so (user ids).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reaction {
    pub emoji: String,
    pub users: Vec<String>,
    /// How many reacted so when `users` doesn't name them (Talk); 0 means `users.len()`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub count: u32,
    /// The user reacted so too, when `users` doesn't say (Talk).
    #[serde(default, skip_serializing_if = "is_false")]
    pub mine: bool,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// The message another one answers, as its reply shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quote {
    pub id: String,
    pub sender: Sender,
    /// Its text on one line, cut short.
    pub line: String,
    /// The quoted message was deleted.
    pub deleted: bool,
    /// The quoted message shares an image whose preview may be shown (Talk): its file's number
    /// and shape, the first such image of the message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<QuotedImage>,
    /// When the quoted message expires, as [`ChatMessage::expires`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<i64>,
}

/// An image a quoted message shares, as a quote shows it small: its file's number on the user's
/// own server and its shape.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuotedImage {
    pub file: String,
    pub preview: SharedPreview,
}

/// The shape of a shared image's preview, as its message says it: `width` and `height` are both
/// non-zero, or both zero when the server gave none or something unusable (the place held for
/// it is then a fixed one).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedPreview {
    pub width: u32,
    pub height: u32,
}

/// The longest line of a quoted message, in characters.
pub const QUOTE_CHARS: usize = 200;

/// What a deletion or an edit of a message does to the quotes of it that other messages carry:
/// a deleted message leaves no text there, an edited one shows its new beginning.
pub struct Requote<'a>(std::collections::HashMap<&'a str, &'a ChatMessage>);

impl<'a> Requote<'a> {
    /// What `changes` (messages as they are now) say: only the deleted and the edited ones count.
    pub fn of(changes: impl IntoIterator<Item = &'a ChatMessage>) -> Requote<'a> {
        Requote(changes.into_iter().filter(|m| m.deleted.is_some() || m.edited.is_some()).map(|m| (m.id.as_str(), m)).collect())
    }

    /// Whether no change has anything to say about a quote.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `m`'s quote brought up to date; whether it changed.
    pub fn apply(&self, m: &mut ChatMessage) -> bool {
        let Some(q) = m.quoted.as_mut().filter(|q| !q.deleted) else { return false };
        let Some(now) = self.0.get(q.id.as_str()) else { return false };
        if now.deleted.is_some() {
            (q.deleted, q.line) = (true, String::new());
            return true;
        }
        let line = short_line(&now.body.plain(), QUOTE_CHARS);
        if q.line == line {
            return false;
        }
        q.line = line;
        true
    }
}

/// What a message carries besides its text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Attachment {
    /// A shared file (OneDrive, SharePoint): its address, never fetched without the user's action, but
    /// for the image of one that is shown with its message ([`shown_image`]).
    File { id: String, name: String, url: String, size: Option<u64> },
    /// A file shared through Talk: where it lives on the server (`path`), a link to it, never
    /// fetched without the user's action.
    ///
    /// `preview`: the file is an image of the user's own server whose preview the window may ask
    /// for without a click (never one of another server's, nor one the server doesn't preview).
    Shared {
        id: String,
        name: String,
        path: Option<String>,
        link: Option<String>,
        size: Option<u64>,
        mime: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        preview: Option<SharedPreview>,
        /// A sound: the server says so (`audio/*`), or it was sent as a voice message. A hint for
        /// how it is shown: what it really is, its first bytes say once it is fetched.
        #[serde(default, skip_serializing_if = "is_false")]
        audio: bool,
        /// Sent as a voice message (Talk's `voice-message`), when the server says so.
        #[serde(default, skip_serializing_if = "is_false")]
        voice: bool,
        /// Whoever shared it asks that it not be saved (Nextcloud's `hide-download`): it opens, but
        /// nothing here offers to save it elsewhere.
        #[serde(default, skip_serializing_if = "is_false")]
        no_save: bool,
    },
    /// A poll of a Talk conversation: its number on the server
    /// ([`super::talk::poll_number`]) and its question on one line, all a message says of it; the
    /// rest is asked of the server.
    Poll { id: String, question: String },
    /// An image kept with the message (its hosted content).
    Hosted { id: String },
    /// A card, not shown.
    Card,
}

/// A message. Times are milliseconds since 1970.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: String,
    pub chat: String,
    pub sender: Sender,
    pub created: i64,
    /// Graph's `lastModifiedDateTime` (a reaction moves it too).
    pub modified: i64,
    pub edited: Option<i64>,
    pub deleted: Option<i64>,
    /// When it expires (Talk's `expirationTimestamp`): past it, the message goes from everywhere
    /// it is shown or kept, without a word. None: never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<i64>,
    pub kind: MessageKind,
    pub body: ChatText,
    pub mentions: Vec<Mention>,
    pub reactions: Vec<Reaction>,
    pub attachments: Vec<Attachment>,
    /// It couldn't be read: shown as a message that can't be.
    pub unshowable: bool,
    /// Sent without a notification (Talk's silent message); Teams leaves it false.
    #[serde(default)]
    pub silent: bool,
    /// The message this one answers (Talk).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quoted: Option<Quote>,
    /// This message can be answered (Talk's `isReplyable`).
    #[serde(default)]
    pub replyable: bool,
    /// Teams' own link to it (Graph's `webUrl`), kept only when it is a link to Teams
    /// ([`crate::ical::is_teams_chat_link`]) of at most [`MAX_MESSAGE_LINK`] bytes; copied, never
    /// opened by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_url: Option<String>,
    /// The thread it is in or begins, as far as it says ([`ChatMessage::in_thread`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadMark>,
}

/// The longest link to a message kept ([`ChatMessage::web_url`]), in bytes.
pub const MAX_MESSAGE_LINK: usize = 2_048;

impl ChatMessage {
    /// This message, said again as it is now, in the place of `before`, the same one: what never
    /// changes of a message and this doesn't say (when it expires, the thread it is in) stays.
    pub fn in_place_of(self, before: &ChatMessage) -> ChatMessage {
        ChatMessage { expires: self.expires.or(before.expires), thread: self.thread.or_else(|| before.thread.clone()), ..self }
    }

    /// What a one-line summary of the message says: its words, or when it has none the names of
    /// the files it shares and the questions of its polls (a Talk message that is only one).
    pub fn plain_or_files(&self) -> String {
        let text = self.body.plain();
        if !text.trim().is_empty() {
            return text;
        }
        let names: Vec<&str> = self
            .attachments
            .iter()
            .filter_map(|a| match a {
                Attachment::Shared { name, .. } | Attachment::File { name, .. } if !name.is_empty() => Some(name.as_str()),
                Attachment::Poll { question, .. } if !question.is_empty() => Some(question.as_str()),
                _ => None,
            })
            .collect();
        names.join(", ")
    }
}

/// What the list shows of a chat.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatRow {
    pub id: String,
    pub name: String,
    pub kind: ChatKind,
    pub last_line: String,
    /// The last message is from someone outside the organisation.
    pub last_external: bool,
    pub at: Option<i64>,
    pub unread: u32,
    pub hidden: bool,
    pub left: bool,
    pub unreadable: bool,
    /// A member is from outside the organisation.
    pub external: bool,
    /// None is known to be, and not everyone was checked: the members aren't read yet, or there are more
    /// than are read (Webex).
    #[serde(default)]
    pub unchecked: bool,
    pub members: u32,
    /// The other person's user id, in a one-to-one chat.
    pub person: Option<String>,
    /// A call is going on in it (Talk).
    #[serde(default)]
    pub call: bool,
    /// It is with people of another server (Talk).
    #[serde(default)]
    pub federated: bool,
    /// The account it belongs to, shown when there are several.
    #[serde(default)]
    pub source: Option<String>,
    /// The user marked it a favourite.
    #[serde(default)]
    pub favorite: bool,
    /// It is put away (Talk's archive).
    #[serde(default)]
    pub archived: bool,
    /// Its news is muted.
    #[serde(default)]
    pub muted: bool,
    /// Its link (Teams): the one built for the chat, else Graph's when it is a link to Teams; what
    /// "Copy link" and "Open in Teams" take for a row that isn't open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// Someone outside the organisation wrote in it, whom the user has neither written to nor accepted
    /// ([`Job::Vet`]) (Teams): its links and files stay off, and nothing is answered, until they do.
    #[serde(default, skip_serializing_if = "is_false")]
    pub stranger: bool,
    /// Who is in it is known, or Graph was asked and doesn't say (Teams). Not yet: whoever waits there can't be
    /// accepted, for want of knowing whom one would.
    #[serde(default, skip_serializing_if = "is_false")]
    pub members_said: bool,
    /// Another organisation made it (Teams): its members may not be given.
    #[serde(default, skip_serializing_if = "is_false")]
    pub foreign: bool,
    /// The link its meeting is joined by, as [`Chat::join_url`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join_url: Option<String>,
    /// Who is in it besides the user (Teams), those outside the organisation first, at most [`ROW_PEOPLE`].
    /// Nobody when Graph doesn't say all of them: a list that isn't whole is never passed for one that is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<RowPerson>,
}

/// The most people a row says.
pub const ROW_PEOPLE: usize = 20;

/// Someone in a chat, as its row says them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowPerson {
    /// On one line; someone outside, or their organisation, chose it.
    pub name: String,
    /// What tells them from another of that name: the address Graph gives them; without one, someone of the
    /// organisation's id in its directory, and nothing for someone outside.
    pub known_by: String,
    /// Not proven to be of the organisation ([`is_internal`]).
    pub outside: bool,
}

/// Whether someone is there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "presence", rename_all = "camelCase")]
pub enum Presence {
    Available,
    Busy,
    Away,
    DoNotDisturb,
    Offline,
    #[default]
    Unknown,
}

impl Presence {
    /// From Graph's `availability`.
    pub fn of_graph(availability: &str) -> Presence {
        match availability {
            "Available" | "AvailableIdle" => Presence::Available,
            "Busy" | "BusyIdle" => Presence::Busy,
            "Away" | "BeRightBack" => Presence::Away,
            "DoNotDisturb" => Presence::DoNotDisturb,
            "Offline" => Presence::Offline,
            _ => Presence::Unknown,
        }
    }
}

/// A picture to show: an image kept with a message, a user's photo, or an image from elsewhere
/// (fetched only when the user asks).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "camelCase")]
pub enum Picture {
    Hosted {
        chat: String,
        message: String,
        hosted: String,
    },
    Photo {
        user: String,
    },
    Outside {
        url: String,
    },
    /// The image of a file shared in a message, small when it can be had so ([`shown_image`] says which
    /// files have one): `attachment` is the file's id in the message.
    File {
        chat: String,
        message: String,
        attachment: String,
    },
    /// The preview of an image shared in a Talk room (`room`: its row's id), asked of the user's
    /// own server by the file's number, for what the window shows.
    Shared {
        room: String,
        file: String,
    },
    /// The avatar of Talk conversations, by its content
    /// ([`avatar_hash_ok`](super::talk::avatar_hash_ok)): those with the same share it.
    Avatar {
        hash: String,
    },
}

impl Picture {
    /// The Teams chat whose message shows it: it is shown, and asked for, only while that chat is open.
    pub fn of_chat(&self) -> Option<&str> {
        match self {
            Picture::Hosted { chat, .. } | Picture::File { chat, .. } => Some(chat),
            Picture::Photo { .. } | Picture::Outside { .. } | Picture::Shared { .. } | Picture::Avatar { .. } => None,
        }
    }
}

/// Where the connection to Teams stands.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum Status {
    #[default]
    SignedOut,
    SigningIn,
    /// The first copy: `done` of `of` chats.
    Copying {
        done: u32,
        of: u32,
    },
    UpToDate,
    Offline,
    SignInAgain,
    /// The organisation didn't grant this permission.
    PermissionMissing {
        scope: String,
    },
    /// Signed in, but the system has no keychain to remember it in.
    NoKeychain,
    Failed {
        why: String,
    },
}

/// Whether a bidi control drops out of a name or a link's text: embeddings, overrides and
/// isolates, and the marks (the Arabic letter mark too).
pub fn is_bidi(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}')
}

/// Whether a character shows nothing and only changes how the text around it reads: the bidi
/// controls, zero-width spaces and joiners, the word joiner and invisible operators, the soft
/// hyphen, the byte order mark, the Hangul fillers, the Mongolian vowel separator, the tag
/// characters. (Variation selectors stay: emoji need them.)
pub fn is_invisible(c: char) -> bool {
    is_bidi(c)
        || matches!(
            c,
            '\u{00AD}' | '\u{034F}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{2060}'..='\u{206F}'
                | '\u{3164}' | '\u{FEFF}' | '\u{FFA0}' | '\u{FFF9}'..='\u{FFFB}' | '\u{E0000}'..='\u{E007F}'
        )
}

/// A name or topic as it's shown: on one line (each run of whitespace one space), without control
/// or bidi characters, cut to [`NAME_CHARS`] characters ending in `…`.
pub fn one_line(text: &str) -> String {
    shown_line(text, NAME_CHARS)
}

/// `text` on one line as [`one_line`] makes it, but cut to `max` characters ending in `…`.
pub fn short_line(text: &str, max: usize) -> String {
    shown_line(text, max)
}

/// A message's first line as an announcement shows it: the text up to its first `\n`, then as
/// [`one_line`] makes it, but cut to `max` characters ending in `…`.
pub fn first_line(text: &str, max: usize) -> String {
    shown_line(text.split_once('\n').map_or(text, |(line, _)| line), max)
}

/// `text` on one line, without control or bidi characters, cut to `max` characters (the last a
/// `…` when it's cut).
fn shown_line(text: &str, max: usize) -> String {
    let mut out = String::new();
    if max == 0 {
        return out;
    }
    let mut chars = 0usize;
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            space = true;
            continue;
        }
        if c.is_control() || is_invisible(c) {
            continue;
        }
        if space && chars > 0 {
            out.push(' ');
            chars += 1;
        }
        space = false;
        out.push(c);
        chars += 1;
        if chars > max {
            break;
        }
    }
    if chars > max {
        let cut = out.char_indices().nth(max.saturating_sub(1)).map_or(out.len(), |(i, _)| i);
        out.truncate(cut);
        out.truncate(out.trim_end().len());
        out.push('…');
    }
    out
}

/// Whether a member is of the organisation `tenant`, as far as Graph proves it: an organisation
/// account (`aadUserConversationMember`) of that tenant (ignoring case), not a guest. Anything
/// unproven is outside.
pub fn is_internal(m: &Member, tenant: &str) -> bool {
    m.kind == "aadUserConversationMember"
        && !tenant.is_empty()
        && m.tenant_id.as_deref().is_some_and(|t| t.eq_ignore_ascii_case(tenant))
        && !m.roles.iter().any(|r| r.eq_ignore_ascii_case("guest"))
}

/// Whether a member can be @mentioned from Quatrelle: an organisation account
/// (`aadUserConversationMember`) of the tenant (ignoring case), guests included.
pub fn mentionable(m: &Member, tenant: &str) -> bool {
    m.kind == "aadUserConversationMember" && !tenant.is_empty() && m.tenant_id.as_deref().is_some_and(|t| t.eq_ignore_ascii_case(tenant))
}

/// Whether a message's sender is of the organisation `tenant`: by their membership of the chat
/// alone ([`is_internal`]). One the `members` don't have is outside whatever the message says of
/// them: a guest is an `aadUser` of the tenant too, and one who left is no longer a member; so is
/// everyone while the members couldn't be read. An application or no one isn't.
pub fn sender_internal(s: &Sender, members: &[Member], tenant: &str) -> bool {
    let Sender::User { id, .. } = s else { return false };
    members.iter().find(|m| m.user_id.eq_ignore_ascii_case(id)).is_some_and(|m| is_internal(m, tenant))
}

/// The name a chat is listed by, `me` being the user's own id: a one-to-one chat's other person; a
/// group's topic, else its other members' first names; any other's topic; else [`NO_NAME`].
pub fn row_name(chat: &Chat, me: &str) -> String {
    let topic = chat.topic.as_deref().map(one_line).filter(|t| !t.is_empty());
    let others = || chat.members.iter().filter(|m| !m.user_id.eq_ignore_ascii_case(me));
    let name = match chat.kind {
        ChatKind::OneOnOne => others().map(|m| one_line(&m.name)).find(|n| !n.is_empty()).or(topic),
        ChatKind::Group => topic.or_else(|| {
            let mut names = String::new();
            for first in others().filter_map(|m| one_line(&m.name).split(' ').next().map(str::to_string)).filter(|n| !n.is_empty()) {
                if !names.is_empty() {
                    names.push_str(", ");
                }
                names.push_str(&first);
                // Enough to fill the line: the rest would be cut.
                if names.chars().count() > NAME_CHARS {
                    break;
                }
            }
            Some(one_line(&names)).filter(|n| !n.is_empty())
        }),
        ChatKind::Meeting | ChatKind::Public | ChatKind::NoteToSelf | ChatKind::Other { .. } => topic,
    };
    name.unwrap_or_else(|| NO_NAME.to_string())
}

#[cfg(test)]
mod tests;
