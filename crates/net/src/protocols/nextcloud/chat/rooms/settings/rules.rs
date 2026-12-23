// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The settings of a room its moderators change ([`Job::Rule`]): asked now or never, one call (two
//! to open it to guests with a password on an older Talk), and the room the server gives back in
//! place of the one kept. Nothing of them is ever written: they wait nowhere, and a password goes
//! in a buffer that is wiped.
//!
//! * What can be asked is what [`rules_of`] says, here as in the window: nothing else is sent.
//! * A Talk that takes no password with the opening is told it right after. When it isn't taken, or
//!   when that can't be known, a room that wasn't open is closed at once: it is never left open
//!   without the password that was wanted. When even that fails, the room is shown open, as the
//!   server last said it.
//! * After a refusal the room is read again, with the value its administrator imposes when the
//!   refusal says it. After an answer that never came, or that can't be read (longer than what is read
//!   of it, a page in the server's place), the whole list is, at the next occasion: the change may
//!   have been made, and is never asked for twice.
//!
//! Hostile: the answers (read for [`RULE_BODY`] bytes, another room's left aside), the word of a
//! refusal (looked up, never told) and what it says of a password: cleaned by the model, and left
//! out when it says the password itself. The log says statuses, never a value.
//!
//! [`Job::Rule`]: quatrelle_model::pim::talk::Job::Rule

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::{EXPIRE_MAX, MentionAll, RoomRule, RuleError, rules_of};
use zeroize::Zeroizing;

use super::super::super::worker::token_of;
use super::super::*;
use super::room_path;

/// The longest answer read of a change: a room, with its last message and its description.
const RULE_BODY: usize = 1 << 20;
/// From how many characters a password is looked for in what the server says of it: a shorter one
/// is in any sentence.
const TELLING: usize = 4;

/// What the server answered to one call.
struct Answered {
    status: u16,
    data: Value,
}

impl Answered {
    fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The room it gives, when it is `token`.
    fn room(&self, token: &str) -> Option<TalkRoom> {
        room_of(&self.data).filter(|r| r.token == token)
    }

    /// Why `rule` wasn't taken.
    fn error(&self, rule: &RoomRule) -> RuleError {
        let said = text(self.data.get("message"));
        let echoed = password_in(rule).is_some_and(|p| p.chars().count() >= TELLING && said.contains(p));
        RuleError::of_refusal(rule.key(), self.status, text(self.data.get("error")), if echoed { "" } else { said })
    }

    /// `rule` with the value the administrator imposes in its place, when the refusal says it.
    fn imposed(&self, rule: &RoomRule) -> Option<RoomRule> {
        let value = self.data.get("forced").and_then(Value::as_i64).filter(|_| text(self.data.get("error")) == "forced")?;
        match rule {
            RoomRule::Expire(_) => u32::try_from(value).ok().filter(|n| *n <= EXPIRE_MAX).map(RoomRule::Expire),
            RoomRule::MentionAll(_) => MentionAll::ALL.into_iter().find(|m| i64::from(m.number()) == value).map(RoomRule::MentionAll),
            RoomRule::OpenTo(_) => OpenTo::ALL.into_iter().find(|o| i64::from(o.scope()) == value).map(RoomRule::OpenTo),
            _ => None,
        }
    }
}

/// How a change went.
#[derive(Default)]
struct Change {
    /// The room, as the server last gave it.
    room: Option<TalkRoom>,
    /// Why it wasn't made.
    error: Option<RuleError>,
    /// What the administrator imposes instead.
    imposed: Option<RoomRule>,
    /// What failed on the way: the connection is judged by it, and the room isn't known any more.
    failed: Option<NextcloudError>,
}

impl Change {
    fn of(token: &str, rule: &RoomRule, answer: Result<Answered, NextcloudError>) -> Change {
        match answer {
            Ok(a) if a.ok() => Change { room: a.room(token), ..Change::default() },
            Ok(a) => Change { error: Some(a.error(rule)), imposed: a.imposed(rule), ..Change::default() },
            Err(e) => {
                let error = if may_be_made(&e) { RuleError::Offline } else { error_of(&e) };
                Change { error: Some(error), failed: Some(e), ..Change::default() }
            }
        }
    }

    /// The server may have made it all the same.
    fn unsure(&self) -> bool {
        self.failed.as_ref().is_some_and(may_be_made) || matches!(self.error, Some(RuleError::Refused { status: 500.. }))
    }
}

/// Whether what was asked may be made though `e` came of it: no answer did, or what came isn't one that
/// can be read. Only a refusal, or being asked to wait or to sign in, says that it isn't.
fn may_be_made(e: &NextcloudError) -> bool {
    use NextcloudError::{Busy, Gone, Refused, SignIn};
    !matches!(e, SignIn | Busy { .. } | Gone | Refused { status: 400..=499, .. })
}

fn password_in(rule: &RoomRule) -> Option<&str> {
    match rule {
        RoomRule::Guests { password, .. } | RoomRule::Password(password) => password.as_ref().map(|p| p.0.as_str()),
        _ => None,
    }
}

fn error_of(e: &NextcloudError) -> RuleError {
    match e {
        NextcloudError::Network(_) | NextcloudError::Busy { .. } => RuleError::Offline,
        NextcloudError::Gone => RuleError::Gone,
        NextcloudError::SignIn => RuleError::Refused { status: 401 },
        NextcloudError::Refused { status, .. } => RuleError::Refused { status: *status },
        _ => RuleError::Refused { status: 0 },
    }
}

/// The call that makes `rule` one of the room at `room`: its method, its path and its form, which
/// is wiped when dropped.
fn call_of(room: &str, rule: &RoomRule) -> (&'static str, String, Zeroizing<Vec<u8>>) {
    let one = |field: &str, value: &str| form(&[(field, value)]);
    let bit = |on: bool| if on { "1" } else { "0" };
    let (method, what, body) = match rule {
        RoomRule::Guests { on: true, password: Some(p) } => ("POST", "public", one("password", p.0.as_str())),
        RoomRule::Guests { on: true, password: None } => ("POST", "public", Zeroizing::default()),
        RoomRule::Guests { on: false, .. } => ("DELETE", "public", Zeroizing::default()),
        RoomRule::Password(p) => ("PUT", "password", one("password", p.as_ref().map_or("", |p| p.0.as_str()))),
        RoomRule::ReadOnly(on) => ("PUT", "read-only", one("state", bit(*on))),
        RoomRule::Lobby { on: true, until } if *until > 0 => ("PUT", "webinar/lobby", form(&[("state", "1"), ("timer", &until.to_string())])),
        RoomRule::Lobby { on, .. } => ("PUT", "webinar/lobby", one("state", bit(*on))),
        RoomRule::Expire(secs) => ("POST", "message-expiration", one("seconds", &secs.to_string())),
        RoomRule::MentionAll(who) => ("PUT", "mention-permissions", one("mentionPermissions", &who.number().to_string())),
        RoomRule::OpenTo(who) => ("PUT", "listable", one("scope", &who.scope().to_string())),
    };
    (method, format!("{room}/{what}"), body)
}

/// `room` with `rule`, which the server took without giving the room back, or imposes.
fn set(room: &mut TalkRoom, rule: &RoomRule) {
    match rule {
        RoomRule::Guests { on, password } => {
            room.kind = if *on { ChatKind::Public } else { ChatKind::Group };
            room.has_password = *on && (password.is_some() || room.has_password);
        }
        RoomRule::Password(p) => room.has_password = p.is_some(),
        RoomRule::ReadOnly(on) => room.read_only = *on,
        RoomRule::Lobby { on, until } => (room.lobby, room.lobby_until) = (*on, if *on { *until } else { 0 }),
        RoomRule::Expire(secs) => room.expire_after = *secs,
        RoomRule::MentionAll(who) => room.mentions_moderators = *who == MentionAll::Moderators,
        RoomRule::OpenTo(who) => room.open_to = *who,
    }
}

impl Nextcloud {
    /// `rule` asked of room `token`, once.
    fn talk_rule(&self, token: &str, rule: &RoomRule) -> Result<Answered, NextcloudError> {
        let (method, path, body) = call_of(&room_path(token)?, rule);
        let mut req = self.ocs_json(method, &path, None)?;
        if !body.is_empty() {
            req.headers.push(("Content-Type".into(), "application/x-www-form-urlencoded".to_string().into()));
            req.body = body;
        }
        req.max = RULE_BODY;
        let r = self.send(&req, "talk setting")?;
        if matches!(r.status, 429 | 503) {
            return Err(NextcloudError::Busy { retry_after: r.header("Retry-After").and_then(|v| v.trim().parse().ok()) });
        }
        match ocs_data(&r.body) {
            // A success that can't be read isn't one the server said.
            Err(e) if r.ok() => Err(e),
            data => Ok(Answered { status: r.status, data: data.unwrap_or_default() }),
        }
    }

    /// Room `token` opened to guests, then given `password`, on a Talk that takes them apart; closed
    /// again when it has no password for sure, unless it was open before (`was_open`).
    fn talk_open_then_lock(&self, token: &str, password: &RoomRule, was_open: bool) -> Change {
        let close = RoomRule::Guests { on: false, password: None };
        let open = RoomRule::Guests { on: true, password: None };
        let mut change = Change::of(token, &open, self.talk_rule(token, &open));
        if change.error.is_none() {
            let opened = change.room.take();
            change = Change::of(token, password, self.talk_rule(token, password));
            if change.error.is_none() {
                return change;
            }
            change.room = opened;
        } else if !change.unsure() {
            return change;
        }
        if was_open {
            return change;
        }
        // Twice: the first may be what a cut connection takes.
        for _ in 0..2 {
            if let Ok(a) = self.talk_rule(token, &close)
                && a.ok()
            {
                change.room = a.room(token);
                return change;
            }
        }
        log::warn!("nextcloud: a conversation opened to guests couldn't be closed again");
        change
    }
}

impl Worker {
    /// `rule` made one of `room`'s (a token or a row's id): the room as it is now is told, then how
    /// it went.
    pub(in super::super::super) fn rule_job(&mut self, room: &str, ask: u64, rule: &RoomRule) {
        let token = token_of(room);
        let result = match &token {
            Some(token) => self.rule_made(token, rule),
            None => Err(RuleError::Gone),
        };
        if let Err(e) = &result {
            log::info!("{}: talk: a setting of a conversation wasn't changed: {}", self.account, said(e));
        }
        let room = token.unwrap_or_else(|| room.to_string());
        self.emit(Event::RuleDone { account: self.account.clone(), room, ask, result: result.map(Box::new) });
    }

    fn rule_made(&mut self, token: &str, rule: &RoomRule) -> Result<TalkRoom, RuleError> {
        let Some(known) = self.rooms.get(token).map(|r| r.room.clone()) else { return Err(RuleError::Gone) };
        if self.offline || self.blocked() {
            return Err(RuleError::Offline);
        }
        let Some(n) = self.client() else { return Err(RuleError::Refused { status: 401 }) };
        let caps = match n.capabilities() {
            Ok(caps) => caps,
            Err(e) => {
                self.trouble_unless_refused(&e);
                return Err(error_of(&e));
            }
        };
        rules_of(&known, &caps).check(rule, self.d.clock.unix())?;
        let change = match rule {
            RoomRule::Guests { on: true, password: Some(p) } if !caps.room_password => {
                n.talk_open_then_lock(token, &RoomRule::Password(Some(p.clone())), known.kind == ChatKind::Public)
            }
            rule => Change::of(token, rule, n.talk_rule(token, rule)),
        };
        self.rule_settled(&n, token, known, rule, change)
    }

    /// The room as `change` leaves it, kept and told.
    fn rule_settled(&mut self, n: &Nextcloud, token: &str, known: TalkRoom, rule: &RoomRule, change: Change) -> Result<TalkRoom, RuleError> {
        let unsure = change.unsure();
        let Some(error) = change.error else {
            self.succeeded();
            let room = change.room.or_else(|| n.talk_room(token).ok().flatten()).unwrap_or_else(|| {
                let mut room = known;
                set(&mut room, rule);
                room
            });
            self.room_said(room.clone());
            return Ok(self.rooms.get(token).map_or(room, |r| r.room.clone()));
        };
        if let Some(room) = change.room {
            self.room_said(room);
        }
        if unsure {
            // It may be done: the server says so when it can be asked again.
            (self.list_due, self.full_due) = (self.now(), self.now());
        }
        match change.failed {
            Some(e) => self.trouble_unless_refused(&e),
            None if unsure => self.trouble(&NextcloudError::Refused { status: 500, message: String::new() }),
            None => match n.talk_room(token) {
                Ok(Some(mut room)) => {
                    self.succeeded();
                    if let Some(imposed) = &change.imposed {
                        set(&mut room, imposed);
                    }
                    self.room_said(room);
                    // The room is there: what wasn't found is the setting.
                    if error == RuleError::Gone {
                        return Err(RuleError::Refused { status: 404 });
                    }
                }
                Ok(None) => {
                    self.gone(token);
                    return Err(RuleError::Gone);
                }
                Err(e) => self.trouble_unless_refused(&e),
            },
        }
        Err(error)
    }
}

/// What the log says of a refusal: never the server's words.
fn said(e: &RuleError) -> String {
    match e {
        RuleError::PasswordRefused { .. } => "its password was refused".into(),
        RuleError::Refused { status } => format!("refused ({status})"),
        e => e.said().to_string(),
    }
}
