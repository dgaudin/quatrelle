// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! One's own presence in Talk: the status the server has for the user and the changes asked of it
//! (a kind, a message with its icon and the time it clears itself, taking the message away), the
//! messages the server offers ready made, and whether the window is quiet. Only the worker talks to
//! the server: the engine hands it jobs and applies what it reports.
//!
//! Which account: the one named, else the open room's, else the first (in order of id), or all of
//! them; only an account whose server has the user status app. The clock the session has decides
//! when a message clears itself (a day, a week, so many minutes), never the window's.
//!
//! What is hostile here: the commands' params (a kind, a message, an icon, a time, a ready-made
//! message's id), checked before anything is asked, and what the server reports (a status and a
//! list of ready-made messages, bounded as the other people's are). A refusal is said once. The
//! quiet window is told to the worker as it changes only, and again after a worker starts.

use quatrelle_model::pim::talk::{CLEAR_MAX_SECS, ClearAfter, MAX_PREDEFINED, Predefined, SET_TEXT, STATUS_ICON, StatusChange, StatusKind, TalkOwn};
use quatrelle_model::pim::teams::{is_invisible, short_line};

use super::*;

/// How long the window may be quiet (no key, no movement) before the user is away, in seconds.
pub const IDLE_AWAY_SECS: u64 = 300;
/// The most status changes waiting for the worker's answer (all accounts together).
const STATUS_ASKS_MAX: usize = 32;
/// The longest a ready-made message's text is kept.
const READY_TEXT: usize = 100;
/// The farthest a message may be told to clear itself, in minutes.
const CLEAR_MAX_MINUTES: u64 = CLEAR_MAX_SECS as u64 / 60;

impl TalkChats {
    /// The user's own status on `account`'s server, as the worker last said (none until it has,
    /// and when the server has none).
    pub fn own(&self, account: &str) -> Option<&TalkOwn> {
        self.accounts.get(account)?.own.as_ref()
    }

    /// The accounts a status can be set for: those the worker runs for whose server has the user
    /// status app, in order of id.
    pub fn status_accounts(&self) -> Vec<String> {
        let mut v: Vec<String> = self.running.keys().filter(|a| self.status_apps.contains(*a)).cloned().collect();
        v.sort();
        v
    }

    /// The account a status is set for when none is named: the open room's, else the first.
    pub fn status_account(&self) -> Option<String> {
        let all = self.status_accounts();
        let open = self.open.as_deref().and_then(talk::split_row_id).map(|(a, _)| a);
        open.and_then(|o| all.iter().find(|a| a.as_str() == o)).or_else(|| all.first()).cloned()
    }

    /// The answer to the ready-made messages asked for last: kept when it is that ask's, from the
    /// account asked, and not taken before; at most [`MAX_PREDEFINED`], plain ids, text on one line.
    pub(super) fn take_predefined(&mut self, account: &str, ask: u64, list: Vec<Predefined>) {
        if self.predefined_ask != Some(ask) || self.predefined.as_ref().is_none_or(|(a, who, _)| *a != ask || who != account) {
            return;
        }
        self.predefined_ask = None;
        let list = list
            .into_iter()
            .filter(|p| Predefined::valid_id(&p.id))
            .take(MAX_PREDEFINED)
            .map(|p| Predefined {
                icon: p.icon.chars().filter(|c| !c.is_control() && !c.is_whitespace() && !is_invisible(*c)).take(STATUS_ICON).collect(),
                message: short_line(&p.message, READY_TEXT),
                ..p
            })
            .collect();
        self.predefined = Some((ask, account.to_string(), list));
    }
}

impl Session {
    /// What the worker said of the user's own status.
    pub(super) fn talk_own(&mut self, account: &str, own: Option<TalkOwn>) {
        let own = own.map(|o| TalkOwn { status: bounded_status(o.status), ..o });
        self.talk_chats.accounts.entry(account.to_string()).or_default().own = own;
    }

    /// How a change of the user's status went: a refusal is said, once.
    pub(super) fn talk_status_set(&mut self, account: &str, ask: u64, error: Option<String>) {
        if self.talk_chats.status_asks.remove(&ask).as_deref() != Some(account) {
            return;
        }
        if let Some(why) = error {
            self.talk_chats.error = Some(bounded_name(&why));
        }
    }

    /// The window is quiet for `idle_secs` seconds (no key, no movement; called with each frame):
    /// away from [`IDLE_AWAY_SECS`] on. The workers are told when that changes, and a worker that
    /// starts is told if it is.
    pub fn talk_idle(&mut self, idle_secs: u64) {
        let away = idle_secs >= IDLE_AWAY_SECS;
        if away == self.talk_chats.away {
            return;
        }
        self.talk_chats.away = away;
        let mut accounts: Vec<String> = self.talk_chats.running.keys().cloned().collect();
        accounts.sort();
        for account in accounts {
            self.push_job(Job::Talk { job: talk::Job::Idle { account, away } });
        }
    }

    /// The accounts a command's params name: `account`, or all of them, or the open room's.
    pub(super) fn talk_status_targets(&self, account: Option<&str>, all: bool) -> Result<Vec<String>, CmdError> {
        let usable = self.talk_chats.status_accounts();
        if all {
            return match usable.is_empty() {
                true => Err(CmdError::Disabled(NO_STATUS_APP.into())),
                false => Ok(usable),
            };
        }
        match account {
            Some(a) if usable.iter().any(|u| u == a) => Ok(vec![a.to_string()]),
            Some(_) => Err(CmdError::Params("`account` has no Nextcloud server with the user status app".into())),
            None => self.talk_chats.status_account().map(|a| vec![a]).ok_or_else(|| CmdError::Disabled(NO_STATUS_APP.into())),
        }
    }

    /// Why a status can't be set now, for a command to say.
    pub(crate) fn talk_status_unavailable(&self) -> Option<&'static str> {
        self.talk_unavailable().or_else(|| self.talk_chats.status_accounts().is_empty().then_some(NO_STATUS_APP))
    }

    /// The user's status kind set on the accounts the params name: each account's ask.
    pub(crate) fn talk_set_kind(&mut self, kind: StatusKind, account: Option<&str>, all: bool) -> Result<Vec<u64>, CmdError> {
        if !kind.settable() {
            return Err(CmdError::Params("`status` is one of online, away, dnd, invisible".into()));
        }
        self.talk_status_change(StatusChange::Kind(kind), account, all)
    }

    /// The message taken away on the accounts the params name.
    pub(crate) fn talk_clear_message(&mut self, account: Option<&str>, all: bool) -> Result<Vec<u64>, CmdError> {
        self.talk_status_change(StatusChange::ClearMessage, account, all)
    }

    /// A message (ready made, or the user's own with an icon) set on the accounts the params name,
    /// clearing itself as `clear` says (`never`, `today`, `week`, `<n>m`, `<n>h`; a ready-made
    /// message's own time when none is said).
    pub(crate) fn talk_set_message(
        &mut self,
        message: Option<&str>,
        icon: &str,
        predefined: Option<&str>,
        clear: Option<&str>,
        account: Option<&str>,
        all: bool,
    ) -> Result<Vec<u64>, CmdError> {
        let targets = self.talk_status_targets(account, all)?;
        let clear = match clear {
            Some(c) => Some(parse_clear(c)?),
            None => None,
        };
        let change =
            match predefined {
                Some(id) => {
                    let (_, from, list) = self.talk_chats.predefined.as_ref().ok_or_else(|| {
                        CmdError::Params("`predefined` is not one of the messages the server offered (talk.predefinedStatuses)".into())
                    })?;
                    // The list is one server's: its ids mean nothing to another's.
                    if targets.len() != 1 || targets.first() != Some(from) {
                        return Err(CmdError::Params("`predefined` is a message of one account's server: name that `account`, not `all`".into()));
                    }
                    let ready = list.iter().find(|p| p.id == id).ok_or_else(|| {
                        CmdError::Params("`predefined` is not one of the messages the server offered (talk.predefinedStatuses)".into())
                    })?;
                    let clear_at = self.clear_time(clear.unwrap_or(ready.clear))?;
                    StatusChange::Predefined { id: ready.id.clone(), clear_at }
                }
                None => {
                    let text = message.map(str::trim).unwrap_or_default();
                    if text.is_empty() || text.chars().count() > SET_TEXT || text.chars().any(|c| c.is_control() || is_invisible(c)) {
                        return Err(CmdError::Params(format!("`message` is one line of at most {SET_TEXT} characters")));
                    }
                    if icon.chars().count() > STATUS_ICON || icon.chars().any(|c| c.is_control() || c.is_whitespace() || is_invisible(c)) {
                        return Err(CmdError::Params(format!("`icon` is an emoji of at most {STATUS_ICON} characters")));
                    }
                    StatusChange::Custom {
                        icon: icon.to_string(),
                        text: text.to_string(),
                        clear_at: self.clear_time(clear.unwrap_or(ClearAfter::Never))?,
                    }
                }
            };
        self.talk_ask_change(targets, change)
    }

    /// The time `clear` names by the session's clock; refused when it isn't within the next 400 days.
    fn clear_time(&self, clear: ClearAfter) -> Result<i64, CmdError> {
        let at = clear.at(&self.clock);
        let now = self.clock.now;
        if at == 0 || (at > now && at <= now.saturating_add(CLEAR_MAX_SECS)) {
            Ok(at)
        } else {
            Err(CmdError::Params("`clear` is not a time within the next 400 days".into()))
        }
    }

    fn talk_status_change(&mut self, change: StatusChange, account: Option<&str>, all: bool) -> Result<Vec<u64>, CmdError> {
        let targets = self.talk_status_targets(account, all)?;
        self.talk_ask_change(targets, change)
    }

    /// `change` handed to the workers of `targets`, each with an ask of its own.
    fn talk_ask_change(&mut self, targets: Vec<String>, change: StatusChange) -> Result<Vec<u64>, CmdError> {
        // A change whose answer never came (its worker stopped) makes way for the newest.
        while self.talk_chats.status_asks.len().saturating_add(targets.len()) > STATUS_ASKS_MAX {
            let Some(oldest) = self.talk_chats.status_asks.keys().min().copied() else { break };
            self.talk_chats.status_asks.remove(&oldest);
        }
        let mut asks = Vec::new();
        for account in targets {
            let ask = self.fresh_id();
            self.talk_chats.status_asks.insert(ask, account.clone());
            self.push_job(Job::Talk { job: talk::Job::SetStatus { account, ask, change: change.clone() } });
            asks.push(ask);
        }
        Ok(asks)
    }

    /// The ready-made messages asked of `account`'s server (else the open room's, else the first):
    /// the ask's number; the list comes back later ([`TalkChats::predefined`]).
    pub(crate) fn talk_ask_predefined(&mut self, account: Option<&str>) -> Result<u64, CmdError> {
        let account = self.talk_status_targets(account, false)?.into_iter().next().ok_or_else(|| CmdError::Disabled(NO_STATUS_APP.into()))?;
        let ask = self.fresh_id();
        self.talk_chats.predefined = Some((ask, account.clone(), Vec::new()));
        self.talk_chats.predefined_ask = Some(ask);
        self.push_job(Job::Talk { job: talk::Job::Predefined { account, ask } });
        Ok(ask)
    }
}

/// What a status command says when no server has the app.
const NO_STATUS_APP: &str = "no Nextcloud server has the user status app";

/// When a message clears itself, as a command's word says it: `never`, `today`, `week`, or a
/// number of minutes (`30m`) or hours (`4h`), at least one.
pub(super) fn parse_clear(word: &str) -> Result<ClearAfter, CmdError> {
    let bad = || CmdError::Params("`clear` is never, today, week, or a number of minutes or hours such as 30m, 4h".into());
    match word {
        "never" => return Ok(ClearAfter::Never),
        "today" => return Ok(ClearAfter::Today),
        "week" => return Ok(ClearAfter::Week),
        _ => {}
    }
    let (digits, per) = match (word.strip_suffix('m'), word.strip_suffix('h')) {
        (Some(d), _) => (d, 1u64),
        (_, Some(d)) => (d, 60),
        _ => return Err(bad()),
    };
    if digits.is_empty() || digits.len() > 9 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad());
    }
    let minutes = digits.parse::<u64>().map_err(|_| bad())?.checked_mul(per).filter(|m| (1..=CLEAR_MAX_MINUTES).contains(m)).ok_or_else(bad)?;
    u32::try_from(minutes).map(ClearAfter::Minutes).map_err(|_| bad())
}
