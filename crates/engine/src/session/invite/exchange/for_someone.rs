// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A meeting's message received for someone else, whose delegate the user is (`docs/delegates.md`):
//! said on its card with their whole address, and answered in their name, on the meeting in
//! *their* calendar, by a command of its own (`invite.respondFor`) that names them.
//!
//! Whom a message came for is asked of its Exchange server, as it arrives and as it's opened, and
//! kept (it never changes); how the meeting is in their calendar is asked each time it's opened,
//! and once more by the network layer just before an answer goes. Nothing of it is read in the
//! message, which anyone can write.
//!
//! **The user's own ways are closed to such a message**: answering, proposing a new time,
//! forwarding, taking an answer or a cancellation into the calendar would each act on the user's
//! calendar, or in their name. The same meeting can be the user's too, by an invitation of its
//! own: each keeps to its message ([`Session::others_message`], for the tidying up). While the
//! server hasn't said whom a message came for, it isn't answered; when it can't be asked (no
//! network), only a meeting already in the user's own calendar is, and its card says the answer
//! is the user's own. What the user wrote themself (in Sent Items, Drafts, the Outbox) was
//! received by nobody, and isn't asked about.
//!
//! On Microsoft 365, Graph says that a request came to a delegate, not for whom, and answers in
//! the signed-in user's calendar only: said, and left to Outlook. It says nothing of a request in
//! a shared mailbox, answered there as it was before.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

use quatrelle_model::job::{AnswerFor, AnsweredFor, MAX_ASKED_FOR, NOT_AS_SHOWN, Principal, ReceivedFor, TheirMeeting, Whose};

use super::*;

/// Numbers what's asked, so an answer to an earlier look is told from the last one's.
static ASKED: AtomicU64 = AtomicU64::new(1);

/// Whom an account's messages came for, as its server said, oldest first.
const RECEIVED_DOC: &str = "received-for.json";
/// Messages whose server's word is kept, an account; and the most a file is read with.
const MAX_KEPT: usize = 1000;
const MAX_KEPT_BYTES: u64 = 1 << 20;
/// Meetings looked at in someone's calendar, as they were, kept while their messages may be on
/// view; and messages that couldn't be asked about.
const MAX_SEEN: usize = 50;
/// Answers whose results are waited for, at most: one is a click of the user's.
const MAX_ANSWERING: usize = 200;
/// An answer whose result doesn't come is waited for that long (seconds) before another may go.
const ANSWERED_WITHIN: i64 = 300;
/// A question the server hasn't answered in that long (seconds: a connection busy with a big
/// mailbox, say) isn't waited for: it couldn't be asked, and is asked again.
const TOLD_WITHIN: i64 = 60;
/// Why, then.
const NOT_TOLD: &str = "the server didn't answer in time";
/// Why nothing is known of a meeting in someone's calendar that nobody looked at.
const NOT_LOOKED: &str = "it hasn't been looked at yet";

/// Whom a meeting's message came for, as its card and the commands take it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Received {
    /// The user's own, or in an account whose server says nothing of it.
    Own,
    /// Being asked of its server.
    Asking,
    /// Its server couldn't be asked, for this reason; or nobody asked it yet (no reason).
    /// `own`: the meeting is in the user's own calendar, theirs to answer there.
    Unknown { why: String, own: bool },
    /// For someone else, whom the server doesn't name, and not to be answered from here (`graph`:
    /// it's Microsoft 365).
    NotHere { graph: bool },
    /// For someone else.
    For(Box<ForSomeone>),
}

/// A meeting's message received for someone else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForSomeone {
    pub who: Principal,
    /// The meeting as their calendar has it; `None` while it's looked at.
    pub meeting: Option<TheirMeeting>,
    /// An answer in their name is on its way.
    pub answering: bool,
}

impl Received {
    /// Whether the message is the user's own to act on.
    pub fn own(&self) -> bool {
        matches!(self, Received::Own | Received::Unknown { own: true, .. })
    }
}

/// An answer on its way in someone else's name.
#[derive(Clone, Debug)]
struct Answering {
    ask: u64,
    key: MessageKey,
    who: Principal,
    uid: String,
    answer: String,
    at: i64,
}

/// A question on its way about a message: its number, when it went, and whether the meeting is
/// looked for in the calendar of the person it came for.
#[derive(Clone, Copy, Debug)]
struct Question {
    ask: u64,
    at: i64,
    look: bool,
}

/// What's known of the messages received for someone else.
#[derive(Debug, Default)]
pub(crate) struct ForOthers {
    /// Whom each message came for, account by account, as kept ([`RECEIVED_DOC`]).
    kept: BTreeMap<String, Vec<(String, Whose)>>,
    /// Asked, and not answered yet.
    asked: BTreeMap<MessageKey, Question>,
    /// Those that couldn't be asked about, and why.
    failed: Vec<(MessageKey, String)>,
    /// How the meeting was in their calendar when last looked at.
    seen: Vec<(MessageKey, TheirMeeting)>,
    /// Answers on their way, one at a time for a meeting and a person.
    answering: Vec<Answering>,
    /// Requests to a meeting the user answered, put away once the server says they're theirs; and
    /// since when.
    put_away: Vec<(MessageKey, i64)>,
}

impl ForOthers {
    fn kept_of(&self, key: &MessageKey) -> Option<&Whose> {
        let id = key.to_id();
        self.kept.get(&key.account)?.iter().rev().find(|(k, _)| *k == id).map(|(_, w)| w)
    }

    fn note_seen(&mut self, key: &MessageKey, meeting: Option<TheirMeeting>) {
        self.seen.retain(|(k, _)| k != key);
        if let Some(m) = meeting {
            self.seen.push((key.clone(), m));
        }
        let over = self.seen.len().saturating_sub(MAX_SEEN);
        self.seen.drain(..over);
    }
}

impl Session {
    /// Whether `account`'s server says whom its messages were received for.
    fn says_whose(&self, account: &str) -> bool {
        self.exchange_places_invites(account)
    }

    fn on_graph(&self, account: &str) -> bool {
        self.account(account).is_some_and(|a| a.config.graph.is_some())
    }

    /// The other mailbox message `key` is in (a shared one's address), when it isn't in the
    /// account's own.
    fn others_mailbox(&self, key: &MessageKey) -> Option<String> {
        self.folder(&key.account, &key.folder).filter(|f| !f.archive).and_then(|f| f.mailbox.clone()).filter(|m| addr::is_valid_email(m))
    }

    /// Whether message `key` was written by the owner of the mailbox it's in: from an address of
    /// theirs (`from`, its sender when it's known), in its Sent Items, its Drafts or the Outbox.
    /// Nobody received it.
    fn written_here(&self, key: &MessageKey, from: Option<&str>) -> bool {
        let sent = |r: FolderRole| matches!(r, FolderRole::Sent | FolderRole::Drafts | FolderRole::Outbox);
        if key.folder != OUTBOX && !self.folder(&key.account, &key.folder).is_some_and(|f| sent(f.role) || sent(f.mailbox_role)) {
            return false;
        }
        let from = from.map(str::to_string).or_else(|| self.message_invitation(key).map(|(_, sender)| sender));
        let owners = self.addresses_in(&key.account).into_iter().chain(self.others_mailbox(key));
        from.is_some_and(|from| owners.into_iter().any(|o| same_address(&o, &from)))
    }

    /// Whether meeting `event`, in message `key`, is the one of the owner of a shared mailbox of
    /// Exchange's it's in, or of whom it was `received` for: theirs to change, nobody's to answer.
    pub(in crate::session::invite) fn organized_by_them(&self, key: &MessageKey, event: &CalEvent, received: &Received) -> bool {
        let organizer = event.organizer.as_ref().map(|o| without_mailto(&o.email));
        let is = |address: &str| organizer.is_some_and(|o| same_address(o, address));
        match received {
            Received::For(f) => is(&f.who.address),
            Received::Own => !self.on_graph(&key.account) && self.others_mailbox(key).is_some_and(|m| is(&m)),
            _ => false,
        }
    }

    /// What's kept of an account's messages, read once.
    pub(in crate::session::invite) fn received_kept(&mut self, account: &str) {
        if self.for_others.kept.contains_key(account) {
            return;
        }
        let read = self.store.as_ref().map(|s| s.load_account_doc_within::<Vec<(String, Whose)>>(account, RECEIVED_DOC, MAX_KEPT_BYTES));
        let kept = match read {
            Some(Err(e)) => {
                log::warn!("{account}: whom messages were received for can't be read, asked again: {e}");
                Vec::new()
            }
            Some(Ok(kept)) => kept,
            None => Vec::new(),
        };
        self.for_others.kept.insert(account.to_string(), kept);
    }

    /// Whom message `key`, a meeting's (`uid`), came for.
    pub(in crate::session::invite) fn received(&self, key: &MessageKey, uid: &str) -> Received {
        if !self.says_whose(&key.account) || self.written_here(key, None) {
            return Received::Own;
        }
        let graph = self.on_graph(&key.account);
        let (theirs, kept) = (self.others_mailbox(key), self.for_others.kept_of(key));
        if graph {
            // Graph answers in the signed-in user's calendar alone, and says nothing of a shared
            // mailbox's requests.
            return match (theirs, kept) {
                (None, Some(Whose::Unnamed)) => Received::NotHere { graph },
                _ => Received::Own,
            };
        }
        let for_them = |who: Principal| {
            let meeting = self.for_others.seen.iter().find(|(k, _)| k == key).map(|(_, m)| m.clone());
            let failed = self.for_others.failed.iter().find(|(k, _)| k == key).map(|(_, why)| TheirMeeting::Unread(why.clone()));
            let late = self.for_others.asked.contains_key(key).then(|| TheirMeeting::Unread(NOT_TOLD.into()));
            let answering = self.answering(&key.account, uid, &who);
            let unseen = || TheirMeeting::Unread(NOT_LOOKED.into());
            let meeting = if self.being_asked(key) { None } else { Some(late.or(meeting).or(failed).unwrap_or_else(unseen)) };
            Received::For(Box::new(ForSomeone { who, meeting, answering }))
        };
        match (kept, theirs) {
            (Some(Whose::For(p)), _) => for_them(p.clone()),
            (Some(Whose::Unnamed), _) => Received::NotHere { graph },
            // In someone else's mailbox, what isn't said to be another's is its owner's.
            (_, Some(address)) => for_them(Principal { address, name: String::new() }),
            (Some(Whose::Own), None) => Received::Own,
            (None, None) if self.being_asked(key) => Received::Asking,
            (None, None) => {
                let failed = self.for_others.failed.iter().find(|(k, _)| k == key).map(|(_, why)| why.as_str());
                let late = self.for_others.asked.contains_key(key).then_some(NOT_TOLD);
                match late.or(failed) {
                    Some(why) => Received::Unknown { why: why.to_string(), own: self.in_own_calendar(&key.account, uid) },
                    None => Received::Unknown { why: String::new(), own: false },
                }
            }
        }
    }

    /// Whether the server's copy of meeting `uid` is in one of `account`'s own calendars.
    fn in_own_calendar(&self, account: &str, uid: &str) -> bool {
        self.pim
            .get(account)
            .is_some_and(|p| p.events.iter().any(|e| !e.href.is_empty() && same_meeting(&e.event.uid, uid) && owned(&p.calendars, &e.calendar)))
    }

    /// Whether the server is being asked about message `key`, and may still answer.
    fn being_asked(&self, key: &MessageKey) -> bool {
        self.for_others.asked.get(key).is_some_and(|q| self.clock.now.saturating_sub(q.at) < TOLD_WITHIN)
    }

    /// Whether an answer to meeting `uid` in someone's name is on its way, its result not waited
    /// for too long yet.
    fn answering(&self, account: &str, uid: &str, who: &Principal) -> bool {
        self.for_others.answering.iter().any(|a| {
            let waited = self.clock.now.saturating_sub(a.at) < ANSWERED_WITHIN;
            waited && a.key.account == account && same_meeting(&a.uid, uid) && a.who.is(&who.address)
        })
    }

    /// Why the user's own answer, or anything else of theirs, isn't given from the meeting's
    /// message `key`: it was received for someone else, or nobody knows yet for whom.
    pub(in crate::session::invite) fn others_refusal(&self, key: &MessageKey, uid: &str) -> Option<CmdError> {
        let why = match self.received(key, uid) {
            r if r.own() => return None,
            Received::For(f) => {
                format!("this was received for someone else, and only an answer in their name is given from it: {}", f.who.said())
            }
            Received::NotHere { .. } => "this was received for someone else, whose delegate you are: answer it in Outlook".into(),
            Received::Unknown { why, .. } if why.is_empty() => "whom this was received for isn't known yet: look at it again".into(),
            Received::Unknown { why, .. } => format!("whom this was received for couldn't be asked of the server: {why}"),
            _ => "the server is being asked whom this was received for: try again in a moment".into(),
        };
        Some(CmdError::Disabled(why))
    }

    /// Whether message `key` stays when a meeting received for `whose` (`None`: the user themself)
    /// is dealt with: received for someone else, it's theirs to answer still. On Exchange, one
    /// nobody was told of stays too, rather than put away an unanswered request of someone else's.
    pub(in crate::session::invite) fn others_message(&self, key: &MessageKey, whose: Option<&Principal>) -> bool {
        match (self.for_others.kept_of(key), whose) {
            (Some(Whose::For(p)), Some(w)) => !p.is(&w.address),
            (Some(Whose::For(_) | Whose::Unnamed), None) => true,
            // In someone's name, only what's surely theirs goes.
            (_, Some(_)) => true,
            (Some(Whose::Own), None) => false,
            (None, None) => self.says_whose(&key.account) && !self.on_graph(&key.account),
        }
    }

    /// Whether message `key` waits to be told of: received for the user, or for someone else.
    pub(in crate::session::invite) fn nobody_was_told_of(&self, key: &MessageKey) -> bool {
        self.for_others.kept_of(key).is_none() && self.others_message(key, None)
    }

    /// The user answered a meeting as their own, and these requests to it, `keys`, may be theirs or
    /// someone else's: their server is asked, for them all, and theirs are put away when it has
    /// said so ([`Session::received_for_told`]).
    pub(in crate::session::invite) fn put_away_if_own(&mut self, account: &str, mut keys: Vec<MessageKey>) {
        keys.truncate(MAX_ASKED_FOR);
        let now = self.clock.now;
        self.for_others.put_away.retain(|(k, at)| now.saturating_sub(*at) < TOLD_WITHIN && !keys.contains(k));
        self.for_others.put_away.extend(keys.iter().map(|k| (k.clone(), now)));
        keys.retain(|k| !self.being_asked(k));
        if !keys.is_empty() {
            self.ask_whose(account, keys, None);
        }
    }

    /// New meeting messages came in: their server is asked whom they were received for.
    pub(in crate::session::invite) fn ask_whose_arrived(&mut self, account: &str, arrived: &[Summary]) {
        self.received_kept(account);
        let meeting = |m: &&Summary| {
            matches!(
                m.kind,
                MessageKind::MeetingRequest
                    | MessageKind::MeetingCanceled
                    | MessageKind::MeetingAccepted
                    | MessageKind::MeetingTentative
                    | MessageKind::MeetingDeclined
            )
        };
        let unknown = |m: &&Summary| self.for_others.kept_of(&m.key).is_none() && !self.being_asked(&m.key);
        let keys: Vec<MessageKey> = arrived.iter().filter(meeting).filter(unknown).map(|m| m.key.clone()).take(MAX_ASKED_FOR).collect();
        if !keys.is_empty() {
            self.ask_whose(account, keys, None);
        }
    }

    fn ask_whose(&mut self, account: &str, keys: Vec<MessageKey>, look: Option<Box<CalEvent>>) {
        let ask = ASKED.fetch_add(1, Ordering::Relaxed);
        let messages: Vec<(MessageKey, Option<String>)> = keys.into_iter().map(|k| (k.clone(), self.others_mailbox(&k))).collect();
        for (key, _) in &messages {
            self.for_others.asked.insert(key.clone(), Question { ask, at: self.clock.now, look: look.is_some() });
            self.for_others.failed.retain(|(k, _)| k != key);
        }
        self.jobs.push(quatrelle_model::Job::ReceivedFor { account: account.to_string(), ask, messages, look });
        self.pim_revision = self.pim_revision.wrapping_add(1);
    }

    /// Message `key` is shown, from its source `raw`: when it's a meeting's on Exchange, its server
    /// is asked whom it came for, unless it's known to be the user's own, and how the meeting is
    /// now in their calendar when it's someone else's.
    pub(in crate::session) fn look_whose(&mut self, key: &MessageKey, raw: &[u8], parsed: Option<&mime::Parsed>) {
        if !self.says_whose(&key.account) {
            return;
        }
        let Some((index, from)) = parsed.and_then(calendar_part) else { return };
        // As the card finds it ([`Session::message_invitation`]).
        let Some((cal, from)) = self.calendar_at(raw, index, from).or_else(|| self.calendar_in(raw)) else { return };
        if cal.method.is_none() || cal.method.as_deref() == Some("PUBLISH") || self.written_here(key, Some(&from)) {
            return;
        }
        self.received_kept(&key.account);
        let known = self.for_others.kept_of(key);
        let theirs = self.others_mailbox(key).is_some();
        let graph = self.on_graph(&key.account);
        if (graph && (theirs || known.is_some())) || (!theirs && known == Some(&Whose::Own)) || self.being_asked(key) {
            return;
        }
        let request = cal.method.as_deref() == Some("REQUEST");
        let look = answers::answered_part(&cal).filter(|_| request && !graph).cloned().map(Box::new);
        // Known to be someone's: how the meeting is there matters for a request alone.
        if look.is_none() && known.is_some() {
            return;
        }
        self.ask_whose(&key.account.clone(), vec![key.clone()], look);
    }

    /// Look again at the meeting in their calendar, from its message on view.
    pub(crate) fn look_again(&mut self) -> CmdResult {
        let key = self.reading.as_ref().map(|r| r.key.clone()).ok_or_else(|| CmdError::Disabled("open the invitation first".into()))?;
        self.look_shown(&key);
        Ok(serde_json::json!({"asked": self.being_asked(&key)}))
    }

    /// [`Session::look_whose`], of a message on view, in the reading pane or a window.
    fn look_shown(&mut self, key: &MessageKey) {
        let shown = self.reading.iter().chain(&self.windows).find(|r| &r.key == key).map(|r| r.parsed.clone());
        if let (Some(parsed), Some(raw)) = (shown, self.readable_raw(key)) {
            self.look_whose(key, &raw, parsed.as_deref());
        }
    }

    /// The server said whom messages were received for.
    pub(in crate::session) fn received_for_told(&mut self, account: &str, ask: u64, told: Vec<(MessageKey, Result<ReceivedFor, String>)>) {
        self.received_kept(account);
        let mut changed = false;
        let (mut unseen, mut answered) = (Vec::new(), Vec::new());
        for (key, said) in told.into_iter().take(MAX_ASKED_FOR) {
            let Some(q) = self.for_others.asked.get(&key).copied().filter(|q| q.ask == ask && key.account == account) else { continue };
            self.for_others.asked.remove(&key);
            answered.push(key.clone());
            match said {
                Ok(r) => {
                    // Asked about as it arrived, and opened since: its meeting is still to look at.
                    if !q.look && matches!(r.whose, Whose::For(_)) && r.meeting.is_none() {
                        unseen.push(key.clone());
                    }
                    changed |= self.note_received(&key, r);
                }
                Err(why) => {
                    self.for_others.note_seen(&key, None);
                    self.for_others.failed.push((key, why));
                    let over = self.for_others.failed.len().saturating_sub(MAX_ASKED_FOR);
                    self.for_others.failed.drain(..over);
                }
            }
        }
        if changed {
            self.write_received(account);
        }
        self.pim_revision = self.pim_revision.wrapping_add(1);
        for key in &unseen {
            self.look_shown(key);
        }
        self.put_away_own(account, &answered);
    }

    /// Of the requests waiting for it ([`Session::put_away_if_own`]), those the server `answered`
    /// about that are the user's go to Deleted Items. Told of too late, they stay.
    fn put_away_own(&mut self, account: &str, answered: &[MessageKey]) {
        let now = self.clock.now;
        let waiting = std::mem::take(&mut self.for_others.put_away);
        let (told, rest): (Vec<_>, Vec<_>) = waiting.into_iter().partition(|(k, _)| answered.contains(k));
        self.for_others.put_away = rest;
        if !self.prefs.tidy_answered_invites {
            return;
        }
        let own: Vec<MessageKey> = told
            .into_iter()
            .filter(|(k, at)| now.saturating_sub(*at) < TOLD_WITHIN && self.for_others.kept_of(k) == Some(&Whose::Own))
            .map(|(k, _)| k)
            .collect();
        let going: Vec<Arc<Summary>> = own.iter().filter_map(|k| self.summary_of(k)).collect();
        self.put_away(account, &going);
    }

    /// What the server said of message `key`; whether what's kept of it changed.
    fn note_received(&mut self, key: &MessageKey, r: ReceivedFor) -> bool {
        self.for_others.note_seen(key, r.meeting);
        self.for_others.failed.retain(|(k, _)| k != key);
        if self.for_others.kept_of(key) == Some(&r.whose) {
            return false;
        }
        let id = key.to_id();
        let kept = self.for_others.kept.entry(key.account.clone()).or_default();
        kept.retain(|(k, _)| *k != id);
        kept.push((id, r.whose));
        let over = kept.len().saturating_sub(MAX_KEPT);
        kept.drain(..over);
        true
    }

    fn write_received(&self, account: &str) {
        let (Some(store), Some(kept)) = (&self.store, self.for_others.kept.get(account)) else { return };
        if let Err(e) = store.save_account_doc(account, RECEIVED_DOC, kept) {
            log::warn!("{account}: whom messages were received for isn't kept, and will be asked again: {e}");
        }
    }

    /// An account gone: nothing of its messages stays here.
    pub(in crate::session) fn received_account_gone(&mut self, account: &str) {
        let o = &mut self.for_others;
        o.kept.remove(account);
        o.asked.retain(|k, _| k.account != account);
        o.failed.retain(|(k, _)| k.account != account);
        o.seen.retain(|(k, _)| k.account != account);
        o.answering.retain(|a| a.key.account != account);
        o.put_away.retain(|(k, _)| k.account != account);
    }

    /// Answer the request in the open message in the name of the person it was received for: the
    /// one `address` names, as the user was shown them. Every refusal comes before anything is
    /// asked of the server; what came of it comes in after ([`Session::answered_for`]).
    pub(crate) fn respond_for(&mut self, address: &str, answer: &str, how: &Telling) -> CmdResult {
        let stat = partstat(answer).ok_or_else(|| CmdError::Params(format!("`{answer}`: answer accepted, tentative or declined")))?;
        let key = self.reading.as_ref().map(|r| r.key.clone()).ok_or_else(|| CmdError::Disabled("open the invitation first".into()))?;
        let (cal, _) = self.message_invitation(&key).ok_or_else(|| CmdError::Disabled("this message has no invitation".into()))?;
        if cal.method.as_deref() != Some("REQUEST") {
            return Err(CmdError::Disabled("this message isn't an invitation".into()));
        }
        let event = answers::answered_part(&cal).cloned().ok_or_else(|| CmdError::Disabled("this message has no invitation".into()))?;
        // Several occurrences without their series are as many answers: Outlook gives them.
        if event.recurrence_id.is_some() && cal.events.len() > 1 {
            return Err(CmdError::Disabled("this request names several occurrences of a series: answer it in Outlook".into()));
        }
        let f = match self.received(&key, &event.uid) {
            Received::For(f) => f,
            r if r.own() => return Err(CmdError::Params("this was received for you: answer it as your own".into())),
            _ => return Err(self.others_refusal(&key, &event.uid).unwrap_or_else(|| CmdError::Disabled(NOT_AS_SHOWN.into()))),
        };
        if !f.who.is(address) {
            return Err(CmdError::Params(format!("this was received for someone other than the address given: {}", f.who.said())));
        }
        if f.answering {
            return Err(CmdError::Disabled("wait for the server's answer".into()));
        }
        let Some(TheirMeeting::There { answer: seen, .. }) = &f.meeting else {
            return Err(CmdError::Disabled(match &f.meeting {
                None => "their calendar is being looked at: try again in a moment".into(),
                Some(TheirMeeting::Unread(why)) => format!("their calendar couldn't be looked at: {why}"),
                Some(_) => "this meeting can't be answered in their calendar".to_string(),
            }));
        };
        if self.prefs.work_offline {
            return Err(CmdError::Disabled("connect first: the answer is given in their calendar, on the server".into()));
        }
        let ask = ASKED.fetch_add(1, Ordering::Relaxed);
        let with = AnswerFor {
            address: f.who.address.clone(),
            answer: stat.to_string(),
            note: how.note.clone(),
            quiet: how.quiet,
            seen: seen.clone(),
            event: Box::new(event.clone()),
        };
        let mailbox = self.others_mailbox(&key);
        let (now, uid) = (self.clock.now, event.uid);
        // (One waited for too long stays: its result is said whenever it comes.)
        let over = self.for_others.answering.len().saturating_sub(MAX_ANSWERING);
        self.for_others.answering.drain(..over);
        self.for_others.answering.push(Answering { ask, key: key.clone(), who: f.who.clone(), uid, answer: stat.to_string(), at: now });
        self.jobs.push(quatrelle_model::Job::AnswerFor { account: key.account.clone(), ask, key, mailbox, answer: Box::new(with) });
        self.pim_revision = self.pim_revision.wrapping_add(1);
        Ok(serde_json::json!({"for": f.who.address, "answer": stat, "sent": !how.quiet, "answering": true}))
    }

    /// What came of an answer given in someone else's name: said, whatever is on view by now.
    /// Given, the request it was given from goes the way of an answered one, with the meeting's
    /// earlier requests received for them; one in their own mailbox is theirs to put away.
    pub(in crate::session) fn answered_for(&mut self, account: &str, ask: u64, key: &MessageKey, outcome: AnsweredFor, now: Option<ReceivedFor>) {
        let Some(at) = self.for_others.answering.iter().position(|a| a.ask == ask && a.key == *key && a.key.account == account) else { return };
        let a = self.for_others.answering.remove(at);
        self.received_kept(account);
        if let Some(now) = now
            && self.note_received(key, now)
        {
            self.write_received(account);
        }
        self.pim_revision = self.pim_revision.wrapping_add(1);
        let who = a.who.said();
        let said: &[(&'static str, &str)] = &[("who", &who)];
        match (&outcome, a.answer.as_str()) {
            (AnsweredFor::Given { kept: true }, "ACCEPTED") => self.notice_with("Accepted in the name of {who}", said, false),
            (AnsweredFor::Given { kept: true }, "TENTATIVE") => self.notice_with("Tentatively accepted in the name of {who}", said, false),
            (AnsweredFor::Given { kept: true }, _) => self.notice_with("Declined in the name of {who}", said, false),
            (AnsweredFor::Given { kept: false }, _) => {
                self.notice_with("The server took the answer, but the calendar of {who} doesn't show it: look at it there.", said, true);
            }
            (AnsweredFor::Already, _) => self.notice_with("The calendar of {who} has that answer already: nothing was sent.", said, false),
            (AnsweredFor::Changed, _) => self.notice_with(
                "Not answered in the name of {who}: this changed meanwhile, and nothing was sent. Look at it again, then answer.",
                said,
                true,
            ),
            (AnsweredFor::Refused(why), _) => {
                self.notice_with("Not answered in the name of {who}, and nothing was sent: {error}", &[("who", &who), ("error", why)], true);
            }
            (AnsweredFor::Untold(why), _) => self.notice_with(
                "The calendar of {who} changed, but the server refused the rest: the organizer may not have been told. {error}",
                &[("who", &who), ("error", why)],
                true,
            ),
            (AnsweredFor::Unsure(why), _) => self.notice_with(
                "The server didn't say whether it took the answer in the name of {who} ({error}): look at their calendar before answering again.",
                &[("who", &who), ("error", why)],
                true,
            ),
        }
        if matches!(outcome, AnsweredFor::Given { .. } | AnsweredFor::Untold(_)) {
            // Their calendar, when it's open here: read again.
            self.ask_pim_sync(account);
        }
        // Put away once their calendar has the answer: until then, the request is still to look at.
        if !matches!(outcome, AnsweredFor::Given { kept: true } | AnsweredFor::Already) || self.others_mailbox(key).is_some() {
            return;
        }
        let answered = self.calendar_kept(key).map(|c| c.events).unwrap_or_default();
        let only = tidy::occurrences_only(&answered);
        self.close_window(key);
        self.tidy_meeting_mail_of(account, &a.uid, &["REQUEST"], only.as_deref(), &answered, Some(key), Some(&a.who), None);
    }

    /// Its server says that all it's being asked about came for the user.
    #[cfg(test)]
    pub(crate) fn settle_whose(&mut self) {
        self.jobs.retain(|j| !matches!(j, quatrelle_model::Job::ReceivedFor { .. }));
        for key in std::mem::take(&mut self.for_others.asked).into_keys() {
            self.came_for_the_user(&key);
        }
    }

    /// Message `key` is known to have been received for the user.
    #[cfg(test)]
    pub(crate) fn came_for_the_user(&mut self, key: &MessageKey) {
        self.received_kept(&key.account);
        self.note_received(key, ReceivedFor { whose: Whose::Own, meeting: None });
        self.pim_revision = self.pim_revision.wrapping_add(1);
    }

    /// The calendar in a message kept here, on view or not.
    fn calendar_kept(&self, key: &MessageKey) -> Option<ICalendar> {
        self.message_invitation(key).map(|(cal, _)| cal)
    }
}
