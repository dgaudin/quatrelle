// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The types the Nextcloud tasks share: a server's address, the links of a Talk conversation,
//! the fields of an event a Talk meeting is made from, and what can go wrong.

use super::cloud::LinkPolicy;
use crate::ical::CalEvent;
use crate::pim::talk::{DESCRIPTION_DEFAULT, THREAD_GONE};
use serde::{Deserialize, Serialize};

/// What the keychain's name of a Nextcloud app password starts with ([`nextcloud_secret`]).
pub const NEXTCLOUD_SECRET: &str = "nextcloud";

/// Longest address (a server's or a Talk link) taken in.
const MAX_URL: usize = 2048;

/// The parts of a URL that matter here: scheme, lower-cased host, port, and what follows the
/// authority (path, query, fragment). `None` when it can't be read, or has credentials, control
/// characters or spaces.
struct Parts<'a> {
    scheme: &'static str,
    host: String,
    port: Option<u16>,
    rest: &'a str,
}

fn parts(url: &str) -> Option<Parts<'_>> {
    if url.len() > MAX_URL || url.chars().any(|c| c.is_control() || c.is_whitespace() || c == '\\') {
        return None;
    }
    let (scheme, after) = match strip_ci(url, "https://") {
        Some(r) => ("https", r),
        None => ("http", strip_ci(url, "http://")?),
    };
    let end = after.find(['/', '?', '#']).unwrap_or(after.len());
    let (authority, rest) = (after.get(..end)?, after.get(end..)?);
    if authority.contains('@') {
        return None;
    }
    let (host, port) = match authority.rfind(':') {
        Some(i) if !authority.get(i..).is_some_and(|t| t.contains(']')) => {
            let port = authority.get(i + 1..)?;
            let port = if port.is_empty() { None } else { Some(port.parse::<u16>().ok()?) };
            (authority.get(..i)?, port)
        }
        _ => (authority, None),
    };
    // A colon only inside an IPv6 address's brackets: elsewhere it would end the host.
    let ok = match host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        Some(v6) => !v6.is_empty() && v6.chars().all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '.')),
        None => !host.is_empty() && !host.starts_with(['.', '-']) && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')),
    };
    ok.then(|| Parts { scheme, host: host.to_ascii_lowercase(), port, rest })
}

fn strip_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| s.get(prefix.len()..)).flatten()
}

/// A Nextcloud server's address as it is kept: `https`, no credentials, query or fragment, no
/// trailing slash (`https://example.org/nextcloud` when it lives under a path); `None` when
/// it can't be one.
pub fn valid_nextcloud_base(s: &str) -> Option<String> {
    let p = parts(s.trim())?;
    if p.scheme != "https" || p.rest.contains(['?', '#']) {
        return None;
    }
    let path = p.rest.trim_end_matches('/');
    let port = p.port.map(|n| format!(":{n}")).unwrap_or_default();
    Some(format!("https://{}{port}{path}", p.host))
}

/// Whether this could be the token of a Talk conversation: 4 to 30 lower-case letters and digits.
pub fn valid_talk_token(t: &str) -> bool {
    (4..=30).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// The link that opens a Talk conversation on the server at `base`.
pub fn talk_link(base: &str, token: &str) -> String {
    format!("{base}/index.php/call/{token}")
}

/// What a Talk link is made of: the server's origin (`https://host[:port]`) and the conversation's
/// token; `None` unless it is an `https` link ending in `/call/<token>` (with or without
/// `/index.php`), at most 2048 bytes long.
pub fn talk_link_parts(link: &str) -> Option<(String, String)> {
    let p = parts(link)?;
    if p.scheme != "https" || p.rest.contains(['?', '#']) {
        return None;
    }
    let token = p.rest.rsplit('/').next()?;
    let before = p.rest.get(..p.rest.len() - token.len())?.strip_suffix("/call/")?;
    if !valid_talk_token(token) || before.contains("//") {
        return None;
    }
    let port = p.port.map(|n| format!(":{n}")).unwrap_or_default();
    Some((format!("https://{}{port}", p.host), token.to_string()))
}

/// The name under which the app password for the Nextcloud server at `base` is kept in the
/// system keychain (beside the account's id): [`NEXTCLOUD_SECRET`] and the server's origin,
/// `scheme://host[:port]`, the host in lower case and the port only when it isn't the scheme's
/// own. Two addresses have the same name exactly when they are of the same origin
/// ([`same_origin`]), so a sign-in on one server never reads, replaces or forgets another's. An
/// address that can't be read gets a name no server has.
pub fn nextcloud_secret(base: &str) -> String {
    let Some(p) = parts(base.trim()) else { return format!("{NEXTCLOUD_SECRET} ?") };
    let default = if p.scheme == "https" { 443 } else { 80 };
    let port = p.port.filter(|n| *n != default).map(|n| format!(":{n}")).unwrap_or_default();
    format!("{NEXTCLOUD_SECRET} {}://{}{port}", p.scheme, p.host)
}

/// Whether two addresses are of the same origin: same scheme, host (any letter case) and port
/// (the scheme's own when none is written). One that can't be read is of no origin.
pub fn same_origin(a: &str, b: &str) -> bool {
    let (Some(a), Some(b)) = (parts(a), parts(b)) else { return false };
    let port = |p: &Parts| p.port.unwrap_or(if p.scheme == "https" { 443 } else { 80 });
    a.scheme == b.scheme && a.host == b.host && port(&a) == port(&b)
}

/// What a Talk meeting is made from: an event's title and times, and whether it repeats.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TalkFields {
    pub title: String,
    /// Unix seconds.
    pub start: i64,
    pub end: i64,
    pub series: bool,
}

impl TalkFields {
    pub fn of(e: &CalEvent) -> TalkFields {
        TalkFields { title: e.summary.clone(), start: e.start, end: e.end.max(e.start), series: e.rrule.is_some() }
    }
}

/// A conversation as Talk made it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TalkMeeting {
    pub token: String,
    pub link: String,
}

/// What a Nextcloud server offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NextcloudCaps {
    /// Talk is installed.
    pub talk: bool,
    /// Talk can make a conversation that belongs to a calendar event.
    pub event_rooms: bool,
    /// Talk's chat can be used: `chat-v2`, `chat-read-marker` and `conversation-v4`.
    pub chat: bool,
    /// Rooms of other servers can be joined (`federation-v1`).
    pub federation: bool,
    /// Files shared in federated rooms can be listed (`federated-shared-items`).
    pub federated_files: bool,
    /// A notification isn't deleted when its message is read (`chat-keep-notifications`).
    pub keep_notifications: bool,
    /// The files shared in each room go in a folder of its own (`conversation-subfolders`, among
    /// the attachments' settings): those shared from here too, in Talk's own two calls.
    pub subfolders: bool,
    /// Messages can be reacted to (`reactions`).
    pub reactions: bool,
    /// Messages can be edited (`edit-messages`).
    pub edit_messages: bool,
    /// Messages can be deleted (`delete-messages`).
    pub delete_messages: bool,
    /// Messages can be deleted at any time, not only in their first hours
    /// (`delete-messages-unlimited`).
    pub delete_messages_unlimited: bool,
    /// A message can be read with what surrounds it (`chat-get-context`).
    pub chat_context: bool,
    /// A room can be marked read without naming a message (`chat-read-last`).
    pub chat_read_last: bool,
    /// A room says how far the others have read it (`chat-read-status`: `lastCommonReadMessage`),
    /// and the user shares how far they read too (`config.chat.read-privacy`): who keeps it to
    /// themselves isn't shown the others'.
    pub chat_read_status: bool,
    /// The server has the user status app (`capabilities.user_status.enabled`): people's presence
    /// can be read, and the user's own set.
    pub user_status: bool,
    /// Rooms can be marked favourite (`favorites`).
    pub favorites: bool,
    /// A room has its own notification level (`notification-levels`).
    pub notification_levels: bool,
    /// A room has its own setting for calls (`notification-calls`).
    pub notification_calls: bool,
    /// Rooms can be archived (`archived-conversations-v2`).
    pub archived: bool,
    /// A room can be marked unread (`chat-unread`).
    pub chat_unread: bool,
    /// A room has a description (`room-description`).
    pub room_description: bool,
    /// A room's history can be cleared (`clear-history`).
    pub clear_history: bool,
    /// A message can be remembered for later (`remind-me-later`).
    pub remind_me_later: bool,
    /// Messages can be pinned (`pinned-messages`).
    pub pinned_messages: bool,
    /// A room can be muted for a while (`mute-conversations`).
    pub mute: bool,
    /// A message can be answered in private (`private-reply`).
    pub private_reply: bool,
    /// Polls can be made and voted in (`talk-polls`).
    pub polls: bool,
    /// A sound can be shared as a voice message (`voice-message-sharing`).
    pub voice: bool,
    /// A group's conversation can be made with its people in one call
    /// (`conversation-creation-all`); else they are added one by one.
    pub create_all: bool,
    /// The user may make groups' conversations (`config.conversations.can-create`; true when the
    /// server doesn't say); else only conversations of two.
    pub create_groups: bool,
    /// Groups and e-mail addresses can be added to a conversation (`invite-groups-and-mails`).
    pub invite_groups: bool,
    /// Teams can be added to a conversation (`circles-support`).
    pub teams: bool,
    /// People of other servers can be added to a conversation (`config.federation`: `enabled`
    /// and `outgoing-enabled`).
    pub invite_servers: bool,
    /// Words can go with a file shared (`media-caption`), and it can be shared without anyone being
    /// notified.
    pub captions: bool,
    /// A text can be sent without anyone being notified (`silent-send`).
    pub silent: bool,
    /// The server sends messages later (`scheduled-messages`).
    pub later: bool,
    /// What was shared in a room can be listed by kind (`rich-object-list-media`).
    pub shared_items: bool,
    /// The user has a conversation with themself, for notes (`note-to-self`).
    pub note: bool,
    /// Rooms have an avatar (`avatar`).
    pub avatars: bool,
    /// A room can be made read-only (`read-only-rooms`).
    pub read_only_rooms: bool,
    /// A room can have a waiting room (`webinary-lobby`).
    pub lobby: bool,
    /// Messages can be made to expire (`message-expiration`).
    pub expiration: bool,
    /// Writing to everyone can be kept for moderators (`mention-permissions`).
    pub mention_rules: bool,
    /// A room can be opened to the server's users, who find it and join it (`listable-rooms`).
    pub open_rooms: bool,
    /// A room is opened to guests and given its password in one call
    /// (`conversation-creation-password`).
    pub room_password: bool,
    /// A room open to guests must have a password (`config.conversations.force-passwords`).
    pub force_passwords: bool,
    /// The longest description of a room, in characters (`config.conversations.description-length`,
    /// else [`DESCRIPTION_DEFAULT`]), never above
    /// [`MAX_DESCRIPTION`](crate::pim::teams::MAX_DESCRIPTION).
    pub description_max: u32,
    /// Who may write in a room is a right of its own (`chat-permission`).
    pub chat_permission: bool,
    /// Messages can be apart from the rest of a room, in threads (`threads`).
    pub threads: bool,
    /// The longest message, in characters (the server's `chat.max-length`, never above
    /// [`TALK_MAX_LENGTH`]).
    pub max_length: u32,
    /// Where files shared in a room are kept (the user's `attachments.folder`, see
    /// [`attachments_folder_or_default`]).
    pub attachments_folder: String,
    /// What public links the server allows (none, when it says nothing: copies only).
    #[serde(default)]
    pub links: LinkPolicy,
}

/// The longest message Talk takes, and the default of [`NextcloudCaps::max_length`].
pub const TALK_MAX_LENGTH: u32 = 32_000;
/// The folder files shared in Talk go to when the server doesn't say, or says something unsafe.
pub const TALK_FOLDER: &str = "/Talk";

impl Default for NextcloudCaps {
    fn default() -> NextcloudCaps {
        NextcloudCaps {
            talk: false,
            event_rooms: false,
            chat: false,
            federation: false,
            federated_files: false,
            keep_notifications: false,
            subfolders: false,
            reactions: false,
            edit_messages: false,
            delete_messages: false,
            delete_messages_unlimited: false,
            chat_context: false,
            chat_read_last: false,
            chat_read_status: false,
            user_status: false,
            favorites: false,
            notification_levels: false,
            notification_calls: false,
            archived: false,
            chat_unread: false,
            room_description: false,
            clear_history: false,
            remind_me_later: false,
            pinned_messages: false,
            mute: false,
            private_reply: false,
            polls: false,
            voice: false,
            create_all: false,
            create_groups: true,
            invite_groups: false,
            teams: false,
            invite_servers: false,
            captions: false,
            silent: false,
            later: false,
            shared_items: false,
            note: false,
            avatars: false,
            read_only_rooms: false,
            lobby: false,
            expiration: false,
            mention_rules: false,
            open_rooms: false,
            room_password: false,
            force_passwords: false,
            description_max: DESCRIPTION_DEFAULT,
            chat_permission: false,
            threads: false,
            max_length: TALK_MAX_LENGTH,
            attachments_folder: TALK_FOLDER.to_string(),
            links: LinkPolicy::default(),
        }
    }
}

/// The folder the server says shared files go to, or [`TALK_FOLDER`] when it is empty, contains `..`
/// or a control character, or is longer than 255 bytes.
pub fn attachments_folder_or_default(raw: &str) -> String {
    let bad = raw.trim().is_empty() || raw.len() > 255 || raw.chars().any(char::is_control) || raw.contains("..");
    if bad { TALK_FOLDER.to_string() } else { raw.to_string() }
}

/// What a refused login and password say: which, and the way through two-step verification.
const PASSWORD_REFUSED: &str = "Nextcloud refused this user name or password. If your account has two-step verification, use Sign in, or an app password from Nextcloud's security settings";

/// Why Nextcloud didn't do what was asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NextcloudError {
    /// The sign-in is gone or was refused.
    SignIn,
    /// The server has no Talk.
    NoTalk,
    Refused {
        status: u16,
        message: String,
    },
    /// The user name and password typed were refused (the account may have two-step
    /// verification).
    PasswordRefused,
    /// The connection failed or was cut before Nextcloud answered: no status, nothing refused.
    Network(String),
    Failed(String),
    /// The conversation or invitation isn't there any more (404).
    Gone,
    /// The thread isn't there any more (404 to what names one): its conversation may well be.
    ThreadGone,
    /// The message is longer than the server takes (413).
    TooLong,
    /// A file is bigger than Quatrelle takes (or than the server does: 413).
    TooBig,
    /// The server asks to wait (429, 503): for this many seconds, when it says.
    Busy {
        retry_after: Option<u64>,
    },
    /// A public link that may still be open on the server couldn't be taken off: which, and why.
    /// It is kept to be taken off again.
    LinkLeftOpen {
        link: super::cloud::LinkId,
        message: String,
    },
}

impl std::fmt::Display for NextcloudError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NextcloudError::SignIn => f.write_str("Sign in to Nextcloud again"),
            NextcloudError::NoTalk => f.write_str("This Nextcloud server doesn't have Talk"),
            NextcloudError::Refused { status, message } => write!(f, "Nextcloud answered {status}: {message}"),
            NextcloudError::PasswordRefused => f.write_str(PASSWORD_REFUSED),
            NextcloudError::Network(text) | NextcloudError::Failed(text) => f.write_str(text),
            NextcloudError::LinkLeftOpen { message, .. } => f.write_str(message),
            NextcloudError::Gone => f.write_str("This conversation is no longer there"),
            NextcloudError::ThreadGone => f.write_str(THREAD_GONE),
            NextcloudError::TooLong => f.write_str("This message is longer than the server takes"),
            NextcloudError::TooBig => f.write_str("This file is bigger than Quatrelle takes"),
            NextcloudError::Busy { .. } => f.write_str("The Nextcloud server is busy; try again in a moment"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_base_is_https_without_credentials_query_or_fragment() {
        assert_eq!(valid_nextcloud_base("https://cloud.example.org/").as_deref(), Some("https://cloud.example.org"));
        assert_eq!(valid_nextcloud_base("https://example.org/nextcloud").as_deref(), Some("https://example.org/nextcloud"));
        for bad in [
            "http://cloud.example.org",
            "https://u:p@cloud.example.org",
            "https://c.example.org/?a=1",
            "https://c.example.org/#x",
            "cloud.example.org",
            "",
        ] {
            assert_eq!(valid_nextcloud_base(bad), None, "{bad}");
        }
    }

    #[test]
    fn talk_links_are_read_back_whatever_their_form() {
        assert_eq!(talk_link("https://c.example.org", "abcd1234"), "https://c.example.org/index.php/call/abcd1234");
        for l in ["https://c.example.org/index.php/call/abcd1234", "https://c.example.org/call/abcd1234"] {
            assert_eq!(talk_link_parts(l), Some(("https://c.example.org".into(), "abcd1234".into())), "{l}");
        }
        for bad in [
            "http://c.example.org/call/abcd1234",
            "https://c.example.org/call/ABC",
            "https://c.example.org/call/abc",
            "https://c.example.org/call/a-b-c-d",
        ] {
            assert_eq!(talk_link_parts(bad), None, "{bad}");
        }
    }

    #[test]
    fn origins_compare_host_case_and_default_port() {
        assert!(same_origin("https://C.example.org", "https://c.example.org:443/x"));
        assert!(!same_origin("https://c.example.org", "https://c.example.org.evil.test"));
        assert!(!same_origin("https://c.example.org", "https://c.example.org:8443"));
        assert!(!same_origin("https://c.example.org", "not a url"));
    }

    /// A colon belongs in a host only inside the brackets of an IPv6 address: a port left empty
    /// after another colon made `corgttps:https` a host, and the address kept was no longer read
    /// as written (the fuzzer found it). Every address kept is read back as itself.
    #[test]
    fn a_colon_is_part_of_a_host_only_between_brackets() {
        for bad in ["https://corgttps:https://corgttps:4<", "https://a:b:/x", "https://a]:/x", "https://[a.org]"] {
            assert_eq!(valid_nextcloud_base(bad), None, "{bad}");
            assert!(!same_origin(bad, bad), "{bad}");
        }
        for good in ["https://[::1]:8443", "https://[::1]", "https://[fe80::1]/nc", "https://c.example.org:/nc"] {
            let kept = valid_nextcloud_base(good).unwrap_or_else(|| panic!("{good}"));
            assert!(same_origin(&kept, &kept) && same_origin(&kept, good), "{good} kept as {kept}");
        }
    }

    #[test]
    fn fields_never_end_before_they_start() {
        let e = CalEvent { summary: "Sync".into(), start: 200, end: 100, rrule: Some("FREQ=DAILY".into()), ..Default::default() };
        let f = TalkFields::of(&e);
        assert_eq!((f.title.as_str(), f.start, f.end, f.series), ("Sync", 200, 200, true));
    }

    #[test]
    fn hostile_addresses_are_refused_not_fatal() {
        for bad in ["https://", "https://:443", "https://a b.org", "https://é.org/\u{0}", &"https://a.org/".repeat(400)] {
            assert_eq!(valid_nextcloud_base(bad), None);
            assert_eq!(talk_link_parts(bad), None);
        }
    }
}
