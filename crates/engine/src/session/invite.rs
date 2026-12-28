// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Meeting invitations by mail (iTIP, RFC 5546, over iMIP, RFC 6047): answering one, taking
//! in the answers and cancellations organizers and guests send, and inviting people to the
//! user's own events. Invitations travel as `text/calendar` parts with a `METHOD`.
//!
//! Mail can come from anyone, so a change or cancellation counts only from the event's
//! organizer, an answer only from the guest it speaks for, and an invitation older than the copy
//! in the calendar (a lower `SEQUENCE`, or the same one stamped earlier) changes nothing. One that
//! names occurrences (`RECURRENCE-ID`) without the series changes those occurrences only.

use quatrelle_model::ical::{self, Attendee, CalEvent, ICalendar};
use quatrelle_model::pim::{LOCAL, Pim, Proposed, StoredEvent, owned, same_meeting};

use super::*;
use placing::{delete_items, drop_occurrence, drop_occurrences, put_occurrence, put_parts};

mod answers;
mod applying;
mod arrival;
mod card;
mod counter;
mod exchange;
mod finding;
pub(crate) use finding::Mine;
mod forward;
mod notices;
mod occurrences;
mod placing;
mod proposals;
mod settling;
mod telling;
mod tidy;
mod words;

pub(crate) use arrival::ArrivalBounds;
pub use card::{Invite, InviteProblem, Proposal};
pub use counter::proposals_allowed;
pub(crate) use exchange::ForOthers;
pub use exchange::{ForSomeone, Received};
pub use forward::MAX_FORWARD;
pub(crate) use forward::forward_list;
pub use forward::forwarding_allowed;
pub(crate) use telling::Telling;

pub use words::{MONTH_NAMES, MailWords, PRINT_WORDS, PrintWords};

/// The most occurrences one message can take out of a series.
const MAX_EXDATES: usize = 1000;
/// The most occurrences (without their series) one answer to an invitation goes to.
const MAX_OCCURRENCES_ANSWERED: usize = 50;
/// The most parts of one meeting (its series, and its occurrences changed on their own) a message
/// is taken with: a series with as many occurrences changed as one message can take out of it.
/// Past it, nothing of the message goes into the calendar, as it arrives or by hand.
const MAX_PARTS: usize = 1 + MAX_EXDATES;
/// The largest calendar read from a message. Big invitations (a long agenda written twice, as
/// text and as HTML, in each of a series' parts) come to a few hundred kilobytes; this leaves
/// room for ten times that and keeps a stranger's file from being read through on every look.
const MAX_CALENDAR: usize = 4 << 20;

/// The answers a guest can give.
pub fn partstat(answer: &str) -> Option<&'static str> {
    match answer.trim().to_ascii_lowercase().as_str() {
        "accepted" | "accept" => Some("ACCEPTED"),
        "tentative" => Some("TENTATIVE"),
        "declined" | "decline" => Some("DECLINED"),
        _ => None,
    }
}

/// Two addresses are the same person's (`mailto:` and case aside).
fn same_address(one: &str, other: &str) -> bool {
    let one = without_mailto(one);
    if one.is_empty() {
        return false;
    }
    one.eq_ignore_ascii_case(without_mailto(other))
}

/// An attendee or organizer value as a plain address: trimmed, any `mailto:` (in any case) taken
/// off the front.
pub(super) fn without_mailto(value: &str) -> &str {
    const SCHEME: &str = "mailto:";
    let value = value.trim();
    let has_scheme = value.get(..SCHEME.len()).is_some_and(|start| start.eq_ignore_ascii_case(SCHEME));
    if has_scheme { value.get(SCHEME.len()..).unwrap_or_default().trim() } else { value }
}

/// Whether the answer the server gave for `answered` (a meeting's UID, as the answer waited
/// under it) is the one of the appointment `uid`: an appointment of its own (Exchange's
/// `UID#start`, one occurrence the user alone was invited to) is answered alone, the series'
/// other occurrences kept that way left as they are; an invitation's UID covers every copy of
/// the meeting.
fn answer_for(uid: &str, answered: &str) -> bool {
    if answered.contains('#') { uid == answered } else { same_meeting(uid, answered) }
}

/// Where a message's part of a meeting is: the occurrence it names, else its start.
fn named_start(e: &CalEvent) -> i64 {
    e.recurrence_id.unwrap_or(e.start)
}

/// The message's version is older than the stored one.
fn older(msg: &CalEvent, stored: &CalEvent) -> bool {
    msg.sequence < stored.sequence || (msg.sequence == stored.sequence && msg.dtstamp > 0 && stored.dtstamp > 0 && msg.dtstamp < stored.dtstamp)
}

impl Session {
    /// The user's addresses (lower case).
    pub(crate) fn my_addresses(&self) -> Vec<String> {
        self.accounts
            .iter()
            .flat_map(|a| [a.config.email.trim().to_ascii_lowercase(), a.config.username.trim().to_ascii_lowercase()])
            .filter(|e| e.contains('@'))
            .collect()
    }

    /// The calendar in a message (its `text/calendar` part or `.ics` file), if it has one.
    pub fn message_calendar(&self, key: &MessageKey) -> Option<ICalendar> {
        self.message_invitation(key).map(|(cal, _)| cal)
    }

    /// The calendar in a message, and the address it's from. The open message is looked at as it
    /// was parsed to be shown: one with no calendar part is neither read nor parsed again. Asked
    /// on the window's first frame of every message, that read and parsed each of them a second
    /// time on the window's thread (149 ms for a 33 MB message upstream).
    fn message_invitation(&self, key: &MessageKey) -> Option<(ICalendar, String)> {
        let shown = self.reading.as_ref().filter(|r| &r.key == key && !r.text_first).and_then(|r| r.parsed.as_deref());
        match shown {
            Some(p) => {
                let (index, from) = calendar_part(p)?;
                let raw = self.readable_raw(key)?;
                // Shown with its protected header fields, a message's parts can be numbered
                // otherwise than in what's read here: then read as it is.
                self.calendar_at(&raw, index, from).or_else(|| self.calendar_in(&raw))
            }
            None => self.calendar_in(&self.readable_raw(key)?),
        }
    }

    /// The calendar in a message's source (its `text/calendar` part or `.ics` file), and the
    /// address the message is from.
    pub(super) fn calendar_in(&self, raw: &[u8]) -> Option<(ICalendar, String)> {
        let (index, from) = calendar_part(&mime::parse(raw)?)?;
        self.calendar_at(raw, index, from)
    }

    /// The calendar in part `index` of a message's source, from `from`.
    fn calendar_at(&self, raw: &[u8], index: usize, from: String) -> Option<(ICalendar, String)> {
        // Read in the charset the part names: its bytes are as they came.
        let text = mime::attachment_text(raw, index).filter(|t| t.len() <= MAX_CALENDAR)?;
        let cal = ical::parse_in(&text, self.clock.local_zone());
        (!cal.events.is_empty()).then_some((cal, from))
    }

    /// The account holding an event (the series or any occurrence of it), and its parts there.
    fn stored_parts(&self, uid: &str) -> Option<(&str, Vec<&StoredEvent>)> {
        self.pim_in_order(self.event_account.as_deref()).into_iter().find_map(|(a, p)| {
            let parts: Vec<&StoredEvent> = p.events.iter().filter(|e| e.event.uid == uid).collect();
            (!parts.is_empty()).then_some((a, parts))
        })
    }

    /// [`Session::stored_parts`], in `account`'s calendars alone when it's named (another of the
    /// user's accounts may have its own copy: the organizer's, issue #469).
    fn stored_parts_in(&self, account: Option<&str>, uid: &str) -> Option<(&str, Vec<&StoredEvent>)> {
        let Some(account) = account else { return self.stored_parts(uid) };
        let (a, p) = self.pim.get_key_value(account)?;
        let parts: Vec<&StoredEvent> = p.events.iter().filter(|e| e.event.uid == uid).collect();
        (!parts.is_empty()).then_some((a.as_str(), parts))
    }

    /// The UID a meeting a message names (`uid`, at `at`: its start, or the occurrence it names)
    /// is kept under here: `uid` itself, else an Exchange single appointment's `UID#start` — the
    /// one starting at `at` where several share the UID (a series sent as separate items), else
    /// the only one. An answer or a cancellation names the meeting by its UID alone, and found
    /// nothing kept so.
    pub(crate) fn kept_uid(&self, account: Option<&str>, uid: &str, at: i64) -> Option<String> {
        // Only the account the message came to: an Exchange `UID#start` kept in another of the
        // user's accounts must not name the meeting here.
        let pims: Vec<&quatrelle_model::pim::Pim> = match account {
            Some(a) => self.pim.get(a).into_iter().collect(),
            None => self.pim.values().collect(),
        };
        let all = || pims.iter().flat_map(|p| p.events.iter());
        if uid.is_empty() {
            return None;
        }
        if all().any(|e| e.event.uid == uid) {
            return Some(uid.to_string());
        }
        let mut singles: Vec<(&str, bool)> = all()
            .filter_map(|e| {
                let start = e.event.uid.strip_prefix(uid)?.strip_prefix('#')?.parse::<i64>().ok()?;
                Some((e.event.uid.as_str(), start == at || e.event.start == at))
            })
            .collect();
        singles.sort_unstable();
        singles.dedup();
        if let [(one, _)] = singles.as_slice() {
            return Some(one.to_string());
        }
        match singles.iter().filter(|(_, starts)| *starts).collect::<Vec<_>>().as_slice() {
            [(one, _)] => Some(one.to_string()),
            _ => None,
        }
    }

    /// One of the appointments of their own `account` keeps of meeting `uid` (`UID#start`), in the
    /// user's own calendars, if there is any.
    fn any_single(&self, account: &str, uid: &str) -> Option<String> {
        let p = self.pim.get(account)?;
        let single = |e: &&StoredEvent| {
            owned(&p.calendars, &e.calendar)
                && e.event.uid.strip_prefix(uid).and_then(|r| r.strip_prefix('#')).is_some_and(|r| r.parse::<i64>().is_ok())
        };
        p.events.iter().find(single).map(|e| e.event.uid.clone())
    }

    /// Why the calendar in a message (from `sender`) can't be taken in, if it can't.
    fn invite_problem(&self, cal: &ICalendar, sender: &str, account: &str) -> Option<InviteProblem> {
        let uid = cal.events.first().map(|e| e.uid.as_str())?;
        let msg: Vec<&CalEvent> = cal.events.iter().filter(|e| e.uid == uid).collect();
        match cal.method.as_deref() {
            Some("REPLY") => (!msg.iter().any(|e| e.attendees.iter().any(|a| same_address(&a.email, sender)))).then_some(InviteProblem::NotFromGuest),
            Some("REQUEST" | "CANCEL") => {
                // A new invitation can come from anyone; what's in the calendar changes only
                // from its organizer, and only for something newer.
                // Exchange's appointment kept by its start is found too (`kept_uid`); an
                // invitation moving one of several under its UID to where none starts names none
                // of them, and is checked against any, whose organizer is the same.
                let at = msg.iter().find(|e| e.recurrence_id.is_none()).or_else(|| msg.first()).map(|e| named_start(e))?;
                let request = cal.method.as_deref() == Some("REQUEST");
                let in_own =
                    |k: &String| self.stored_parts_in(Some(account), k).is_some_and(|(a, p)| p.iter().any(|e| self.calendar_is_mine(a, &e.calendar)));
                let named = self.kept_uid(Some(account), uid, at).filter(in_own);
                let which = named.is_some();
                let kept = named.or_else(|| if request { self.any_single(account, uid) } else { None })?;
                // Only what's in the user's own calendars: a calendar they subscribe to keeps
                // what its owner published.
                let (_, parts) = self.stored_parts_in(Some(account), &kept)?;
                let parts: Vec<&StoredEvent> = parts.into_iter().filter(|e| self.calendar_is_mine(account, &e.calendar)).collect();
                let master = parts.iter().find(|e| e.event.recurrence_id.is_none()).or_else(|| parts.first())?;
                let organizer = master.event.organizer.as_ref().map(|o| without_mailto(&o.email).to_ascii_lowercase()).unwrap_or_default();
                // The user's own meeting changes only from here: a message about it saying it
                // comes from them (anyone can write their address) is someone else's writing, as
                // is one from another of their accounts naming another organizer.
                let others = msg.iter().any(|m| !m.organizer.as_ref().is_some_and(|o| same_address(&o.email, &organizer)));
                if self.addresses_in(account).contains(&organizer) || (self.my_addresses().contains(&organizer) && others) {
                    return Some(InviteProblem::NotFromOrganizer);
                }
                // The very invitation put in the calendar as it arrived, unanswered: answered
                // from its message whoever sent it (`arrival`).
                let as_arrived = request && self.as_arrived(account, &msg, &parts);
                // So the invitation to the very meeting Exchange put there as it delivered it.
                let as_placed = request && self.as_placed(account, &msg, &parts);
                if !as_arrived && !as_placed && !same_address(&organizer, sender) {
                    return Some(InviteProblem::NotFromOrganizer);
                }
                // An appointment of its own stands for whatever of the meeting the message names.
                let single = kept != uid;
                let by_part = parts_by_occurrence(&parts);
                let stale = msg.iter().any(|m| {
                    if single { parts.iter().any(|s| older(m, &s.event)) } else { by_part.get(&m.recurrence_id).is_some_and(|s| older(m, &s.event)) }
                });
                (which && stale).then_some(InviteProblem::OutOfDate)
            }
            _ => None,
        }
    }

    /// The invitation in the open message.
    pub fn invite(&self) -> Option<Invite> {
        // Its files still coming: asked again once they're here.
        let r = self.reading.as_ref().filter(|r| !r.text_first)?;
        let (cal, sender) = self.message_invitation(&r.key)?;
        let method = cal.method.clone().unwrap_or_else(|| "PUBLISH".into());
        if !matches!(method.as_str(), "REQUEST" | "REPLY" | "CANCEL" | "COUNTER" | "DECLINECOUNTER") {
            return None;
        }
        let event = answers::answered_part(&cal)?.clone();
        let mine = self.mine(&r.key.account);
        // An answer or a cancellation finds an appointment kept by its start too.
        let kept = if method == "REQUEST" { Some(event.uid.clone()) } else { self.kept_uid(Some(&r.key.account), &event.uid, named_start(&event)) };
        // The copy in the account the invitation came to: another of the user's may have its own (the organizer's, #469).
        let parts = kept.and_then(|k| self.stored_parts_in(Some(&r.key.account), &k).map(|(_, p)| p)).unwrap_or_default();
        // In the user's own calendars: a colleague's copy has their answer, not the user's.
        let parts: Vec<&StoredEvent> = parts.into_iter().filter(|e| self.calendar_is_mine(&r.key.account, &e.calendar)).collect();
        let kept =
            parts.iter().find(|e| e.event.recurrence_id == event.recurrence_id).or_else(|| parts.iter().find(|e| e.event.recurrence_id.is_none()));
        let stored = kept.map(|e| e.event.clone());
        // The answer: one given and on its way, else the user's among the guests, else the one
        // the server keeps (an invitation sent to a group the user is in names the group, not
        // them: answered, it showed no answer at all).
        let answer = kept
            .and_then(|e| e.respond.clone())
            .or_else(|| {
                let e = stored.as_ref().unwrap_or(&event);
                e.attendees.iter().find(|a| mine.has(e, &a.email)).map(|a| a.partstat.clone())
            })
            .or_else(|| stored.as_ref().map(|e| e.my_answer.clone()).filter(|a| !a.is_empty()))
            .unwrap_or_else(|| "NEEDS-ACTION".into());
        // Who answered: the sender, among the guests of the part shown (never someone else it names).
        let replier = (method == "REPLY").then(|| event.attendees.iter().find(|a| same_address(&a.email, &sender)).cloned()).flatten();
        let problem = self.invite_problem(&cal, &sender, &r.key.account);
        let (in_calendar, recorded) =
            if method == "REPLY" { self.answer_in_calendar(&r.key.account, &parts, &event, replier.as_ref()) } else { (!parts.is_empty(), false) };
        // The user's own meeting, from the account's addresses (as forwarding and proposing tell).
        let own = self.addresses_in(&r.key.account);
        let organized = stored.as_ref().unwrap_or(&event).organizer.as_ref().is_some_and(|o| own.iter().any(|m| same_address(m, &o.email)));
        let organizer = event.organizer.as_ref().map(|o| without_mailto(&o.email)).filter(|o| addr::is_valid_email(o));
        let request = method == "REQUEST";
        let passed_on = request && organizer.is_some_and(|o| !same_address(o, &sender));
        let sent_by = Some(sender.trim().to_string()).filter(|x| passed_on && !x.is_empty());
        let received = self.received(&r.key, &event.uid);
        let theirs = request && self.organized_by_them(&r.key, &event, &received);
        // The request of a meeting of the user's own is theirs whatever the server is still to say:
        // nothing to answer. (A guest's answer to it waits: it can be recorded.)
        let own = theirs || received.own() || (request && organized && matches!(received, Received::Asking | Received::Unknown { .. }));
        let card = Invite { method, event, answer, in_calendar, replier, recorded, problem, sent_by, proposal: None, organized, received };
        if !own {
            return Some(card.of_someone_else());
        }
        let sent_by = card.sent_by.clone().filter(|_| card.problem.is_none() && !organized && !theirs);
        let received = if card.received.own() { card.received.clone() } else { Received::Own };
        let card = Invite { sent_by, received, ..card };
        // Their meeting, in their mailbox: the user's calendar says nothing of it.
        let card = if theirs { Invite { organized: true, ..card.of_someone_else() } } else { card };
        Some(self.with_proposal(card, &r.key.account, &sender))
    }

    /// Answer the invitation in the open message: the event goes into the calendar (or out of
    /// it, when declined) and the organizer gets the answer. An invitation to some occurrences
    /// of a series changes those occurrences only. `how` the organizer is told: with the user's
    /// words, or not at all.
    pub(crate) fn respond_to_invite(&mut self, answer: &str, how: &Telling) -> CmdResult {
        let key = self.reading.as_ref().map(|r| r.key.clone()).ok_or_else(|| CmdError::Disabled("open the invitation first".into()))?;
        // The version answered: the meeting's parts in the message.
        let cal = self.message_calendar(&key);
        let uid = cal.as_ref().and_then(|c| c.events.first()).map(|e| e.uid.clone()).unwrap_or_default();
        let answered: Vec<CalEvent> = cal.map(|c| c.events.into_iter().filter(|e| e.uid == uid).collect()).unwrap_or_default();
        let mut out = self.answer_invite(&key, answer, how)?;
        // Answered: its window closes (it stayed open, and nothing said the answer had gone),
        // and, as Outlook does by default, the invitation and the meeting's earlier ones in the
        // Inbox go to Deleted Items. One answered again from Deleted Items stays there. Some
        // occurrences answered take only the invitations to those.
        self.close_window(&key);
        let only = tidy::occurrences_only(&answered);
        let moved = self.tidy_meeting_mail(&key.account, &uid, &["REQUEST"], only.as_deref(), &answered, Some(&key));
        if let Some(o) = out.as_object_mut() {
            o.insert("moved".into(), moved.into());
        }
        Ok(out)
    }

    /// [`Session::respond_to_invite`]'s answer, to the invitation in message `key`; with a new time
    /// proposed, the organizer is sent that instead of the answer ([`Session::propose_time`]).
    fn answer_invite(&mut self, key: &MessageKey, answer: &str, how: &Telling) -> CmdResult {
        let stat = partstat(answer).ok_or_else(|| CmdError::Params(format!("`{answer}`: answer accepted, tentative or declined")))?;
        let (cal, sender) = self.message_invitation(key).ok_or_else(|| CmdError::Disabled("this message has no invitation".into()))?;
        if cal.method.as_deref() != Some("REQUEST") {
            return Err(CmdError::Disabled("this message isn't an invitation".into()));
        }
        let named = cal.events.first().map(|e| e.uid.clone()).unwrap_or_default();
        if let Some(refused) = self.others_refusal(key, &named) {
            return Err(refused);
        }
        if let Some(p) = self.invite_problem(&cal, &sender, &key.account) {
            return Err(CmdError::Disabled(p.reason().into()));
        }
        let account = key.account.clone();
        let me = self.account(&account).map(|a| a.config.email.clone()).unwrap_or_default();
        let uid = cal.events.first().map(|e| e.uid.clone()).unwrap_or_default();
        let mut events: Vec<CalEvent> = cal.events.into_iter().filter(|e| e.uid == uid).collect();
        if events.len() > MAX_PARTS {
            return Err(CmdError::Disabled(format!(
                "this invitation names {} parts of the meeting; more than {MAX_PARTS} aren't taken",
                events.len()
            )));
        }
        // Occurrences without their series are each answered on their own (on Exchange, a
        // request to the server each): a stranger's file naming thousands isn't answered.
        if events.iter().all(|e| e.recurrence_id.is_some()) && events.len() > MAX_OCCURRENCES_ANSWERED {
            return Err(CmdError::Disabled(format!(
                "this invitation names {} occurrences of the meeting; more than {MAX_OCCURRENCES_ANSWERED} aren't answered at once",
                events.len()
            )));
        }
        let mine = self.mine(&account);
        for e in &mut events {
            set_answer(e, &mine, &me, stat);
        }
        if self.server_answers(&account) {
            // Some occurrences only: answered on their own items, not the whole series.
            if events.iter().all(|e| e.recurrence_id.is_some()) && !events.is_empty() {
                return self.answer_occurrences_by_server(&account, &uid, &events, stat, how);
            }
            return self.answer_by_server(&account, &uid, events.into_iter().find(|e| e.recurrence_id.is_none()), stat, how);
        }
        let sent = self.answer_goes(&account, events.first(), how)?;
        let whole = events.iter().any(|e| e.recurrence_id.is_none());
        let p = self.pim_mut(&account);
        // The user's own copy: a calendar they subscribe to keeps what its owner published.
        let existing: Vec<StoredEvent> = p.events.iter().filter(|e| e.event.uid == uid && owned(&p.calendars, &e.calendar)).cloned().collect();
        let calendar =
            existing.first().map(|e| e.calendar.clone()).or_else(|| p.default_calendar().map(|c| c.id.clone())).unwrap_or_else(|| LOCAL.into());
        let mut remote = false;
        if whole {
            // The series: into the calendar, replacing an earlier copy (an updated
            // invitation); out if declined.
            p.events.retain(|e| !(e.event.uid == uid && owned(&p.calendars, &e.calendar)));
            if stat == "DECLINED" {
                remote |= delete_items(p, &existing, how.proposed.is_some());
            } else {
                let old: BTreeMap<Option<i64>, &StoredEvent> = existing.iter().rev().map(|x| (x.event.recurrence_id, x)).collect();
                for e in &events {
                    let old = old.get(&e.recurrence_id);
                    p.events.push(StoredEvent {
                        calendar: calendar.clone(),
                        href: old.map(|o| o.href.clone()).unwrap_or_default(),
                        etag: old.map(|o| o.etag.clone()).unwrap_or_default(),
                        event: e.clone(),
                        dirty: calendar != LOCAL,
                        ..Default::default()
                    });
                    remote |= calendar != LOCAL;
                }
            }
        } else {
            // Some occurrences: those change, the series and the others stay.
            for e in &events {
                remote |= match e.recurrence_id {
                    Some(at) if stat == "DECLINED" => drop_occurrence(p, &uid, at),
                    _ => put_occurrence(p, &calendar, e.clone()),
                };
            }
        }
        self.after_pim_change(&account, remote);
        if let Some(first) = events.first().cloned().filter(|_| how.proposed.is_none()) {
            self.answer_organizer(&account, &existing, &first, stat, how)?;
        }
        Ok(serde_json::json!({"answer": stat, "uid": uid, "sent": sent}))
    }

    /// Whether the account's server answers invitations itself (Exchange, on premises or
    /// Microsoft 365: the meeting it placed in the calendar is updated and the organizer told, as
    /// Outlook has it), rather than the answer going by mail and the meeting into the calendar
    /// from here.
    fn server_answers(&self, account: &str) -> bool {
        self.account(account).is_some_and(|a| {
            // Microsoft 365 (Graph) too, once its calendar has been read: where it never was (the
            // sign-in without calendars), the answer goes by mail as before.
            a.config.ews.is_some() || (a.config.graph.is_some() && self.pim.get(account).is_some_and(|p| p.calendars.iter().any(|c| !c.read_only)))
        })
    }

    /// Answer an invitation through the server: on the meeting it placed in the calendar, found
    /// by the invitation's UID (Exchange keeps a single one as `UID#start`); one not in the
    /// calendar here yet waits, shown with the answer, for the calendar to be read, and is
    /// answered there (it waits on the server's copy once a sync brings it:
    /// [`Session::wait_on_servers_copy`]). Never a second copy of the meeting: answering one
    /// from the invitation made one, with the user as its organizer, beside the server's.
    /// Nothing is mailed from here: the server tells the organizer as `how` says, of a new time
    /// proposed too.
    fn answer_by_server(&mut self, account: &str, uid: &str, invitation: Option<CalEvent>, stat: &str, how: &Telling) -> CmdResult {
        let (mine, me) = (self.mine(account), self.account(account).map(|a| a.config.email.clone()).unwrap_or_default());
        let server_copy = |e: &StoredEvent| same_meeting(&e.event.uid, uid) && !e.href.is_empty() && e.event.recurrence_id.is_none();
        // The user's own copy: a colleague's calendar opened here has its own, theirs to answer.
        let calendars = self.calendars_answered(account, server_copy);
        let p = self.pim_mut(account);
        let mut found = false;
        for e in p.events.iter_mut().filter(|e| server_copy(e) && calendars.contains(&e.calendar)) {
            // A change made here before, not sent yet: it goes once the answer is given.
            e.changed_too |= e.dirty && e.respond.is_none();
            e.reply = how.reply(Some(e), &mine, stat);
            set_answer(&mut e.event, &mine, &me, stat);
            e.event.my_answer = stat.to_string();
            e.respond = Some(stat.to_string());
            e.proposed = how.proposed;
            e.dirty = true;
            found = true;
        }
        let waiting = p.events.iter().find(|e| e.href.is_empty() && e.respond.is_some() && same_meeting(&e.event.uid, uid));
        let reply = how.reply(waiting, &mine, stat);
        // An earlier answer still waiting, and copies of the invitation made before (never sent).
        p.events.retain(|e| !(e.href.is_empty() && same_meeting(&e.event.uid, uid)));
        if !found && let Some(event) = invitation {
            let calendar = p.default_calendar().map(|c| c.id.clone()).unwrap_or_else(|| LOCAL.into());
            p.events.push(StoredEvent {
                calendar,
                event,
                dirty: true,
                respond: Some(stat.to_string()),
                proposed: how.proposed,
                reply,
                ..Default::default()
            });
        }
        self.after_pim_change(account, true);
        Ok(serde_json::json!({"answer": stat, "uid": uid, "byServer": true, "sent": !how.quiet}))
    }

    /// Answer an invitation already in the calendar (from the event form). Someone else's meeting
    /// answered, its invitations in the Inbox go to Deleted Items, as when answered in the
    /// message; the user's own meetings are left alone. An occurrence they were invited to without
    /// its series is answered too, when it's the only one. `how` the organizer is told, as
    /// [`Session::respond_to_invite`]'s.
    pub(crate) fn respond_to_event(&mut self, uid: &str, answer: &str, how: &Telling) -> CmdResult {
        let stat = partstat(answer).ok_or_else(|| CmdError::Params(format!("`{answer}`: answer accepted, tentative or declined")))?;
        let (account, calendar, theirs, real) = self
            .find_event(uid)
            .or_else(|| self.lone_part(uid))
            .map(|(a, e)| {
                // No organizer known (an Exchange colleague's meeting names them by an internal
                // address) counts as someone else's.
                let theirs = !self.mine(a).organizes(&e.event);
                (a.to_string(), e.calendar.clone(), theirs, e.event.uid.clone())
            })
            .ok_or_else(|| self.no_event(uid))?;
        // The meeting by its own name from here on: one named without the start its name carries
        // (`…#<start>`) is answered all the same, where each copy answered is looked for by it.
        let uid = real.as_str();
        // Only in a calendar the user may only read: nothing to answer there, nothing changed.
        if let Some(refused) = self.read_only_refusal(&account, &calendar) {
            return Err(refused);
        }
        // Nor in a colleague's the user may change: it would be the colleague's answer.
        if let Some(refused) = self.not_ones_own_refusal(&account, &calendar) {
            return Err(refused);
        }
        // As it was: one declined leaves the calendar.
        let was = self.answered_copy(&account, uid);
        let mut out = if self.server_answers(&account) {
            self.answer_by_server(&account, uid, None, stat, how)?
        } else {
            self.answer_event(&account, uid, stat, how)?
        };
        let moved = if theirs {
            let upto = Some(self.answered_copy(&account, uid)).filter(|now| !now.is_empty()).unwrap_or(was);
            // One occurrence answered takes the invitations to it alone.
            let only = tidy::occurrences_only(&upto);
            self.tidy_meeting_mail(&account, uid, &["REQUEST"], only.as_deref(), &upto, None)
        } else {
            0
        };
        if let Some(o) = out.as_object_mut() {
            o.insert("moved".into(), moved.into());
        }
        Ok(out)
    }

    /// [`Session::respond_to_event`]'s answer, by mail: in the calendar, and to the organizer
    /// unless a new time is proposed instead ([`Session::propose_time`]).
    fn answer_event(&mut self, account: &str, uid: &str, stat: &str, how: &Telling) -> CmdResult {
        let parts = || self.pim.get(account).into_iter().flat_map(|p| p.events.iter()).filter(|e| e.event.uid == uid);
        let organized = parts().find(|e| e.event.recurrence_id.is_none()).or_else(|| parts().next());
        let sent = self.answer_goes(account, organized.map(|e| &e.event), how)?;
        let me = self.account(account).map(|a| a.config.email.clone()).unwrap_or_default();
        let mine = self.mine(account);
        // The meeting, or the one occurrence the user was invited to without its series.
        let mut master: Option<CalEvent> = None;
        // The user's own copy: a colleague's calendar opened here has its own, theirs to answer.
        let calendars = self.calendars_answered(account, |e| e.event.uid == uid);
        let answered = |e: &StoredEvent| e.event.uid == uid && calendars.contains(&e.calendar);
        // Declined, someone else's meeting leaves the calendar, as when it's declined in its
        // message ([`Session::answer_invite`]).
        let copies = || self.pim.get(account).into_iter().flat_map(|p| p.events.iter()).filter(|e| answered(e));
        let leaves = stat == "DECLINED" && copies().any(|e| self.organized_by_other(account, &e.event));
        let before: Vec<StoredEvent> = if leaves { copies().cloned().collect() } else { Vec::new() };
        let p = self.pim_mut(account);
        let mut remote = false;
        for e in p.events.iter_mut().filter(|e| answered(e)) {
            set_answer(&mut e.event, &mine, &me, stat);
            remote |= e.calendar != LOCAL;
            e.dirty |= e.calendar != LOCAL;
            e.reply = Default::default();
            if e.event.recurrence_id.is_none() || master.is_none() {
                master = Some(e.event.clone());
            }
        }
        if leaves {
            p.events.retain(|e| !answered(e));
            // With a new time proposed, the proposal is the answer: no plain one from the server.
            delete_items(p, &before, how.proposed.is_some());
        }
        self.after_pim_change(account, remote);
        if let Some(m) = master.filter(|_| how.proposed.is_none()) {
            self.answer_organizer(account, &before, &m, stat, how)?;
        }
        Ok(serde_json::json!({"answer": stat, "uid": uid, "sent": sent}))
    }

    /// Send the organizer the user's answer, with their words (`note`, or empty) in its text and
    /// its calendar.
    fn send_reply(&mut self, account: &str, event: &CalEvent, stat: &str, note: &str) -> Result<(), CmdError> {
        let Some(organizer) = event.organizer.clone().filter(|o| addr::is_valid_email(&o.email)) else { return Ok(()) };
        let me = self.account(account).map(|a| (a.config.name.clone(), a.config.email.clone())).unwrap_or_default();
        if organizer.email.eq_ignore_ascii_case(&me.1) {
            return Ok(());
        }
        // For the account that answers, not for the user's others invited too.
        let mine = self.mine(account);
        let mut reply = event.clone();
        reply.attendees.retain(|a| mine.has(event, &a.email));
        if reply.attendees.is_empty() {
            reply.attendees.push(Attendee {
                email: me.1.clone(),
                name: me.0.clone(),
                partstat: stat.into(),
                rsvp: false,
                cutype: String::new(),
                role: String::new(),
            });
        }
        reply.description.clear();
        // No alarm in a REPLY (RFC 5546). Cutting an alarm at its first line left an
        // `END:VALARM` never begun; this takes it whole.
        ical::set_reminder(&mut reply, None);
        // The user's comment, never the organizer's own sent back as theirs.
        ical::set_comment(&mut reply, note);
        // In the window's language (issue #235).
        let w = &self.mail_words;
        let (head, said) = match stat {
            "ACCEPTED" => (&w.accepted, &w.accepted_body),
            "TENTATIVE" => (&w.tentative, &w.tentative_body),
            _ => (&w.declined, &w.declined_body),
        };
        let who = if me.0.is_empty() { me.1.clone() } else { me.0.clone() };
        let summary = event.summary.as_str();
        let mut body = MailWords::fill(said, &[("who", &who), ("summary", summary)]);
        if !note.is_empty() {
            body.push_str("\n\n");
            body.push_str(note);
        }
        let to = vec![EmailAddress::new(organizer.name.clone(), organizer.email.clone())];
        let subject = MailWords::fill(head, &[("summary", summary)]);
        self.send_itip(account, to, "REPLY", &[reply], &subject, &body)
    }

    /// Invite the guests of one of the user's events (`REQUEST`), tell them of a change
    /// (`UPDATE`, sent as a `REQUEST` that says it's an update), or that it's off (`CANCEL`, with
    /// the user's own words when they gave some: the event's notes then). In the window's
    /// language (issue #235).
    pub fn send_invitations(&mut self, event: &CalEvent, account: &str, method: &str) -> Result<usize, CmdError> {
        let me = self.account(account).map(|a| a.config.email.to_ascii_lowercase()).unwrap_or_default();
        // A room or equipment the account's CalDAV server listed is booked by that server as the
        // meeting is stored (RFC 6638): it isn't mailed as well.
        let booked = |a: &quatrelle_model::ical::Attendee| {
            a.is_resource()
                && self.people.rooms_from_server.contains(account)
                && self.dav_lists_rooms(account)
                && self.room_name(account, &a.email).is_some()
        };
        let to: Vec<EmailAddress> = event
            .attendees
            .iter()
            .filter(|a| !a.email.eq_ignore_ascii_case(&me) && addr::is_valid_email(&a.email) && !booked(a))
            .map(|a| EmailAddress::new(a.name.clone(), a.email.clone()))
            .collect();
        if to.is_empty() {
            return Ok(0);
        }
        let mut e = event.clone();
        let update = method == "UPDATE";
        let method = if update { "REQUEST" } else { method };
        let w = &self.mail_words;
        let summary = event.summary.as_str();
        let (subject, body) = if method == "CANCEL" {
            e.status = "CANCELLED".into();
            let when = w.time(event.start, &self.clock);
            let (subject, mut body) = if event.recurrence_id.is_some() {
                // One occurrence of a series: which one, or it read as the whole series called off.
                let v = [("summary", summary), ("when", when.as_str())];
                (MailWords::fill(&w.cancelled_on, &v), MailWords::fill(&w.cancelled_on_body, &v))
            } else {
                (MailWords::fill(&w.cancelled, &[("summary", summary)]), MailWords::fill(&w.cancelled_body, &[("summary", summary)]))
            };
            // What the user wrote when asked to send it.
            if !event.description.trim().is_empty() {
                body.push_str("\n\n");
                body.push_str(&event.description);
            }
            (subject, body)
        } else {
            let when = w.time(event.start, &self.clock);
            let head = if update { &w.updated } else { &w.invitation };
            let lines = w.when_where(&when, &event.location);
            (MailWords::fill(head, &[("summary", summary)]), format!("{summary}\n{lines}\n\n{}", event.description))
        };
        // A series goes with its occurrences changed on their own, in the same message, so its
        // guests' calendars keep them as they are (an update of the series alone left them as the
        // series has them).
        let mut parts = vec![e];
        if method == "REQUEST" && event.recurrence_id.is_none() && ical::is_series(event) {
            let changed = self.pim.get(account).into_iter().flat_map(|p| p.events.iter()).filter(|x| {
                x.event.uid == event.uid
                    && x.event.recurrence_id.is_some()
                    && self.calendar_is_mine(account, &x.calendar)
                    && !x.event.status.eq_ignore_ascii_case("CANCELLED")
            });
            parts.extend(changed.take(MAX_EXDATES).map(|x| x.event.clone()));
        }
        let n = to.len();
        self.send_itip(account, to, method, &parts, &subject, &body)?;
        Ok(n)
    }

    /// Send a message carrying a calendar (`text/calendar; method=…`, RFC 6047).
    fn send_itip(
        &mut self,
        account: &str,
        to: Vec<EmailAddress>,
        method: &str,
        events: &[CalEvent],
        subject: &str,
        body: &str,
    ) -> Result<(), CmdError> {
        // From an account that can't send, the answer stays unsent, and the user is told (it was
        // filed in a data file's Sent Items as if it had gone).
        if let Some(b) = self.send_block(account) {
            log::info!("{subject}: {}", b.reason());
            self.notice_with("{subject}: not sent, this account can't send mail", &[("subject", subject)], true);
            return Ok(());
        }
        let acc = self.account(account).ok_or_else(|| CmdError::Failed("the account is gone".into()))?;
        let from = EmailAddress::new(acc.config.name.clone(), acc.config.email.clone());
        let local = acc.is_local();
        let sent_folder = acc.folder(FolderRole::Sent).map(|f| f.path.clone());
        let ics = ical::write(events, Some(method), self.clock.now);
        let d = mime::Draft {
            to,
            subject: subject.to_string(),
            body: body.to_string(),
            // Inline beside the text, as iMIP says (RFC 6047 section 2.4): Exchange shows a calendar
            // attached as a file only as a file, with no meeting and no buttons to answer.
            calendar: Some(mime::OutCalendar { method: method.to_string(), data: ics }),
            ..Default::default()
        };
        let now = self.clock.now;
        let mid = mime::new_message_id(&from.email, now, self.random());
        let raw = mime::build(&d, &from, now, &mid).map_err(CmdError::Failed)?;
        if local {
            if let Some(folder) = &sent_folder {
                self.file_locally(account, folder, &raw, true)?;
            }
            return Ok(());
        }
        let id = self.fresh_id();
        self.jobs.push(Job::Send {
            account: account.to_string(),
            id,
            raw,
            from: from.email.clone(),
            recipients: d.recipients(),
            sent_folder,
            options: Default::default(),
        });
        Ok(())
    }
}

/// Set the user's answer on an event (adding them as a guest when the invitation came through a
/// list or an alias).
pub(super) fn set_answer(e: &mut CalEvent, mine: &Mine, me: &str, stat: &str) {
    let mut found = false;
    let mine = mine.of(e);
    for a in e.attendees.iter_mut().filter(|a| mine.contains(&a.email.to_ascii_lowercase())) {
        a.partstat = stat.to_string();
        a.rsvp = false;
        found = true;
    }
    if !found && !me.is_empty() {
        e.attendees.push(Attendee {
            email: me.to_string(),
            name: String::new(),
            partstat: stat.to_string(),
            rsvp: false,
            cutype: String::new(),
            role: String::new(),
        });
    }
    ical::show_as_answered(e, stat);
}

/// A meeting's parts by the occurrence they are (none: the series); the first of two for the same.
fn parts_by_occurrence<'a>(parts: &[&'a StoredEvent]) -> BTreeMap<Option<i64>, &'a StoredEvent> {
    parts.iter().rev().map(|s| (s.event.recurrence_id, *s)).collect()
}

/// A message's calendar part (its `text/calendar` part or `.ics` file), and who it's from.
pub(super) fn calendar_part(p: &mime::Parsed) -> Option<(usize, String)> {
    p.attachments
        .iter()
        .find(|a| a.mime.to_ascii_lowercase().starts_with("text/calendar") || a.name.to_ascii_lowercase().ends_with(".ics"))
        .map(|a| (a.index, p.from.email.clone()))
}
