// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A Nextcloud server of an account: whether it is up and has Talk, the sign-ins that give an
//! app password (Login Flow v2 through the browser, or a login and password typed), its
//! revocation, Talk's conversations ([`talk`]) over Nextcloud's OCS API, and what Client Push
//! announces ([`push`]).
//!
//! Answers are hostile input: capped, read as JSON in bounded fields, the server's words cleaned
//! before they are shown. The addresses a sign-in hands out (the page to open, where to poll,
//! the server signed in to) must be of the client's own origin, or the sign-in is refused and
//! nothing is kept. Passwords travel in a [`Secret`]; neither they, the poll token nor the page
//! to open (it carries a token) is ever logged: the log says which request, to which server, and
//! the status it got.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use quatrelle_model::job::Secret;
use quatrelle_model::pim::talk::DESCRIPTION_DEFAULT;
use quatrelle_model::pim::teams::MAX_DESCRIPTION;
use quatrelle_model::{NextcloudCaps, NextcloudError, TALK_MAX_LENGTH, attachments_folder_or_default, same_origin, valid_nextcloud_base};
use quatrelle_shield::{Sealed, Zeroizing};
use serde_json::Value;

use crate::NetError;
use crate::http::{self, Request, Response, Url, form, pct};

mod chat;
mod clock;
mod cloud;
mod cut;
mod push;
mod talk;
mod webdav;
pub(crate) use webdav::temp_beside;

use clock::ServerClock;

pub(crate) use chat::worker as chat_worker;
pub use chat::{
    Ask, NoteMessage, NotesAnswer, Page, Rooms, ThreadSaid, avatar_emoji_of, changes_of, found_of, hits_of, invitations_of, laters_of, listed_of,
    members_begun, members_of, messages_of, note_message_of, notes_of, overview_of, own_of, people_of, pinned_of, poll_begun, poll_of, predefined_of,
    preview_kind, reactors_of, rooms_of, shared_of, suggestions_of, talk_reference, threads_of,
};
pub use cloud::{files_found_of, link_of, link_policy_of, listing_of};
pub(crate) use push::{PushEnd, PushLimits, PushNews, PushRun, spawn_channel};
pub use push::{PushEndpoints, PushOffer, PushRefused, PushSignal, push_endpoints_of, push_frames_of, push_signal_of};
pub use webdav::{FEDERATED_FILES, MAX_DOWNLOAD, MAX_UPLOAD, NUMBERED_MAX};

/// The longest status (`status.php`) read.
const MAX_STATUS: usize = 16 << 10;
/// The longest Login Flow answer read.
const MAX_FLOW: usize = 64 << 10;
/// The longest OCS answer read but the capabilities.
const MAX_ANSWER: usize = 64 << 10;
/// The longest answer of Talk's chat read: a page of messages, or the list of rooms.
const MAX_CHAT: usize = 8 << 20;
/// The longest capabilities read: a server with many apps says much.
const MAX_CAPABILITIES: usize = 256 << 10;
/// The most kept of the server's words.
const MAX_TEXT: usize = 300;
/// The longest login name taken (as the account keeps it).
const MAX_LOGIN: usize = 255;
/// The longest app password or poll token taken, in bytes.
const MAX_SECRET: usize = 1024;
/// How long a request may take, all of it: connection, redirects and answer.
const WITHIN: Duration = Duration::from_secs(30);
/// The poll of a sign-in through the browser, as the log names it.
const POLL: &str = "login flow poll";
/// A typed password exchanged for an app password, as the log names it.
const EXCHANGE: &str = "app password exchange";

/// A client of a Nextcloud server.
pub struct Nextcloud {
    /// The server's address, without a trailing slash.
    base: String,
    /// What it signs in with.
    auth: Option<Sign>,
    /// The user's own id on the server, when it was read (`cloud/user`): the name of their files
    /// and of the author of their messages. Behind a sign-in through an identity provider it is not
    /// the login. Until it is known the login stands in for it.
    user_id: Option<String>,
    /// What the date of each answer is told to, when someone keeps the server's time.
    clock: Option<Arc<ServerClock>>,
}

/// How a client signs in.
enum Sign {
    /// The login and app password (Basic).
    App { login: String, password: Sealed },
    /// The account's own access token (Bearer). `expires_at` is when it stops being good (Unix
    /// seconds); `refused` is raised when the server turns it down before that.
    Token { token: Sealed, expires_at: i64, refused: Arc<AtomicBool> },
}

/// What an OCS call got: a status the caller reads (2xx, 304, 412), the body, the headers.
#[derive(Debug)]
pub struct Answer {
    pub status: u16,
    pub body: Vec<u8>,
    headers: Vec<(String, String)>,
}

impl Answer {
    /// A header's value, its name in any case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// A sign-in through the browser under way: the page to open, and where and with what to ask
/// whether it is done. Its `Debug` shows neither the page (it carries a token) nor the token.
#[derive(Clone)]
pub struct LoginFlow {
    /// The page to open in the browser, of the server's own origin.
    pub login: String,
    poll_endpoint: String,
    poll_token: Sealed,
}

impl fmt::Debug for LoginFlow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoginFlow")
            .field("login", &"<redacted>")
            .field("poll_endpoint", &self.poll_endpoint)
            .field("poll_token", &self.poll_token)
            .finish()
    }
}

impl Nextcloud {
    /// A client of the server at `base`; `None` unless it is a usable `https` address
    /// ([`valid_nextcloud_base`]).
    pub fn new(base: &str) -> Option<Nextcloud> {
        valid_nextcloud_base(base).map(|base| Nextcloud { base, auth: None, user_id: None, clock: None })
    }

    /// A client of the server at `base` as it is, `http` taken: the tests' fake.
    #[cfg(test)]
    pub(crate) fn on(base: &str) -> Nextcloud {
        Nextcloud { base: base.trim_end_matches('/').into(), auth: None, user_id: None, clock: None }
    }

    /// This client, signed in with `login` and an app password.
    pub fn with_app_password(self, login: &str, password: Secret) -> Nextcloud {
        Nextcloud { auth: Some(Sign::App { login: login.into(), password: Sealed::new(password.0.as_bytes()) }), ..self }
    }

    /// This client, signed in with the account's access `token` (Bearer), `user` being the user's
    /// id on the server. A 401 before `expires_at` (Unix seconds) raises `refused`: the token was
    /// turned down. After it, the token had just expired, and nothing is raised.
    pub fn with_token(self, token: Secret, user: &str, expires_at: i64, refused: Arc<AtomicBool>) -> Nextcloud {
        Nextcloud { auth: Some(Sign::Token { token: Sealed::new(token.0.as_bytes()), expires_at, refused }), user_id: Some(user.into()), ..self }
    }

    /// Whether this client is signed in (with an app password or a token).
    pub fn signed(&self) -> bool {
        self.auth.is_some()
    }

    /// The `Authorization` of this client's sign-in, if it has one.
    /// In a copy that wipes itself; a secret that can't be opened gives none (the call fails
    /// signed out, never with an empty password).
    fn authorization(&self) -> Option<Zeroizing<String>> {
        match self.auth.as_ref()? {
            Sign::App { login, password } => password.open_str(|p| basic(login, p)),
            Sign::Token { token, .. } => token.open_str(|t| Zeroizing::new(format!("Bearer {t}"))),
        }
    }

    /// This client, with the user's own id on the server (as [`Nextcloud::user_id`] read it).
    pub fn with_user_id(self, id: &str) -> Nextcloud {
        Nextcloud { user_id: Some(id.into()), ..self }
    }

    /// This client, telling `clock` what time the server's answers say it is.
    pub(crate) fn with_clock(self, clock: Arc<ServerClock>) -> Nextcloud {
        Nextcloud { clock: Some(clock), ..self }
    }

    /// Whether this client knows the user's id (a token's always does).
    pub fn knows_user_id(&self) -> bool {
        self.user_id.is_some()
    }

    /// The user's own id on the server (`GET cloud/user`, signed in): not always the login, which
    /// an identity provider may have chosen. A usable id is a non-empty text of at most
    /// [`MAX_LOGIN`] characters without a control character or a `/`; anything else is refused.
    pub fn user_id(&self) -> Result<String, NextcloudError> {
        let r = self.ocs("GET", "cloud/user", &[], WITHIN)?;
        let data = ocs_data(&r.body)?;
        usable_user_id(data.get("id")).ok_or_else(|| NextcloudError::Failed("Nextcloud didn't say who the user is".into()))
    }

    /// The user's own id on the server, asked for when it isn't known: never the login in its place.
    pub(super) fn own_id(&self) -> Result<String, NextcloudError> {
        self.user_id.clone().map_or_else(|| self.user_id(), Ok)
    }

    /// Whether the server is a Nextcloud ready for use: installed, not in maintenance.
    pub fn status(&self) -> Result<(), NextcloudError> {
        let r = self.send(&Request::get(&format!("{}/status.php", self.base), MAX_STATUS), "status")?;
        if !r.ok() {
            return Err(refusal(&r));
        }
        let v: Value = serde_json::from_slice(&r.body).unwrap_or_default();
        if v.get("installed") != Some(&Value::Bool(true)) {
            return Err(NextcloudError::Failed("This address isn't a Nextcloud server ready for use".into()));
        }
        if v.get("maintenance") == Some(&Value::Bool(true)) {
            return Err(NextcloudError::Failed("The Nextcloud server is in maintenance; try again later".into()));
        }
        Ok(())
    }

    /// What the server offers: Talk with its conversations of API v4 (`conversation-v4`),
    /// whether a conversation can belong to an event and be unbound from it
    /// (`unbind-conversation`), whether the user status app is on (`user_status`, whatever Talk
    /// says), and what public links may be ([`link_policy_of`]). Never read from a version number.
    pub fn capabilities(&self) -> Result<NextcloudCaps, NextcloudError> {
        let data = self.capabilities_data()?;
        let features: Vec<&str> =
            data.pointer("/capabilities/spreed/features").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
        let has = |feature: &str| features.contains(&feature);
        let talk = has("conversation-v4");
        let config = data.pointer("/capabilities/spreed/config");
        let setting = |path: &str| config.and_then(|c| c.pointer(path)).and_then(Value::as_bool);
        // 0: the user lets the others see how far they have read. Anything else said is no.
        let shares_reading = config.and_then(|c| c.pointer("/chat/read-privacy")).is_none_or(|p| p.as_i64() == Some(0));
        let max_length = config
            .and_then(|c| c.pointer("/chat/max-length"))
            .and_then(Value::as_u64)
            .map(|n| u32::try_from(n).unwrap_or(TALK_MAX_LENGTH).clamp(1, TALK_MAX_LENGTH))
            .unwrap_or(TALK_MAX_LENGTH);
        let description_max = config
            .and_then(|c| c.pointer("/conversations/description-length"))
            .and_then(Value::as_u64)
            .filter(|n| *n > 0)
            .map_or(DESCRIPTION_DEFAULT, |n| u32::try_from(n.min(u64::try_from(MAX_DESCRIPTION).unwrap_or(2_000))).unwrap_or(DESCRIPTION_DEFAULT));
        let folder = config.and_then(|c| c.pointer("/attachments/folder")).and_then(Value::as_str).unwrap_or_default();
        Ok(NextcloudCaps {
            talk,
            event_rooms: talk && has("unbind-conversation"),
            chat: talk && has("chat-v2") && has("chat-read-marker"),
            federation: talk && has("federation-v1"),
            federated_files: talk && has("federated-shared-items"),
            keep_notifications: talk && has("chat-keep-notifications"),
            // Among the attachments' settings, not the features.
            subfolders: talk && setting("/attachments/conversation-subfolders") == Some(true),
            reactions: talk && has("reactions"),
            edit_messages: talk && has("edit-messages"),
            delete_messages: talk && has("delete-messages"),
            delete_messages_unlimited: talk && has("delete-messages-unlimited"),
            chat_context: talk && has("chat-get-context"),
            chat_read_last: talk && has("chat-read-last"),
            chat_read_status: talk && has("chat-read-status") && shares_reading,
            user_status: data.pointer("/capabilities/user_status/enabled").and_then(Value::as_bool) == Some(true),
            favorites: talk && has("favorites"),
            notification_levels: talk && has("notification-levels"),
            notification_calls: talk && has("notification-calls"),
            archived: talk && has("archived-conversations-v2"),
            chat_unread: talk && has("chat-unread"),
            room_description: talk && has("room-description"),
            clear_history: talk && has("clear-history"),
            remind_me_later: talk && has("remind-me-later"),
            pinned_messages: talk && has("pinned-messages"),
            mute: talk && has("mute-conversations"),
            private_reply: talk && has("private-reply"),
            polls: talk && has("talk-polls"),
            voice: talk && has("voice-message-sharing"),
            create_all: talk && has("conversation-creation-all"),
            create_groups: setting("/conversations/can-create") != Some(false),
            invite_groups: talk && has("invite-groups-and-mails"),
            teams: talk && has("circles-support"),
            invite_servers: talk && setting("/federation/enabled") == Some(true) && setting("/federation/outgoing-enabled") == Some(true),
            captions: talk && has("media-caption"),
            silent: talk && has("silent-send"),
            later: talk && has("scheduled-messages"),
            shared_items: talk && has("rich-object-list-media"),
            note: talk && has("note-to-self"),
            avatars: talk && has("avatar"),
            read_only_rooms: talk && has("read-only-rooms"),
            lobby: talk && has("webinary-lobby"),
            expiration: talk && has("message-expiration"),
            mention_rules: talk && has("mention-permissions"),
            open_rooms: talk && has("listable-rooms"),
            room_password: talk && has("conversation-creation-password"),
            force_passwords: talk && setting("/conversations/force-passwords") == Some(true),
            description_max,
            chat_permission: talk && has("chat-permission"),
            threads: talk && has("threads"),
            max_length,
            attachments_folder: attachments_folder_or_default(folder),
            links: link_policy_of(&data),
        })
    }

    /// The capabilities' data (`ocs.data`: `version` and `capabilities`), as hostile JSON.
    fn capabilities_data(&self) -> Result<Value, NextcloudError> {
        self.capabilities_data_in(WITHIN)
    }

    /// [`capabilities_data`](Self::capabilities_data), answered within `within`.
    fn capabilities_data_in(&self, within: Duration) -> Result<Value, NextcloudError> {
        // Asked signed in when it is: Talk tells only its users what it offers.
        let mut req = self.ocs_as("GET", "cloud/capabilities", None, None);
        if let Some(authorization) = self.authorization() {
            req = req.header("Authorization", &authorization);
        }
        req.max = MAX_CAPABILITIES;
        self.answer_in(&req, "capabilities", within)
    }

    /// Start a sign-in through the browser (Login Flow v2): the page to open and where to poll,
    /// both of this server's origin. No credential goes with it.
    pub fn login_flow_start(&self) -> Result<LoginFlow, NextcloudError> {
        // Nextcloud names the app password after the User-Agent: `http` sends Quatrelle's.
        let req = Request::post(&format!("{}/index.php/login/v2", self.base), "application/x-www-form-urlencoded", Vec::new(), MAX_FLOW);
        let r = self.send(&req, "login flow")?;
        if !r.ok() {
            return Err(refusal(&r));
        }
        login_flow_of(&r.body, &self.base)
    }

    /// Whether the sign-in in the browser is done: the login and app password it gave, `None`
    /// while it isn't (404). Its server must be this one.
    pub fn login_flow_poll(&self, flow: &LoginFlow) -> Result<Option<(String, Secret)>, NextcloudError> {
        // A flow read for another server never polls this one, nor that one with this one's.
        if !same_origin(&flow.poll_endpoint, &self.base) {
            return Err(elsewhere());
        }
        let body = flow.poll_token.open_str(|t| form(&[("token", t)])).ok_or(NextcloudError::SignIn)?;
        let req = Request::post(&flow.poll_endpoint, "application/x-www-form-urlencoded", body, MAX_FLOW);
        let r = self.send(&req, POLL)?;
        if r.status == 404 {
            return Ok(None);
        }
        if !r.ok() {
            return Err(refusal(&r));
        }
        let body = Zeroizing::new(r.body);
        login_answer_of(&body, &self.base).map(Some)
    }

    /// An app password for a login and the password typed with it, which is forgotten as soon
    /// as the answer is in; a login or password refused is [`NextcloudError::PasswordRefused`].
    /// A password Nextcloud says is an app password already (its own 403) is it, once it is
    /// seen to sign in.
    pub fn app_password_from(&self, login: &str, password: &Secret) -> Result<Secret, NextcloudError> {
        let req = self.ocs_as("GET", "core/getapppassword", None, Some((login, password)));
        let r = match self.send(&req, EXCHANGE) {
            Err(NextcloudError::SignIn) => return Err(NextcloudError::PasswordRefused),
            r => r?,
        };
        if r.status == 403 {
            return self.already_app_password(&r, login, password);
        }
        if !r.ok() {
            return Err(refusal(&r));
        }
        // The answer carries the password: read into a wiped buffer, and out of it into a secret
        // with no plain copy on the way.
        let body = Zeroizing::new(r.body);
        let got = app_password_of(&body)?;
        if !usable_secret(&got.0) {
            return Err(NextcloudError::Failed("Nextcloud's answer has no usable app password".into()));
        }
        Ok(got)
    }

    /// The password typed, kept as the app password it is: Nextcloud's 403 to the exchange (an
    /// OCS answer: a proxy's or a firewall's 403 says nothing of it), then a request signed with
    /// it answered. Anything else keeps nothing.
    fn already_app_password(&self, r: &Response, login: &str, password: &Secret) -> Result<Secret, NextcloudError> {
        let unconfirmed = || NextcloudError::Failed("Nextcloud didn't take this password as an app password; nothing was kept".into());
        let v: Value = serde_json::from_slice(&r.body).unwrap_or_default();
        if v.pointer("/ocs/meta").is_none() {
            return Err(unconfirmed());
        }
        match self.send(&self.ocs_as("GET", "cloud/user", None, Some((login, password))), EXCHANGE) {
            Ok(r) if r.status == 200 && ocs_data(&r.body).is_ok() => Ok(password.clone()),
            Ok(_) | Err(NextcloudError::SignIn) => Err(unconfirmed()),
            Err(e) => Err(e),
        }
    }

    /// Revoke the app password this client signs in with.
    pub fn revoke(&self) -> Result<(), NextcloudError> {
        match self.auth.as_ref().ok_or(NextcloudError::SignIn)? {
            Sign::App { login, password } => {
                let password = password.open_str(|p| Secret::from(p)).ok_or(NextcloudError::SignIn)?;
                self.revoke_app_password(login, &password)
            }
            // The token is the account's, not an app password of this server's: nothing to revoke.
            Sign::Token { .. } => Ok(()),
        }
    }

    /// Revoke an app password of this server's other than the one this client signs in with: one
    /// a sign-in brought but that wasn't kept, or the one a new sign-in replaces.
    pub fn revoke_app_password(&self, login: &str, password: &Secret) -> Result<(), NextcloudError> {
        let r = self.send(&self.ocs_as("DELETE", "core/apppassword", None, Some((login, password))), "revoke")?;
        if r.ok() { Ok(()) } else { Err(refusal(&r)) }
    }

    /// An OCS request signed in with the app password; [`NextcloudError::SignIn`], and nothing
    /// sent, without one.
    fn ocs_json(&self, method: &str, path: &str, body: Option<Value>) -> Result<Request, NextcloudError> {
        let authorization = self.authorization().ok_or(NextcloudError::SignIn)?;
        Ok(self.ocs_as(method, path, body, None).header("Authorization", &authorization))
    }

    /// An OCS request (`OCS-APIRequest: true`, `format=json`), in Basic with `auth` if any.
    fn ocs_as(&self, method: &str, path: &str, body: Option<Value>, auth: Option<(&str, &Secret)>) -> Request {
        let mut req = Request::get(&format!("{}/ocs/v2.php/{path}?format=json", self.base), MAX_ANSWER)
            .header("OCS-APIRequest", "true")
            .header("Accept", "application/json");
        req.method = method.into();
        if let Some(body) = body {
            req.headers.push(("Content-Type".into(), "application/json".to_string().into()));
            req.body = body.to_string().into_bytes().into();
        }
        match auth {
            Some((login, password)) => req.header("Authorization", &basic(login, password.0.as_str())),
            None => req,
        }
    }

    /// An OCS call signed in with the app password, its `fields` in the address (GET) or the
    /// body, as a form. 2xx, 304 (nothing new) and, to what is read, 412 (a precondition: a room's
    /// lobby) are answers; 429 and 503 are [`NextcloudError::Busy`]; the rest is what [`refusal`] makes of
    /// it. The log names neither the path nor the fields (they carry a room's token).
    pub(crate) fn ocs(&self, method: &str, path: &str, fields: &[(&str, &str)], within: Duration) -> Result<Answer, NextcloudError> {
        self.ocs_named(method, path, fields, within, "talk chat")
    }

    /// [`ocs`](Self::ocs), the log naming the request `what` (never a field: a link's password
    /// is one).
    pub(crate) fn ocs_named(
        &self,
        method: &str,
        path: &str,
        fields: &[(&str, &str)],
        within: Duration,
        what: &str,
    ) -> Result<Answer, NextcloudError> {
        self.ocs_with(method, path, fields, within, what, &[])
    }

    /// [`ocs_named`](Self::ocs_named) with `headers` more (`If-None-Match`): their values are
    /// sent, never logged.
    pub(crate) fn ocs_with(
        &self,
        method: &str,
        path: &str,
        fields: &[(&str, &str)],
        within: Duration,
        what: &str,
        headers: &[(&str, &str)],
    ) -> Result<Answer, NextcloudError> {
        self.ocs_up_to(method, path, fields, within, what, headers, MAX_CHAT)
    }

    /// [`ocs_named`](Self::ocs_named) for an answer that is small by nature (a status, a list of
    /// participants, a page of results): one longer than `max` bytes is refused before it is
    /// read, so that a server can't make a small question cost [`MAX_CHAT`] of memory.
    pub(crate) fn ocs_small(
        &self,
        method: &str,
        path: &str,
        fields: &[(&str, &str)],
        within: Duration,
        what: &str,
        max: usize,
    ) -> Result<Answer, NextcloudError> {
        self.ocs_up_to(method, path, fields, within, what, &[], max)
    }

    /// The one OCS call: its answer is read for at most `max` bytes.
    #[allow(clippy::too_many_arguments)]
    fn ocs_up_to(
        &self,
        method: &str,
        path: &str,
        fields: &[(&str, &str)],
        within: Duration,
        what: &str,
        headers: &[(&str, &str)],
        max: usize,
    ) -> Result<Answer, NextcloudError> {
        let authorization = self.authorization().ok_or(NextcloudError::SignIn)?;
        let mut url = format!("{}/ocs/v2.php/{path}?format=json", self.base);
        let mut body = Zeroizing::default();
        if method == "GET" {
            for (k, v) in fields {
                url.push_str(&format!("&{}={}", pct(k), pct(v)));
            }
        } else if !fields.is_empty() {
            body = form(fields);
        }
        let mut req = Request::get(&url, max).header("OCS-APIRequest", "true").header("Accept", "application/json");
        req.method = method.into();
        if !body.is_empty() {
            req.headers.push(("Content-Type".into(), "application/x-www-form-urlencoded".to_string().into()));
            req.body = body;
        }
        let req = headers.iter().fold(req, |req, (k, v)| req.header(k, v));
        let req = req.header("Authorization", &authorization);
        let r = self.send_in(&req, what, within)?;
        match r.status {
            // A lobby closed to the user: nothing to read is an answer, nothing written is a refusal.
            412 if method != "GET" => Err(refusal(&r)),
            200..=299 | 304 | 412 => Ok(Answer { status: r.status, body: r.body, headers: r.headers }),
            429 | 503 => {
                let retry_after = r.header("Retry-After").and_then(|v| v.trim().parse::<u64>().ok()).map(|n| n.min(3600));
                Err(NextcloudError::Busy { retry_after })
            }
            _ => Err(refusal(&r)),
        }
    }

    /// Send an OCS request and read its data; a refusal is an `Err`.
    fn answer(&self, req: &Request, what: &str) -> Result<Value, NextcloudError> {
        self.answer_in(req, what, WITHIN)
    }

    /// [`answer`](Self::answer) within `within`.
    fn answer_in(&self, req: &Request, what: &str, within: Duration) -> Result<Value, NextcloudError> {
        let r = self.send_in(req, what, within)?;
        if !r.ok() {
            return Err(refusal(&r));
        }
        ocs_data(&r.body)
    }

    /// Send a request within [`WITHIN`]; 401 is [`NextcloudError::SignIn`]. The log names the
    /// request (`what`), the server and the status, nothing else.
    fn send(&self, req: &Request, what: &str) -> Result<Response, NextcloudError> {
        self.send_in(req, what, WITHIN)
    }

    /// [`send`](Self::send) within `within`. A request that carries the password, the app
    /// password or the token follows no redirect, not even to the same site: Nextcloud has none
    /// to make on these calls, and the sign-in stays with the server it was given to (an
    /// unsigned one, the login flow's, follows as any request does).
    fn send_in(&self, req: &Request, what: &str, within: Duration) -> Result<Response, NextcloudError> {
        let signed = req.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("Authorization"));
        let asked = self.clock.as_ref().map(|c| (c, c.local()));
        let sent = if signed { http::send_within_unfollowed(req, within) } else { http::send_within(req, within) };
        if let (Some((clock, at)), Some(date)) = (asked, sent.as_ref().ok().and_then(Response::date)) {
            clock.heard(at, date);
        }
        self.answered(req, what, sent)
    }

    /// What came back for `req` (`what`), logged; 401 is [`NextcloudError::SignIn`], a redirect
    /// of a signed request an error that says it wasn't followed.
    pub(super) fn answered(&self, req: &Request, what: &str, sent: Result<Response, NetError>) -> Result<Response, NextcloudError> {
        let origin = Url::parse(&self.base).map(|u| u.origin()).unwrap_or_default();
        let r = sent.map_err(|e| {
            log::info!("nextcloud: {what} at {origin} failed: {e}");
            failed(e)
        })?;
        let shown = req.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("Authorization")).map(|(_, v)| v.as_str());
        let bearer = shown.is_some_and(|v| v.starts_with("Bearer "));
        let way = match (shown, what) {
            (None, _) => "",
            (Some(_), EXCHANGE) => ", typed password",
            (Some(_), _) if bearer => ", organization sign-in",
            (Some(_), _) => ", app password",
        };
        // The poll's "not yet" comes every two seconds while the browser is open.
        let level = if r.status == 404 && what == POLL { log::Level::Debug } else { log::Level::Info };
        log::log!(level, "nextcloud: {what} at {origin}{way}: HTTP {}", r.status);
        if r.status == 401 {
            // A token turned down while it was good is raised; one that had just expired is not,
            // nor one Client Push's token request was refused with: that answer may be a proxy's
            // in front of it, and the account's own requests judge its sign-in.
            if let (true, Some(Sign::Token { expires_at, refused, .. })) = (bearer, self.auth.as_ref())
                && what != push::PUSH_TOKEN
                && crate::oauth::now_unix() < *expires_at
            {
                refused.store(true, Ordering::Relaxed);
            }
            return Err(NextcloudError::SignIn);
        }
        if shown.is_some() && matches!(r.status, 301 | 302 | 303 | 307 | 308) {
            return Err(NextcloudError::Failed("Nextcloud sent the request elsewhere; it wasn't followed".into()));
        }
        Ok(r)
    }
}

/// `Authorization` in Basic for a login and its password.
fn basic(login: &str, password: &str) -> Zeroizing<String> {
    let pair = Zeroizing::new(format!("{login}:{password}"));
    Zeroizing::new(format!("Basic {}", Zeroizing::new(crate::imap::base64(pair.as_bytes())).as_str()))
}

/// A call that got no answer: the connection failed or was cut (a sign-in waiting on the browser
/// waits through a few), else what went wrong.
fn failed(e: NetError) -> NextcloudError {
    match e {
        NetError::Io(_) | NetError::Closed(_) => NextcloudError::Network(e.to_string()),
        e => NextcloudError::Failed(e.to_string()),
    }
}

/// Why a sign-in is refused when it points away from the server.
fn elsewhere() -> NextcloudError {
    NextcloudError::Failed("Nextcloud's sign-in points to another server; nothing was kept".into())
}

/// Why Nextcloud said no: 401 is a sign-in to make again; else its words on one line (OCS's
/// message, or Talk's own error), or the status alone.
fn refusal(r: &Response) -> NextcloudError {
    if r.status == 401 {
        return NextcloudError::SignIn;
    }
    let v: Value = serde_json::from_slice(&r.body).unwrap_or_default();
    let said = [v.pointer("/ocs/meta/message"), v.pointer("/ocs/data/message"), v.pointer("/ocs/data/error"), v.get("message")]
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|words| clean(&words.split_whitespace().collect::<Vec<_>>().join(" ")))
        .find(|words| !words.is_empty());
    NextcloudError::Refused { status: r.status, message: said.unwrap_or_else(|| r.status.to_string()) }
}

/// A user id of the server's, when it can be put in a path and shown: see [`Nextcloud::user_id`].
fn usable_user_id(id: Option<&Value>) -> Option<String> {
    let id = id?.as_str()?;
    let ok = !id.is_empty() && id != "." && id != ".." && id.chars().count() <= MAX_LOGIN && !id.chars().any(|c| c.is_control() || c == '/');
    ok.then(|| id.to_string())
}

/// The `data` of an OCS answer (`{"ocs": {"meta": …, "data": …}}`), read as hostile JSON. Shared
/// by every OCS request, and a fuzz target.
pub fn ocs_data(body: &[u8]) -> Result<Value, NextcloudError> {
    let mut v: Value = serde_json::from_slice(body).map_err(|_| NextcloudError::Failed("Nextcloud's answer can't be read".into()))?;
    v.pointer_mut("/ocs/data").map(Value::take).ok_or_else(|| NextcloudError::Failed("Nextcloud's answer has no data".into()))
}

/// The app password of `core/getapppassword`'s answer (`{"ocs": {"data": {"apppassword": …}}}`),
/// read as hostile JSON straight into a [`Secret`]: no tree of plain strings holds it.
fn app_password_of(body: &[u8]) -> Result<Secret, NextcloudError> {
    #[derive(serde::Deserialize)]
    struct Answer {
        ocs: Ocs,
    }
    #[derive(serde::Deserialize)]
    struct Ocs {
        data: Data,
    }
    #[derive(serde::Deserialize, Default)]
    struct Data {
        #[serde(default)]
        apppassword: Secret,
    }
    serde_json::from_slice::<Answer>(body)
        .map(|a| a.ocs.data.apppassword)
        .map_err(|_| NextcloudError::Failed("Nextcloud's answer can't be read".into()))
}

/// A Login Flow's start, read as hostile JSON: the page to open and where to poll must be of
/// `base`'s origin (scheme, host and port), the poll token usable. A fuzz target.
pub fn login_flow_of(body: &[u8], base: &str) -> Result<LoginFlow, NextcloudError> {
    let v: Value = serde_json::from_slice(body).map_err(|_| NextcloudError::Failed("Nextcloud's sign-in answer can't be read".into()))?;
    let text = |at: &str| v.pointer(at).and_then(Value::as_str).unwrap_or_default();
    let (login, poll_endpoint, poll_token) = (text("/login"), text("/poll/endpoint"), text("/poll/token"));
    if !same_origin(login, base) || !same_origin(poll_endpoint, base) {
        return Err(elsewhere());
    }
    if !usable_secret(poll_token) {
        return Err(NextcloudError::Failed("Nextcloud's sign-in answer has no usable token".into()));
    }
    Ok(LoginFlow { login: login.into(), poll_endpoint: poll_endpoint.into(), poll_token: Sealed::new(poll_token.as_bytes()) })
}

/// A Login Flow's end, read as hostile JSON: the server signed in to must be of `base`'s origin;
/// the login name and app password it gives must be usable. A fuzz target.
pub fn login_answer_of(body: &[u8], base: &str) -> Result<(String, Secret), NextcloudError> {
    // Read straight into a secret: no tree of plain strings holds the app password.
    #[derive(serde::Deserialize, Default)]
    #[serde(default, rename_all = "camelCase")]
    struct End {
        server: String,
        login_name: String,
        app_password: Secret,
    }
    let end: End = serde_json::from_slice(body).map_err(|_| NextcloudError::Failed("Nextcloud's sign-in answer can't be read".into()))?;
    if !same_origin(&end.server, base) {
        return Err(elsewhere());
    }
    if !usable_login(&end.login_name) {
        return Err(NextcloudError::Failed("Nextcloud's sign-in has no usable login name".into()));
    }
    if !usable_secret(&end.app_password.0) {
        return Err(NextcloudError::Failed("Nextcloud's sign-in has no usable app password".into()));
    }
    Ok((end.login_name, end.app_password))
}

/// Why Nextcloud refused a request, read from its status and answer, as hostile JSON. For the
/// fuzz target.
#[doc(hidden)]
pub fn refusal_of(status: u16, body: &[u8]) -> NextcloudError {
    refusal(&Response { status, headers: Vec::new(), body: body.to_vec(), head_at: None, url: None })
}

/// A login name as the account keeps it and Basic can carry it: on one line, no colon.
pub(crate) fn usable_login(login: &str) -> bool {
    !login.is_empty() && login.chars().count() <= MAX_LOGIN && !login.chars().any(|c| c.is_control() || c == ':')
}

/// An app password or token: one word, bounded.
fn usable_secret(secret: &str) -> bool {
    !secret.is_empty() && secret.len() <= MAX_SECRET && !secret.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// A text from an answer, with no control character, trimmed and at most [`MAX_TEXT`] long.
fn clean(text: &str) -> String {
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    // Trimmed again once cut: the cut can fall just after a space.
    let cut: String = text.trim().chars().take(MAX_TEXT).collect();
    cut.trim_end().to_string()
}

#[cfg(test)]
mod tests;
