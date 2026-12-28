// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Nextcloud and its Talk meetings: each account's server, its sign-in and what it offers, and
//! the Talk conversations made for appointments. The engine only asks: the worker's thread calls
//! Nextcloud, and what comes back waits here for the window that asked, as Webex's answers do
//! (`pim/webex.rs`). A conversation is followed only for an appointment that is the user's own and
//! whose link is on one of the user's Nextcloud servers: a stranger's link never makes Quatrelle
//! reach out.

use std::collections::VecDeque;

use quatrelle_model::{NextcloudCaps, NextcloudError, TalkFields, TalkMeeting, same_origin, talk_link_parts, valid_nextcloud_base};

use super::*;

/// The longest login name kept for a Nextcloud server.
const USER_MAX: usize = 255;
/// The most Talk meetings asked for at once, and the most answers kept for windows to take.
pub const TALK_ASKS_MAX: usize = 16;
/// The most updates of Talk meetings on their way at once.
const TALK_UPDATES_MAX: usize = 64;
/// The file of the Talk meetings Quatrelle made ([`TalkState::made`]).
pub const TALK_MADE: &str = "talk-meetings-made.json";
/// The most meetings made kept: past it, the oldest goes (and is followed no more).
const TALK_MADE_MAX: usize = 1000;
/// The largest [`TALK_MADE`] read.
const TALK_MADE_FILE_MAX: u64 = 1 << 20;
/// How long a check that failed for want of the server waits to be asked again, the first time
/// and at most (seconds): twice as long each time in between, as the mail's connection does.
const CHECK_AGAIN_FIRST: i64 = 30;
const CHECK_AGAIN_MAX: i64 = 15 * 60;

/// What is known of an account's Nextcloud server and of its sign-in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NextcloudAccount {
    /// What the server offers, once asked while signed in.
    pub caps: Option<NextcloudCaps>,
    /// A sign-in in the browser is waiting.
    pub signing_in: bool,
    /// Sign-outs asked and not answered yet: no sign-in starts until they are, or the sign-out
    /// would forget what it keeps (and revoke it at the server signed out of).
    pub signing_out: u32,
    /// What went wrong last: the check, the sign-in, the sign-out or a Talk meeting's sign-in.
    pub error: Option<NextcloudError>,
    /// The user's id on the server when the account's own access token (OpenID Connect) was
    /// accepted there: the account counts as signed in without an app password.
    pub token_user: Option<String>,
    /// The check failed, and nothing it said is the user's to settle (the network, a server
    /// busy, failing or in maintenance): when it is asked again (Unix seconds), and how many
    /// times in a row it failed so.
    pub check_again: Option<i64>,
    pub check_failures: u32,
}

/// Whether a check failed for want of the server (the network, a server busy or failing), not
/// because of what it said: what the server offered stays known, and a conversation running
/// goes on.
fn server_away(e: &NextcloudError) -> bool {
    match e {
        NextcloudError::Network(_) | NextcloudError::Busy { .. } => true,
        NextcloudError::Refused { status, .. } => *status == 429 || *status >= 500,
        _ => false,
    }
}

/// Whether a failed check is asked again by itself: not when the sign-in was refused, which the
/// user settles (signing in again asks it).
fn check_again(e: &NextcloudError) -> bool {
    !matches!(e, NextcloudError::SignIn | NextcloudError::PasswordRefused)
}

/// Every account's Nextcloud, by account id.
#[derive(Default)]
pub struct NextcloudState {
    pub accounts: HashMap<String, NextcloudAccount>,
}

/// A Talk meeting on its way.
pub struct TalkAsk {
    /// The account whose server makes it.
    pub account: String,
    pub fields: TalkFields,
    /// Its window closed: nobody takes the answer.
    pub abandoned: bool,
}

/// The Talk meetings on their way, made, changed and being deleted.
#[derive(Default)]
pub struct TalkState {
    /// Creations on their way, by `ask` (at most [`TALK_ASKS_MAX`]).
    pub asks: HashMap<u64, TalkAsk>,
    /// Their answers, with the account whose server made the meeting, until the window that asked
    /// takes them. At most [`TALK_ASKS_MAX`]: past that, the oldest nobody took goes, and its
    /// conversation with it.
    pub answers: HashMap<u64, (String, Result<TalkMeeting, NextcloudError>)>,
    /// What each conversation made or changed in this run was last sent with, by its link.
    pub sent: HashMap<String, TalkFields>,
    /// What each update on its way started from, oldest first: what Talk had before it, put back
    /// in `sent` when the update fails. At most [`TALK_UPDATES_MAX`] in all.
    pub unacknowledged: HashMap<String, VecDeque<TalkFields>>,
    /// The links of the conversations Quatrelle made for appointments, oldest first, kept from
    /// one run to the next ([`TALK_MADE`], the latest [`TALK_MADE_MAX`]): only those, and those
    /// made or changed in this run, are followed. A link an appointment brings by a sync (someone
    /// else writing in a shared calendar) never renames nor deletes a conversation.
    pub made: VecDeque<String>,
    /// Conversations being deleted: asked of Nextcloud, not answered yet.
    pub deleting: usize,
    /// Quatrelle is closing with a meeting of an open window to delete.
    pub closing: bool,
}

/// Why the address given isn't a Nextcloud server's, in words. The address isn't said back: a
/// password typed into it would go wherever the error goes.
fn not_a_server(given: &str) -> CmdError {
    if given.get(..7).is_some_and(|h| h.eq_ignore_ascii_case("http://")) {
        CmdError::Params("this address isn't protected: a Nextcloud server's address starts with https://".into())
    } else {
        CmdError::Params("this is not a Nextcloud server's address (https://cloud.example.org, with no name, password, `?` or `#` in it)".into())
    }
}

impl Session {
    /// What is known of the account's Nextcloud: `None` until something was asked of it.
    pub fn nextcloud_of(&self, account: &str) -> Option<&NextcloudAccount> {
        self.nextcloud.accounts.get(account)
    }

    /// Who the account is on its Nextcloud: the user signed in with a password in the browser,
    /// else the one its organization's token was accepted for.
    pub fn nextcloud_user(&self, account: &str) -> Option<&str> {
        let a = self.account(account)?;
        a.config.nextcloud_user.as_deref().or_else(|| self.nextcloud_of(account)?.token_user.as_deref())
    }

    /// Whether the account is signed in to its Nextcloud server, by a password or by its token.
    pub fn nextcloud_signed_in(&self, account: &str) -> bool {
        self.nextcloud_user(account).is_some()
    }

    /// The account's Nextcloud server, as kept.
    fn nextcloud_server(&self, account: &str) -> Option<&str> {
        self.account(account)?.config.nextcloud.as_deref()
    }

    /// The account whose Nextcloud server makes a Talk meeting for an appointment of `account`'s:
    /// its own, or else the only account that has one. `None` when none has one, or several
    /// others do: [`Session::talk_servers`] lists them to choose from.
    pub fn talk_server_for(&self, account: &str) -> Option<String> {
        if self.nextcloud_server(account).is_some() {
            return Some(account.to_string());
        }
        let mut with = self.accounts.iter().filter(|a| a.config.nextcloud.is_some());
        match (with.next(), with.next()) {
            (Some(a), None) => Some(a.config.id.clone()),
            _ => None,
        }
    }

    /// The accounts that have a Nextcloud server, (id, address), in the accounts' order.
    pub fn talk_servers(&self) -> Vec<(String, String)> {
        self.accounts.iter().filter(|a| a.config.nextcloud.is_some()).map(|a| (a.config.id.clone(), a.config.email.clone())).collect()
    }

    /// Whether a Talk meeting of this event's would be the user's to change: Webex's rule.
    pub fn talk_can_hold(&self, e: &CalEvent) -> bool {
        self.webex_can_hold(e)
    }

    /// The account's settings when `link` is a Talk link on its Nextcloud server.
    pub(crate) fn talk_on(&self, account: &str, link: &str) -> Option<AccountConfig> {
        let (origin, _) = talk_link_parts(link)?;
        let a = self.account(account)?;
        a.config.nextcloud.as_deref().is_some_and(|server| same_origin(&origin, server)).then(|| a.config.clone())
    }

    /// The settings of the account whose Nextcloud server `link` is on: `account`'s first, else
    /// another's that has that server (a meeting made on another account's server, the
    /// appointment's account having none). One signed in to it comes before one that isn't: two
    /// accounts may have the same server.
    pub(crate) fn talk_owner(&self, account: Option<&str>, link: &str) -> Option<AccountConfig> {
        let ids = account.into_iter().chain(self.accounts.iter().map(|a| a.config.id.as_str()));
        let on: Vec<AccountConfig> = ids.filter_map(|id| self.talk_on(id, link)).collect();
        on.iter().find(|c| self.nextcloud_signed_in(&c.id)).or_else(|| on.first()).cloned()
    }

    /// An event of `account`'s whose Talk meeting is followed: the user's own, its link on one of
    /// the user's Nextcloud servers. The settings of that server's account, and the link.
    fn talk_followed(&self, account: &str, e: &CalEvent) -> Option<(AccountConfig, String)> {
        let link = e.talk_link.as_deref().filter(|l| self.talk_can_hold(e) && self.talk_made_here(l))?;
        Some((self.talk_owner(Some(account), link)?, link.to_string()))
    }

    /// An appointment of the user's changed from `before` to `after`: its Talk meeting is sent
    /// what differs from what it was last sent, or else from what `before` said. The worker
    /// unbinds it from the event when its title, times or repeat change, and renames it.
    pub(crate) fn talk_follow(&mut self, account: &str, before: Option<&CalEvent>, after: &CalEvent) {
        let Some((config, link)) = self.talk_followed(account, after) else { return };
        let now = TalkFields::of(after);
        let last = match self.talk.sent.get(&link) {
            Some(sent) => sent.clone(),
            None => match before.filter(|b| b.talk_link.as_deref() == Some(link.as_str())) {
                Some(b) => TalkFields::of(b),
                None => return,
            },
        };
        if now == last {
            return;
        }
        // Too many on their way: the next save sends it.
        let _ = self.talk_send(config, link, last, now);
    }

    /// Send a conversation what changed: kept as sent, and what Talk had kept until it answers.
    /// `false`, nothing sent nor kept, while [`TALK_UPDATES_MAX`] updates are on their way: the
    /// next change sends the difference.
    pub(crate) fn talk_send(&mut self, account: AccountConfig, link: String, before: TalkFields, after: TalkFields) -> bool {
        if self.talk.unacknowledged.values().map(VecDeque::len).sum::<usize>() >= TALK_UPDATES_MAX {
            return false;
        }
        self.talk.sent.insert(link.clone(), after.clone());
        self.talk.unacknowledged.entry(link.clone()).or_default().push_back(before.clone());
        self.jobs.push(Job::TalkUpdate { account, link, before, after });
        true
    }

    /// An appointment of the user's is deleted: so is its Talk meeting. One occurrence of a
    /// series leaves the series' meeting alone.
    pub(crate) fn talk_gone(&mut self, account: &str, e: &CalEvent, occurrence: Option<i64>) {
        let Some((config, link)) = self.talk_followed(account, e) else { return };
        if occurrence.is_some() && e.rrule.is_some() {
            return;
        }
        self.talk_delete(config, link);
    }

    /// The appointment of the Talk meeting at `link`: its title and its start, as it was last sent,
    /// else as an appointment here says them.
    pub(in crate::session) fn talk_meeting_at(&self, link: &str) -> Option<(String, i64)> {
        let line = |t: &str| quatrelle_model::pim::teams::one_line(t);
        if let Some(f) = self.talk.sent.get(link) {
            return Some((line(&f.title), f.start));
        }
        let mut events = self.pim.values().flat_map(|p| p.events.iter());
        events.find(|e| e.event.talk_link.as_deref() == Some(link)).map(|e| (line(&e.event.summary), e.event.start))
    }

    /// The conversation at `link`, when it is one of `account`'s listed: its name and its token.
    pub(in crate::session) fn talk_row_at(&self, account: &str, link: &str) -> Option<(String, String)> {
        let (_, token) = talk_link_parts(link)?;
        let row = self.talk_chats.row(&quatrelle_model::pim::talk::row_id(account, &token))?;
        Some((row.name.clone(), token.to_string()))
    }

    /// Whether the conversation at `link` was made by Quatrelle here, or made or changed in this
    /// run.
    pub(crate) fn talk_made_here(&self, link: &str) -> bool {
        self.talk.sent.contains_key(link) || self.talk.made.iter().any(|l| l == link)
    }

    /// The conversation at `link` was made here: kept as one, the oldest going past
    /// [`TALK_MADE_MAX`].
    pub(crate) fn talk_note_made(&mut self, link: &str) {
        if self.talk.made.iter().any(|l| l == link) {
            return;
        }
        self.talk.made.push_back(link.to_string());
        while self.talk.made.len() > TALK_MADE_MAX {
            self.talk.made.pop_front();
        }
        self.save_talk_made();
    }

    /// Reads [`TALK_MADE`] as the session opens: a damaged one is read as none (its meetings are
    /// followed no more) and never saved over.
    pub(in crate::session) fn load_talk_made(&mut self) {
        let Some(store) = &self.store else { return };
        match store.load_doc_within::<VecDeque<String>>(TALK_MADE, TALK_MADE_FILE_MAX) {
            Ok(mut made) => {
                while made.len() > TALK_MADE_MAX {
                    made.pop_front();
                }
                self.talk.made = made;
            }
            Err(e) => {
                log::warn!("{TALK_MADE}: {e}");
                self.docs_unread.insert(TALK_MADE);
            }
        }
    }

    fn save_talk_made(&self) {
        if self.docs_unread.contains(TALK_MADE) {
            return;
        }
        let Some(store) = &self.store else { return };
        if let Err(e) = store.save_doc(TALK_MADE, &self.talk.made) {
            log::warn!("{TALK_MADE}: {e}");
        }
    }

    /// Ask Nextcloud to delete a conversation: it counts as being deleted until the answer is in.
    pub(crate) fn talk_delete(&mut self, account: AccountConfig, link: String) {
        self.talk.sent.remove(&link);
        if self.talk.made.iter().any(|l| *l == link) {
            self.talk.made.retain(|l| *l != link);
            self.save_talk_made();
        }
        self.talk.unacknowledged.remove(&link);
        self.talk.deleting = self.talk.deleting.saturating_add(1);
        self.jobs.push(Job::TalkDelete { account, link });
    }

    /// Whether a conversation is still being deleted, or a creation given up may still bring one.
    pub fn talk_deleting(&self) -> bool {
        self.talk.deleting > 0 || self.talk.asks.values().any(|a| a.abandoned)
    }

    /// The answer to a creation, once, for the window that asked: the account whose server made
    /// the meeting, and the meeting or why not.
    pub fn talk_take_answer(&mut self, ask: u64) -> Option<(String, Result<TalkMeeting, NextcloudError>)> {
        self.talk.answers.remove(&ask)
    }

    /// Ask for a meeting: its `ask`, or refused while [`TALK_ASKS_MAX`] are on their way.
    pub(crate) fn talk_ask(&mut self, asked: TalkAsk) -> Result<u64, CmdError> {
        if self.talk.asks.len() >= TALK_ASKS_MAX {
            return Err(CmdError::Disabled(format!("at most {TALK_ASKS_MAX} Talk meetings are asked for at once: wait for their answers")));
        }
        let ask = self.fresh_id();
        self.talk.asks.insert(ask, asked);
        Ok(ask)
    }

    /// The checks waiting to be asked again whose time has come ([`NextcloudAccount::check_again`]);
    /// none while working offline. A time past the longest wait is the clock set back: due.
    pub(crate) fn nextcloud_checks_due(&mut self) {
        if self.prefs.work_offline {
            return;
        }
        let now = self.clock.now;
        let due: Vec<AccountConfig> = self
            .accounts
            .iter()
            .filter(|a| a.config.nextcloud.is_some())
            .filter(|a| {
                let at = self.nextcloud.accounts.get(&a.config.id).and_then(|n| n.check_again);
                at.is_some_and(|t| t <= now || t > now.saturating_add(CHECK_AGAIN_MAX))
            })
            .map(|a| a.config.clone())
            .collect();
        for config in due {
            if let Some(n) = self.nextcloud.accounts.get_mut(&config.id) {
                n.check_again = None;
            }
            self.jobs.push(Job::NextcloudCheck { account: config });
        }
    }

    /// The account came online, or work offline ended: a check waiting is asked now.
    pub(in crate::session) fn nextcloud_check_now(&mut self, account: &str) {
        let now = self.clock.now;
        if let Some(n) = self.nextcloud.accounts.get_mut(account)
            && n.check_again.is_some()
        {
            n.check_again = Some(now);
        }
    }

    /// Each account's Nextcloud server is asked what it offers as the session opens.
    pub(in crate::session) fn nextcloud_start(&mut self) {
        let with: Vec<AccountConfig> = self.accounts.iter().filter(|a| a.config.nextcloud.is_some()).map(|a| a.config.clone()).collect();
        for account in with {
            self.jobs.push(Job::NextcloudCheck { account });
        }
    }

    /// `nextcloud.settings`: the account's Nextcloud server, or none (`""`). Another server, or
    /// none, signs out of the one before (its app password revoked and forgotten); the server is
    /// then asked what it offers.
    pub fn nextcloud_settings(&mut self, account: &str, server: &str) -> CmdResult {
        self.accounts_writable()?;
        let Some(before) = self.account(account).map(|a| a.config.clone()) else {
            return Err(CmdError::Params(format!("no account `{account}`")));
        };
        let given = server.trim();
        let base = if given.is_empty() { None } else { Some(valid_nextcloud_base(given).ok_or_else(|| not_a_server(given))?) };
        if base != before.nextcloud && self.nextcloud_leave(&before) {
            let n = self.nextcloud.accounts.entry(account.to_string()).or_default();
            n.signing_out = n.signing_out.saturating_add(1);
        }
        if let Some(a) = self.account_mut(account) {
            a.config.nextcloud = base.clone();
        }
        self.save_accounts()?;
        if let Some(config) = self.account(account).map(|a| a.config.clone()).filter(|c| c.nextcloud.is_some()) {
            self.jobs.push(Job::NextcloudCheck { account: config });
        }
        Ok(serde_json::json!({ "account": account, "server": base.unwrap_or_default() }))
    }

    /// The account's Nextcloud server is left (another one set, none, or the account removed):
    /// a sign-in waiting for the browser stops, and one kept is signed out of (`true`: a sign-out
    /// was asked). Sign-outs still unanswered stay counted. Saved by the caller.
    pub(in crate::session) fn nextcloud_leave(&mut self, config: &AccountConfig) -> bool {
        let before = self.nextcloud.accounts.remove(&config.id).unwrap_or_default();
        if before.signing_in {
            self.jobs.push(Job::NextcloudCancelSignIn { account: config.id.clone() });
        }
        if before.signing_out > 0 {
            self.nextcloud.accounts.insert(config.id.clone(), NextcloudAccount { signing_out: before.signing_out, ..NextcloudAccount::default() });
        }
        let signs_out = config.nextcloud_user.is_some();
        if signs_out {
            self.jobs.push(Job::NextcloudSignOut { account: config.clone() });
        }
        if let Some(a) = self.account_mut(&config.id) {
            a.config.nextcloud_user = None;
        }
        signs_out
    }

    /// `nextcloud.signOut`: who signed in is forgotten here at once, and the worker, given who it
    /// was, revokes the app password and forgets it whatever the server says.
    pub fn nextcloud_sign_out(&mut self, account: &str) -> CmdResult {
        self.accounts_writable()?;
        let Some(config) = self.account(account).map(|a| a.config.clone()) else {
            return Err(CmdError::Params(format!("no account `{account}`")));
        };
        self.talk_chats.signed_out.insert(account.to_string());
        let n = self.nextcloud.accounts.entry(account.to_string()).or_default();
        *n = NextcloudAccount { signing_out: n.signing_out.saturating_add(1), ..NextcloudAccount::default() };
        if let Some(a) = self.account_mut(account) {
            a.config.nextcloud_user = None;
        }
        self.save_accounts()?;
        self.jobs.push(Job::NextcloudSignOut { account: config });
        Ok(serde_json::json!({}))
    }

    pub(in crate::session) fn nextcloud_checked(
        &mut self,
        account: &str,
        caps: Option<NextcloudCaps>,
        error: Option<NextcloudError>,
        token_user: Option<String>,
    ) {
        if self.account(account).is_none() {
            return;
        }
        let now = self.clock.now;
        let n = self.nextcloud.accounts.entry(account.to_string()).or_default();
        let token_user = token_user.map(|u| u.chars().take(USER_MAX).collect::<String>()).filter(|u| !u.trim().is_empty());
        // The server away for a moment: what it offered stays known and the conversations go on
        // (they stopped, the one open closed, until the next start). Who the token signed in
        // as, when said, is kept.
        if caps.is_none() && n.caps.is_some() && error.as_ref().is_some_and(server_away) {
            if token_user.is_some() {
                n.token_user = token_user;
            }
            return;
        }
        let back = caps.is_some();
        let again = caps.is_none() && error.as_ref().is_some_and(check_again);
        n.caps = caps;
        n.error = error;
        n.token_user = token_user;
        // Not known yet: asked again later, twice as late each time, and at once as the account
        // comes online.
        if again {
            n.check_failures = n.check_failures.saturating_add(1);
            let doubled = CHECK_AGAIN_FIRST.saturating_mul(1i64 << n.check_failures.saturating_sub(1).min(16));
            n.check_again = Some(now.saturating_add(doubled.min(CHECK_AGAIN_MAX)));
        } else {
            (n.check_again, n.check_failures) = (None, 0);
        }
        self.talk_reconcile();
        if back {
            self.cloud_looked_at(account);
            self.cloud_retry_unshares(account);
        }
    }

    /// A sign-in on `server` is over: who signed in is kept, and the server asked what it offers.
    /// Made on a server the account no longer has (another set since, none, or the account
    /// gone), nothing is kept: it is undone there.
    pub(in crate::session) fn nextcloud_sign_in_done(&mut self, account: &str, server: &str, user: Option<String>, error: Option<NextcloudError>) {
        let user = user.map(|u| u.chars().take(USER_MAX).collect::<String>()).filter(|u| !u.trim().is_empty());
        if self.nextcloud_server(account) != Some(server) {
            if let (Some(user), None) = (user, &error) {
                self.nextcloud_undo(account, server, user);
            }
            return;
        }
        let error = match (&user, error) {
            (_, Some(e)) => Some(e),
            (Some(_), None) => None,
            (None, None) => Some(NextcloudError::Failed("Nextcloud didn't say who signed in".into())),
        };
        let n = self.nextcloud.accounts.entry(account.to_string()).or_default();
        n.signing_in = false;
        n.error = error.clone();
        let (Some(user), None) = (user, error) else { return };
        if let Some(a) = self.account_mut(account) {
            a.config.nextcloud_user = Some(user);
        }
        let _ = self.save_accounts();
        if let Some(config) = self.account(account).map(|a| a.config.clone()) {
            self.jobs.push(Job::NextcloudCheck { account: config });
        }
    }

    /// Undo a sign-in made on `server`, which the account no longer has: the worker revokes its
    /// app password there and forgets it (the keychain keeps it under the account), as for a
    /// sign-out; nothing goes to the account's server of now.
    fn nextcloud_undo(&mut self, account: &str, server: &str, user: String) {
        if valid_nextcloud_base(server).as_deref() != Some(server) {
            return;
        }
        let config = match self.account(account) {
            Some(a) => a.config.clone(),
            None => AccountConfig { id: account.to_string(), ..AccountConfig::default() },
        };
        if self.account(account).is_some() {
            let n = self.nextcloud.accounts.entry(account.to_string()).or_default();
            n.signing_out = n.signing_out.saturating_add(1);
        }
        let config = AccountConfig { nextcloud: Some(server.to_string()), nextcloud_user: Some(user), ..config };
        self.jobs.push(Job::NextcloudSignOut { account: config });
    }

    /// A sign-out is over: forgotten here whatever the server said; a revocation refused is said.
    pub(in crate::session) fn nextcloud_signed_out(&mut self, account: &str, error: Option<NextcloudError>) {
        let Some(had) = self.account(account).map(|a| a.config.nextcloud_user.is_some()) else {
            self.nextcloud.accounts.remove(account);
            return;
        };
        self.talk_chats.signed_out.insert(account.to_string());
        let n = self.nextcloud.accounts.entry(account.to_string()).or_default();
        n.signing_out = n.signing_out.saturating_sub(1);
        n.caps = None;
        n.error = error;
        if had {
            if let Some(a) = self.account_mut(account) {
                a.config.nextcloud_user = None;
            }
            let _ = self.save_accounts();
        }
        self.talk_reconcile();
    }

    /// A Talk answer says the sign-in is gone: File › Info says so for the accounts of that server.
    fn talk_lapsed(&mut self, link: &str, error: Option<&NextcloudError>) {
        if !matches!(error, Some(NextcloudError::SignIn)) {
            return;
        }
        let ids: Vec<String> = self.accounts.iter().filter(|a| self.talk_on(&a.config.id, link).is_some()).map(|a| a.config.id.clone()).collect();
        for id in ids {
            self.nextcloud_lapsed(&id);
        }
    }

    /// A Nextcloud answer says the account's sign-in is gone. If the token was what signed it in,
    /// that is no longer counted and the server is asked once more (the network doesn't try a
    /// refused token again, so this doesn't loop).
    fn nextcloud_lapsed(&mut self, account: &str) {
        let n = self.nextcloud.accounts.entry(account.to_string()).or_default();
        n.error = Some(NextcloudError::SignIn);
        if n.token_user.take().is_some()
            && let Some(config) = self.account(account).map(|a| a.config.clone())
        {
            self.jobs.push(Job::NextcloudCheck { account: config });
        }
    }

    pub(in crate::session) fn talk_created(&mut self, ask: u64, meeting: Option<TalkMeeting>, error: Option<NextcloudError>) {
        let Some(asked) = self.talk.asks.remove(&ask) else { return };
        if matches!(error, Some(NextcloudError::SignIn)) && self.account(&asked.account).is_some() {
            self.nextcloud_lapsed(&asked.account);
        }
        // Only a link on the server asked is taken: nothing is ever sent to another.
        let answer = match (meeting, error) {
            (_, Some(e)) => Err(e),
            (Some(m), None) => match self.talk_on(&asked.account, &m.link) {
                Some(config) => Ok((config, m)),
                None => Err(NextcloudError::Failed("Nextcloud answered with a link to another server".into())),
            },
            (None, None) => Err(NextcloudError::Failed("Nextcloud gave no answer".into())),
        };
        if asked.abandoned {
            if let Ok((config, m)) = answer {
                self.talk_delete(config, m.link);
            }
            return;
        }
        let answer = answer.map(|(_, m)| m);
        if let Ok(m) = &answer {
            self.talk.sent.insert(m.link.clone(), asked.fields);
            self.talk_note_made(&m.link);
        }
        // Answers nobody takes (asked by an agent, whose window never was) don't pile up.
        if self.talk.answers.len() >= TALK_ASKS_MAX
            && let Some(oldest) = self.talk.answers.keys().min().copied()
            && let Some((account, Ok(m))) = self.talk.answers.remove(&oldest)
            && let Some(config) = self.talk_on(&account, &m.link)
        {
            self.talk_delete(config, m.link);
        }
        self.talk.answers.insert(ask, (asked.account, answer));
    }

    pub(in crate::session) fn talk_updated(&mut self, link: &str, error: Option<NextcloudError>) {
        self.talk_lapsed(link, error.as_ref());
        let started_from = self.talk.unacknowledged.get_mut(link).and_then(VecDeque::pop_front);
        if self.talk.unacknowledged.get(link).is_some_and(VecDeque::is_empty) {
            self.talk.unacknowledged.remove(link);
        }
        let Some(error) = error else { return };
        if let Some(from) = started_from {
            // Talk still has what it had: the next save sends the difference again, and the
            // updates still out started from something Talk now lacks too.
            if let Some(q) = self.talk.unacknowledged.get_mut(link) {
                q.iter_mut().for_each(|f| *f = from.clone());
            }
            self.talk.sent.insert(link.to_string(), from);
        }
        self.notice_with("The Talk meeting couldn't be updated: {error}", &[("error", &error.to_string())], true);
    }

    pub(in crate::session) fn talk_deleted(&mut self, link: &str, error: Option<NextcloudError>) {
        self.talk.deleting = self.talk.deleting.saturating_sub(1);
        self.talk_lapsed(link, error.as_ref());
        if let Some(e) = error {
            self.notice_with("The Talk meeting couldn't be deleted: {error}", &[("error", &e.to_string())], true);
        }
    }
}
