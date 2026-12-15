// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The user's own status in Nextcloud's user status app: read, changed (a kind, a message ready
//! made or of one's own, none), and kept up by the heartbeat that tells the server the user is
//! there.
//!
//! * The status is read when the worker starts, every [`Timing::beat`](super::super::worker::Timing)
//!   after, and after each change; it is told ([`Event::Own`]) only when it differs from what was
//!   told. A server without the app (404) is said so once and asked again in an hour.
//! * The heartbeat goes out every five minutes, after the status was read ([`beat_for`] says
//!   whether and what): "online" while the user is at the machine, "away" when the engine says
//!   they have been idle, and nothing at all under a status the user chose (Do not disturb,
//!   Invisible, Away; Available too while they are idle), so that a choice is never undone.
//!   Nothing goes out while the status is not known. A status the server doesn't say was chosen
//!   is taken as chosen.
//! * The status has its own wait after a failure: a server that is busy slows it alone.
//! * Hostile: the icon and the message are cut and brought to one line, a clear time stays
//!   within the calendar, a status word nobody knows is no status, a list of predefined messages
//!   is read for at most [`MAX_PREDEFINED`] whose ids are plain words. What is sent is checked
//!   first (a message of 80 characters on one line, an id of `A-Za-z0-9_-`).
//! * The log says counts and statuses, never a message.

use std::time::Duration;

use quatrelle_model::pim::talk::{
    CLEAR_MAX_SECS, ClearAfter, Event, MAX_PREDEFINED, Predefined, SET_TEXT, STATUS_ICON, StatusChange, StatusKind, TalkOwn,
};
use quatrelle_model::pim::teams::is_invisible;

use super::super::worker::{Worker, believed, kind};
use super::presence::shaped;
use super::*;

/// The user status app's API.
const API: &str = "apps/user_status/api/v1";
/// What the log calls its requests (never a field: a message is one).
const NAMED: &str = "talk status";
/// When the app is missing, the next look.
const MISSING_WAIT: Duration = Duration::from_secs(3_600);

impl Nextcloud {
    /// The user's own status; `None` when the server says 404: no user status app, or an account
    /// that never had a status ([`Nextcloud::capabilities`] tells which). A status word nobody
    /// knows is an error: it is no more a status than a missing one, and nothing is made of it.
    pub fn talk_own_status(&self) -> Result<Option<TalkOwn>, NextcloudError> {
        let r = match self.ocs_small("GET", &format!("{API}/user_status"), &[], WITHIN, NAMED, MAX_ANSWER) {
            Err(NextcloudError::Refused { status: 404, .. }) => return Ok(None),
            r => r?,
        };
        own_of(&r.body)?.map(Some).ok_or_else(|| NextcloudError::Failed("Nextcloud's status answer can't be understood".into()))
    }

    /// Be online, away, do not disturb or invisible. A kind that isn't
    /// [`settable`](StatusKind::settable) isn't sent.
    pub fn talk_set_kind(&self, kind: StatusKind) -> Result<(), NextcloudError> {
        if !kind.settable() {
            return Err(NextcloudError::Failed("That status can't be chosen".into()));
        }
        self.ocs_small("PUT", &format!("{API}/user_status/status"), &[("statusType", kind.code())], WITHIN, NAMED, MAX_ANSWER).map(drop)
    }

    /// A message the server offers ready made, clearing itself at `clear_at` (seconds since 1970,
    /// 0: never).
    pub fn talk_set_predefined(&self, id: &str, clear_at: i64) -> Result<(), NextcloudError> {
        if !Predefined::valid_id(id) {
            return Err(NextcloudError::Failed("That isn't a message the server offers".into()));
        }
        let at = clear_field(clear_at)?;
        let mut fields = vec![("messageId", id)];
        if let Some(at) = &at {
            fields.push(("clearAt", at));
        }
        self.ocs_small("PUT", &format!("{API}/user_status/message/predefined"), &fields, WITHIN, NAMED, MAX_ANSWER).map(drop)
    }

    /// A message of one's own: at most [`SET_TEXT`] characters on one line, an icon (an emoji, at
    /// most [`STATUS_ICON`] characters, or none), clearing itself at `clear_at` (0: never).
    pub fn talk_set_custom(&self, icon: &str, text: &str, clear_at: i64) -> Result<(), NextcloudError> {
        if text.trim().is_empty() || text.chars().count() > SET_TEXT || text.chars().any(|c| c.is_control() || is_invisible(c)) {
            return Err(NextcloudError::Failed(format!("A status message is one line of at most {SET_TEXT} characters")));
        }
        if icon.chars().count() > STATUS_ICON || icon.chars().any(|c| c.is_control() || c.is_whitespace() || is_invisible(c)) {
            return Err(NextcloudError::Failed("A status icon is a single emoji".into()));
        }
        let at = clear_field(clear_at)?;
        let mut fields = Vec::new();
        if !icon.is_empty() {
            fields.push(("statusIcon", icon));
        }
        fields.push(("message", text));
        if let Some(at) = &at {
            fields.push(("clearAt", at));
        }
        self.ocs_small("PUT", &format!("{API}/user_status/message/custom"), &fields, WITHIN, NAMED, MAX_ANSWER).map(drop)
    }

    /// Take the message away.
    pub fn talk_clear_message(&self) -> Result<(), NextcloudError> {
        self.ocs_small("DELETE", &format!("{API}/user_status/message"), &[], WITHIN, NAMED, MAX_ANSWER).map(drop)
    }

    /// The messages the server offers ready made (at most [`MAX_PREDEFINED`]).
    pub fn talk_predefined(&self) -> Result<Vec<Predefined>, NextcloudError> {
        let r = self.ocs_small("GET", &format!("{API}/predefined_statuses"), &[], WITHIN, NAMED, MAX_ANSWER)?;
        predefined_of(&r.body)
    }

    /// Tell the server the user is there (`away`: but idle). It says nothing else.
    pub fn talk_heartbeat(&self, away: bool) -> Result<(), NextcloudError> {
        let status = if away { "away" } else { "online" };
        self.ocs_small("PUT", &format!("{API}/heartbeat"), &[("status", status)], WITHIN, NAMED, MAX_ANSWER).map(drop)
    }
}

/// A time to clear at as a form field: none for 0, an error for one that is not a time.
fn clear_field(clear_at: i64) -> Result<Option<String>, NextcloudError> {
    match clear_at {
        0 => Ok(None),
        1..=MAX_SECS => Ok(Some(clear_at.to_string())),
        _ => Err(NextcloudError::Failed("That isn't a time a status can clear itself at".into())),
    }
}

/// The user's own status out of the answer of `…/user_status`: its kind (`None` for a word nobody
/// knows), whether the user chose it, its icon and message cut to one line, the time it clears
/// within the calendar. A fuzz target.
pub fn own_of(body: &[u8]) -> Result<Option<TalkOwn>, NextcloudError> {
    let data = ocs_data(body)?;
    let Some(kind) = StatusKind::of_server(text(data.get("status"))) else { return Ok(None) };
    let status = shaped(kind, text(data.get("icon")), text(data.get("message")), secs(data.get("clearAt")));
    // A server that doesn't say whether the user chose it is taken to say yes: the safe side, under
    // which the heartbeat never undoes a Do not disturb.
    Ok(Some(TalkOwn { status, user_defined: data.get("statusIsUserDefined").filter(|v| !v.is_null()).is_none_or(|v| flag(Some(v))) }))
}

/// The ready-made messages of the answer of `…/predefined_statuses`: at most [`MAX_PREDEFINED`],
/// of the first `MAX_PREDEFINED * 4` entries; one whose id isn't a plain word or that has no
/// message is left out. A fuzz target.
pub fn predefined_of(body: &[u8]) -> Result<Vec<Predefined>, NextcloudError> {
    let data = ocs_data(body)?;
    let all = data.as_array().map(Vec::as_slice).unwrap_or_default();
    Ok(all.iter().take(MAX_PREDEFINED.saturating_mul(4)).filter_map(predefined).take(MAX_PREDEFINED).collect())
}

fn predefined(v: &Value) -> Option<Predefined> {
    let id = text(v.get("id"));
    if !Predefined::valid_id(id) {
        return None;
    }
    let shown = shaped(StatusKind::Online, text(v.get("icon")), text(v.get("message")), 0);
    (!shown.message.is_empty()).then(|| Predefined { id: id.into(), icon: shown.icon, message: shown.message, clear: clear_of(v.get("clearAt")) })
}

/// When a ready-made message clears itself: `null` never, a period of seconds, the end of the day
/// or of the week; anything else never.
fn clear_of(v: Option<&Value>) -> ClearAfter {
    let Some(v) = v else { return ClearAfter::Never };
    match text(v.get("type")) {
        "period" => {
            let minutes = int(v.get("time")).clamp(0, CLEAR_MAX_SECS) / 60;
            u32::try_from(minutes).ok().filter(|m| *m > 0).map_or(ClearAfter::Never, ClearAfter::Minutes)
        }
        "end-of" => match text(v.get("time")) {
            "day" => ClearAfter::Today,
            "week" => ClearAfter::Week,
            _ => ClearAfter::Never,
        },
        _ => ClearAfter::Never,
    }
}

/// Whether the heartbeat is sent, and what it says: `None`, nothing; `Some(away)`, "away" or
/// "online".
///
/// * A status the user chose other than "Available" (Do not disturb, Invisible, Away) is theirs:
///   nothing is sent.
/// * Under a chosen "Available" "online" goes out while the user is there, never "away", and
///   nothing while they are idle: the server keeps the status they chose.
/// * Under no choice, "online" while the user is there and "away" when they are idle.
pub(in super::super) fn beat_for(own: &TalkOwn, away: bool) -> Option<bool> {
    match (own.user_defined, own.status.kind) {
        (true, StatusKind::Online) => (!away).then_some(false),
        (true, _) => None,
        (false, _) => Some(away),
    }
}

impl Worker {
    /// What is due of the user's own status: read it, tell it when it changed, and send the
    /// heartbeat. See the module's notes.
    pub(in super::super) fn watching(&mut self) {
        let now = self.now();
        if now < self.watch.own_due.min(self.watch.beat_due) {
            return;
        }
        let beating = now >= self.watch.beat_due;
        let Some(n) = self.client() else { return };
        // The status is read before a beat: what it says decides whether one is sent.
        let Some(own) = self.read_own(&n) else { return };
        if !beating {
            return;
        }
        self.watch.beat_due = now + self.d.timing.beat;
        if let Some(away) = beat_for(&own, self.watch.away)
            && self.beat(&n, away)
        {
            self.read_own(&n);
        }
    }

    /// The own status read now: told when it is not what was told, `None` when it isn't known
    /// (the app is missing, the server won't say, the request failed).
    fn read_own(&mut self, n: &Nextcloud) -> Option<TalkOwn> {
        let now = self.now();
        match n.talk_own_status() {
            Ok(Some(own)) => {
                self.succeeded();
                (self.watch.delay, self.watch.missing) = (Duration::ZERO, false);
                self.watch.own_due = now + self.d.timing.beat;
                if self.watch.own.as_ref() != Some(&own) {
                    self.watch.own = Some(own.clone());
                    self.emit(Event::Own { account: self.account.clone(), own: Some(own.clone()) });
                }
                Some(own)
            }
            Ok(None) => {
                // A 404: the app isn't there, or it is and the account never had a status (the
                // server's own capabilities say which). When they can't be known the wait is the
                // prudent answer: nothing is sent to a server that may not have the app.
                let app_here = match n.capabilities() {
                    Ok(caps) => caps.user_status,
                    Err(e @ (NextcloudError::Network(_) | NextcloudError::SignIn | NextcloudError::Busy { .. })) => {
                        self.status_trouble(&e);
                        return None;
                    }
                    Err(_) => false,
                };
                // Said once, as "no status of one's own"; no word more for it.
                if !self.watch.missing {
                    log::info!("{}: talk: the account has no user status ({})", self.account, if app_here { "yet" } else { "no app" });
                    self.watch.missing = true;
                    self.watch.own = None;
                    self.emit(Event::Own { account: self.account.clone(), own: None });
                }
                if app_here {
                    // The app is there: the heartbeat makes the status, so it goes on as under any
                    // status the user didn't choose (online, and away when idle).
                    self.watch.own_due = now + self.d.timing.beat;
                    return Some(TalkOwn::default());
                }
                (self.watch.own_due, self.watch.beat_due) = (now + MISSING_WAIT, now + MISSING_WAIT);
                None
            }
            Err(e) => {
                self.status_trouble(&e);
                None
            }
        }
    }

    /// The heartbeat sent; `true` when the server took it.
    fn beat(&mut self, n: &Nextcloud, away: bool) -> bool {
        match n.talk_heartbeat(away) {
            Ok(()) => {
                self.succeeded();
                true
            }
            Err(e) => {
                self.status_trouble(&e);
                false
            }
        }
    }

    /// A request about the status failed: a network cut or a lost sign-in are the worker's own
    /// trouble; a server that is busy, or refuses, slows the status alone.
    fn status_trouble(&mut self, e: &NextcloudError) {
        match e {
            NextcloudError::Network(_) | NextcloudError::SignIn => self.trouble(e),
            NextcloudError::Busy { retry_after } => self.status_back_off(*retry_after),
            e => {
                log::info!("{}: talk: the status couldn't be read or kept up: {}", self.account, kind(e));
                self.status_back_off(None);
            }
        }
    }

    /// Wait before asking about the status again: 30 seconds, then twice as long up to 300, and
    /// the server's own `Retry-After` when it is longer. Nothing else of the worker waits.
    fn status_back_off(&mut self, retry_after: Option<u64>) {
        let t = self.d.timing;
        let w = &mut self.watch;
        w.delay = if w.delay.is_zero() { t.back_off } else { w.delay.saturating_mul(2).min(t.back_off_max) };
        w.delay = w.delay.max(believed(retry_after));
        let due = self.d.clock.now() + self.watch.delay;
        (self.watch.own_due, self.watch.beat_due) = (due, due);
    }

    /// The user is idle, or back. A change is sent at once; the same word again is not news.
    pub(in super::super) fn idle_job(&mut self, away: bool) {
        if self.watch.away != away {
            self.watch.away = away;
            self.watch.beat_due = self.now();
        }
    }

    /// Read the own status at the next turn.
    pub(in super::super) fn own_job(&mut self) {
        self.watch.own_due = self.now();
    }

    /// A change of the user's own status, as the user asked for it; the status is read again.
    pub(in super::super) fn set_status_job(&mut self, ask: u64, change: StatusChange) {
        let account = self.account.clone();
        let error = match self.asking() {
            Err(why) => Some(why),
            Ok(n) => {
                let done = match change {
                    StatusChange::Kind(kind) => n.talk_set_kind(kind),
                    StatusChange::Predefined { id, clear_at } => n.talk_set_predefined(&id, clear_at),
                    StatusChange::Custom { icon, text, clear_at } => n.talk_set_custom(&icon, &text, clear_at),
                    StatusChange::ClearMessage => n.talk_clear_message(),
                };
                match done {
                    Ok(()) => {
                        self.succeeded();
                        self.own_job();
                        None
                    }
                    Err(e) => {
                        self.trouble_unless_refused(&e);
                        Some(e.to_string())
                    }
                }
            }
        };
        self.emit(Event::StatusSet { account, ask, error });
    }

    /// The messages the server offers ready made: none when it doesn't answer.
    pub(in super::super) fn predefined_job(&mut self, ask: u64) {
        let account = self.account.clone();
        let list = match self.asking() {
            Ok(n) => match n.talk_predefined() {
                Ok(list) => {
                    self.succeeded();
                    list
                }
                Err(e) => {
                    self.trouble_unless_refused(&e);
                    Vec::new()
                }
            },
            Err(_) => Vec::new(),
        };
        self.emit(Event::Predefined { account, ask, list });
    }
}
