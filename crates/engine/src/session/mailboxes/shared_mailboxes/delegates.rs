// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The delegates of an Exchange account's own mailbox (Outlook's Delegate Access): read each time
//! the window opens, never kept; changed only with `confirm`, after the summary of what changes
//! (`delegates.save` without it writes nothing and gives the summary); then read again, and what
//! the server refused, didn't keep or left to someone taken off is said ([`DelegateGap`]).
//!
//! A delegate reads the owner's mail and writes in their name: someone is added by a whole
//! address alone, nothing is sent for someone who isn't touched, a level given on a folder itself
//! (Custom) is kept and never given, and a list that isn't whole isn't changed. AI agents have
//! none of these commands ([`Session::agent_command`]). When the list changed on the server
//! meanwhile, nothing is written: the same changes, made again on what it has now
//! ([`DelegatesView::again`]), are to be looked at and confirmed again.

use std::sync::atomic::{AtomicU64, Ordering};

use quatrelle_model::job::{
    DELEGATES_CHANGED, Delegate, DelegateChange, DelegateFolder, DelegateGap, DelegateLevel, DelegateRefusal, Delegates, DelegatesAnswer,
    DelegatesWrite, MAX_DELEGATES, MeetingDelivery, PERMISSION_NAME_CHARS, delegate_changes, delegate_gaps,
};

use super::*;

/// Numbers the readings, so a late answer to an earlier window is told from the current one's.
static ASKED: AtomicU64 = AtomicU64::new(1);

/// The window on a mailbox's delegates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DelegatesView {
    pub account: String,
    pub ask: u64,
    /// What the server listed last; `None` while reading, or when what it has isn't known.
    pub read: Option<Delegates>,
    pub loading: bool,
    pub writing: bool,
    pub error: Option<String>,
    /// The list last written, what the server refused of it, and where what came back isn't it
    /// (empty: as asked).
    pub asked: Option<Delegates>,
    pub refused: Vec<DelegateRefusal>,
    pub gaps: Option<Vec<DelegateGap>>,
    /// The changes made again on a list that changed on the server meanwhile (nothing was
    /// written): to look at and confirm again.
    pub again: Option<Delegates>,
    /// What had changed there meanwhile: someone added by another hand is to be seen.
    pub meanwhile: Vec<DelegateChange>,
    /// A write whose answer came without the list (the connection lost): what was asked and what
    /// was there before, held against the list once it's read again.
    pub unknown: Option<Box<(Delegates, Delegates)>>,
    /// Counts the server's answers: the window takes its list again at each.
    pub revision: u64,
    /// The window was closed while it was being written: what comes of it is said in the main
    /// window, when it isn't all that was asked.
    pub put_away: bool,
    /// When it was last written.
    pub written: i64,
}

/// A write whose window was closed is waited for that long (seconds) before another is opened.
const ANSWERED_WITHIN: i64 = 300;

/// A delegate as a command gives them, over what the server lists of them (`None`: someone new,
/// with Outlook's rights where none are said).
fn delegate_of(v: &serde_json::Value, was: Option<&Delegate>, address: &str) -> Result<Delegate, CmdError> {
    let mut d = was.cloned().unwrap_or_else(|| Delegate::new(address));
    for f in DelegateFolder::ALL {
        let Some(name) = v.get(f.id()).filter(|n| !n.is_null()) else { continue };
        let level = name.as_str().and_then(DelegateLevel::from_name);
        let level = level.ok_or_else(|| CmdError::Params(format!("not a level: {name}")))?;
        if level == DelegateLevel::Custom && d.levels.get(f) != level {
            return Err(CmdError::Params("custom rights are given on the folder itself, not to a delegate".into()));
        }
        // Said again as it is, it changes nothing (copies the server gives with it stay).
        if d.levels.get(f) != level {
            d.set_level(f, level);
        }
    }
    let flag = |name: &str| match v.get(name) {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(b) => b.as_bool().map(Some).ok_or_else(|| CmdError::Params(format!("{name}: true or false"))),
    };
    if let Some(copies) = flag("copies")? {
        // Copies someone who isn't an editor has already are the server's to keep.
        if copies && !d.may_receive_copies() && !was.is_some_and(|w| w.copies && w.levels.calendar == d.levels.calendar) {
            return Err(CmdError::Params("only an editor of the calendar receives copies of the meeting requests".into()));
        }
        d.copies = copies;
    }
    if let Some(private) = flag("private")? {
        d.private = private;
    }
    if was.is_none() {
        let name = v.get("name").and_then(|n| n.as_str()).unwrap_or_default();
        d.name = quatrelle_model::pim::teams::short_line(name, PERMISSION_NAME_CHARS);
    }
    Ok(d)
}

impl Session {
    /// Why `account`'s delegates can't be read here, in Quatrelle's words (a key of the
    /// interface's catalogs), or `None` when they can: an Exchange account, connected.
    pub fn delegates_refused(&self, account: &str) -> Option<&'static str> {
        let Some(a) = self.account(account) else { return Some("no such account") };
        if a.config.graph.is_some() {
            return Some(
                "Microsoft 365 doesn't let Quatrelle change delegates: in Outlook, they're in File › Info › Account Settings › Delegate Access",
            );
        }
        if a.is_local() || a.config.ews.is_none() {
            return Some("only an Exchange server keeps delegates");
        }
        if self.prefs.work_offline || !a.status.is_online() {
            return Some("connect first: the server keeps the delegates");
        }
        None
    }

    /// Open the window on `account`'s delegates and ask the server for them.
    pub fn open_delegates(&mut self, account: &str) -> CmdResult {
        if let Some(why) = self.delegates_refused(account) {
            return Err(CmdError::Disabled(why.into()));
        }
        // Still being written, its window closed: that one is shown again, for what comes of it.
        let now = self.clock.now;
        if let Some(v) = self.delegates.as_mut().filter(|v| v.writing && v.put_away && now.saturating_sub(v.written) < ANSWERED_WITHIN) {
            if v.account != account {
                return Err(CmdError::Disabled("wait for the server's answer".into()));
            }
            v.put_away = false;
            return Ok(serde_json::json!({"account": account}));
        }
        let ask = ASKED.fetch_add(1, Ordering::Relaxed);
        self.delegates = Some(DelegatesView {
            account: account.to_string(),
            ask,
            read: None,
            loading: true,
            writing: false,
            error: None,
            asked: None,
            refused: Vec::new(),
            gaps: None,
            again: None,
            meanwhile: Vec::new(),
            unknown: None,
            revision: 0,
            put_away: false,
            written: 0,
        });
        self.jobs.push(Job::Delegates { account: account.to_string(), ask, write: None });
        Ok(serde_json::json!({"account": account}))
    }

    /// Read them again (after a failure, or to see what changed meanwhile).
    pub fn reread_delegates(&mut self) -> CmdResult {
        let v = self.delegates.as_mut().ok_or_else(|| CmdError::Disabled("the delegates aren't open".into()))?;
        if v.loading || v.writing {
            return Ok(serde_json::json!({"asked": false}));
        }
        v.loading = true;
        v.error = None;
        let (account, ask) = (v.account.clone(), v.ask);
        self.jobs.push(Job::Delegates { account, ask, write: None });
        Ok(serde_json::json!({"asked": true}))
    }

    /// The window closed; while it's being written, what comes of it is still waited for.
    pub fn close_delegates(&mut self) -> CmdResult {
        match self.delegates.as_mut().filter(|v| v.writing) {
            Some(v) => v.put_away = true,
            None => self.delegates = None,
        }
        Ok(serde_json::json!({}))
    }

    /// The list to have in place of `read`, from what a command gives, checked: those read keep
    /// their address and ids as the server writes them, those added are addresses, those nobody
    /// can name stay as they are.
    fn delegates_wanted(&self, account: &str, read: &Delegates, v: &serde_json::Value) -> Result<Delegates, CmdError> {
        let list = v.get("delegates").and_then(|d| d.as_array()).ok_or_else(|| CmdError::Params("give the delegates".into()))?;
        if list.len() > MAX_DELEGATES {
            return Err(CmdError::Params(format!("at most {MAX_DELEGATES} delegates")));
        }
        let own = self.account(account).map(|a| a.config.email.clone()).unwrap_or_default();
        let mut out = Delegates { delivery: read.delivery, ..Default::default() };
        for given in list {
            let text = |name: &str| given.get(name).and_then(|x| x.as_str()).unwrap_or_default().trim().to_string();
            let who = Delegate { address: text("address"), sid: text("sid"), ..Default::default() };
            if !who.nameable() {
                return Err(CmdError::Params("a delegate is named by their address".into()));
            }
            let was = read.get(&who.key());
            let d = if was.is_some() {
                delegate_of(given, was, "")?
            } else {
                let address =
                    permissions::one_address(&who.address).ok_or_else(|| CmdError::Params(format!("not an email address: {}", who.address)))?;
                if address.eq_ignore_ascii_case(&own) {
                    return Err(CmdError::Params("that's this account itself: it has every right".into()));
                }
                delegate_of(given, None, &address)?
            };
            if out.get(&d.key()).is_some() {
                return Err(CmdError::Params(format!("{} is there twice", if d.address.is_empty() { &d.sid } else { &d.address })));
            }
            out.people.push(d);
        }
        out.people.extend(read.people.iter().filter(|d| !d.nameable()).cloned());
        if let Some(to) = v.get("delivery").filter(|d| !d.is_null()) {
            let to = to.as_str().and_then(MeetingDelivery::from_name).filter(|to| MeetingDelivery::GIVEN.contains(to) || read.delivery == Some(*to));
            out.delivery = Some(to.ok_or_else(|| CmdError::Params("not somewhere meeting requests can go".into()))?);
        }
        out.settle(read);
        Ok(out)
    }

    /// Have the delegates `v` gives in place of those read: without `confirm`, only the summary
    /// of what would change (nothing is written); with it, written person by person, then read
    /// again.
    pub fn save_delegates(&mut self, v: &serde_json::Value, confirm: bool) -> CmdResult {
        let view = self.delegates.as_ref().ok_or_else(|| CmdError::Disabled("open the delegates first".into()))?;
        if view.loading || view.writing {
            return Err(CmdError::Disabled("wait for the server's answer".into()));
        }
        let read = view.read.clone().ok_or_else(|| CmdError::Disabled("the server's delegates aren't known: read them again".into()))?;
        if let Some(why) = read.unwritable() {
            return Err(CmdError::Disabled(why.into()));
        }
        let (account, ask) = (view.account.clone(), view.ask);
        if let Some(why) = self.delegates_refused(&account) {
            return Err(CmdError::Disabled(why.into()));
        }
        let wanted = self.delegates_wanted(&account, &read, v)?;
        let changes = delegate_changes(&read, &wanted);
        if changes.is_empty() {
            return Ok(serde_json::json!({"changes": [], "nothing": true}));
        }
        if !confirm {
            return Ok(serde_json::json!({"changes": changes, "confirm": "nothing is written until this is run again with confirm: true"}));
        }
        log::info!("{account}: {} changes to the delegates written", changes.len());
        let now = self.clock.now;
        if let Some(view) = self.delegates.as_mut() {
            (view.writing, view.written) = (true, now);
            view.error = None;
            view.gaps = None;
            view.refused.clear();
            view.again = None;
            view.meanwhile.clear();
            view.unknown = None;
            view.asked = Some(wanted.clone());
        }
        self.watch_own_delegates(&account, ask, &read, &wanted);
        // The list the summary was made on goes with it: the server is held to it.
        self.jobs.push(Job::Delegates { account, ask, write: Some(Box::new(DelegatesWrite { wanted, seen: read })) });
        Ok(serde_json::json!({"writing": true, "changes": changes}))
    }

    /// The server's answer about an account's delegates came in.
    pub(in crate::session) fn delegates_answered(&mut self, account: &str, ask: u64, answer: DelegatesAnswer) {
        // The mailbox watch is told of what was done, the window open or not.
        self.watch_delegates_read(account, ask, &answer);
        let Some(v) = self.delegates.as_mut().filter(|v| v.ask == ask && v.account == account) else { return };
        let after_write = std::mem::take(&mut v.writing);
        v.loading = false;
        v.revision = v.revision.wrapping_add(1);
        let DelegatesAnswer { read, wrote, refused, still, unchecked, error } = answer;
        let changed = after_write && !wrote && error.as_deref() == Some(DELEGATES_CHANGED);
        let asked = v.asked.take();
        v.again = None;
        v.meanwhile.clear();
        v.gaps = None;
        match (&asked, v.read.as_ref(), read.as_ref()) {
            // Someone changed them meanwhile: the same changes on what's there now.
            (Some(asked), Some(before), Some(now)) if changed => {
                v.again = Some(asked.rebased(before, now));
                v.meanwhile = delegate_changes(before, now);
            }
            (Some(asked), Some(before), Some(got)) if after_write => {
                let mut gaps = delegate_gaps(asked, before, got);
                // What was refused is said as such, once.
                let said = |who: &Delegate| refused.iter().any(|r| r.who.as_ref().is_some_and(|w| w.key() == who.key()));
                gaps.retain(|g| gap_of(g).is_none_or(|who| !said(who)));
                gaps.extend(still.into_iter().map(|s| DelegateGap::Still { who: s.who, folder: s.folder, level: s.level }));
                if unchecked {
                    gaps.push(DelegateGap::Unchecked);
                }
                v.gaps = Some(gaps);
            }
            (Some(asked), Some(before), None) if after_write => v.unknown = Some(Box::new((asked.clone(), before.clone()))),
            // Read again after an answer without the list: what of it was done.
            (_, _, Some(got)) => {
                if let Some(lost) = v.unknown.take() {
                    let (asked, before) = *lost;
                    let mut gaps = delegate_gaps(&asked, &before, got);
                    // Whether someone taken off has rights left in a folder is only read as they're
                    // taken off.
                    if before.people.iter().any(|d| d.nameable() && asked.get(&d.key()).is_none()) {
                        gaps.push(DelegateGap::Unchecked);
                    }
                    v.gaps = Some(gaps);
                }
            }
            _ => {}
        }
        if after_write && !changed {
            v.asked = asked;
        }
        v.refused = refused;
        v.error = error;
        v.read = read;
        if !v.put_away {
            return;
        }
        let all_done = v.error.is_none() && v.refused.is_empty() && v.gaps.as_ref().is_none_or(Vec::is_empty);
        self.delegates = None;
        // (An account taken off since has nobody to say it for.)
        let name = self.account(account).map(|a| a.shown_name().to_string());
        if let Some(name) = name.filter(|_| !all_done) {
            self.notice_with(
                "The delegates of {account} weren't changed as asked, or not all of them: open them to see what the server has.",
                &[("account", &name)],
                true,
            );
        }
    }
}

/// Whom a gap is about, when what the server did of them was asked.
fn gap_of(g: &DelegateGap) -> Option<&Delegate> {
    match g {
        DelegateGap::Level { who, .. }
        | DelegateGap::Copies { who, .. }
        | DelegateGap::Private { who, .. }
        | DelegateGap::Missing { who }
        | DelegateGap::Kept { who } => Some(who),
        DelegateGap::Extra { .. } | DelegateGap::Delivery { .. } | DelegateGap::Still { .. } | DelegateGap::Unchecked => None,
    }
}
