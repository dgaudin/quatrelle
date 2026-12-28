// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a sync drops because the server no longer has it (an appointment, a task or a contact
//! changed here, deleted there meanwhile), or because the server's copy won over the change made
//! here (changed there in a way that can't go with it, or refused), kept as Outlook keeps it in
//! Sync Issues › Conflicts: a mailbox on this computer only, made at the first one, never synced,
//! with one message for each, the version that was here attached as a calendar or contact file to
//! open to put it back. So with the user's words to a meeting's organizer when the server refused
//! the answer they went with ([`Session::keep_refused_note`]).

use quatrelle_model::pim::{DavSync, RefusedChange};

use super::*;

/// The mailbox on this computer that keeps them (an account of its own, as a data file opened
/// here is), and its one folder.
pub const SYNC_ISSUES: &str = "sync-issues";
pub const CONFLICTS: &str = "Conflicts";

/// The words of a copy kept: its subject (`{item}`, `{account}`), its text (`{item}`,
/// `{account}`, `{place}`, `{when}`) and the place of a task (the Tasks folder); `kept_subject`
/// and `kept_body` the same for a change the server's copy won over; `note_subject` and
/// `note_body` for the words of an answer the server refused (`{note}`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictWords {
    pub subject: String,
    pub body: String,
    pub tasks: String,
    pub kept_subject: String,
    pub kept_body: String,
    pub note_subject: String,
    pub note_body: String,
}

impl Default for ConflictWords {
    fn default() -> Self {
        ConflictWords {
            subject: SUBJECT.into(),
            body: BODY.into(),
            tasks: "Tasks".into(),
            kept_subject: KEPT_SUBJECT.into(),
            kept_body: KEPT_BODY.into(),
            note_subject: NOTE_SUBJECT.into(),
            note_body: NOTE_BODY.into(),
        }
    }
}

const SUBJECT: &str = "{item} — deleted on the server ({account})";
const BODY: &str = "{item} was deleted on the server while it was being changed here.\n\nAccount: {account}\nIn: {place}\nWhen: {when}\n\n\
The server's version was kept, so the change made here was dropped. The attachment holds the version that was here: open it to put it back.";

const KEPT_SUBJECT: &str = "{item} — the server kept its version ({account})";
const KEPT_BODY: &str = "The server kept its own version of {item}: it changed there while it was being changed here, or the server refused the change.\n\nAccount: {account}\nIn: {place}\nWhen: {when}\n\n\
The change made here was set aside. The attachment holds the version that was here: open it to put it back.";

const NOTE_SUBJECT: &str = "{item} — your message wasn't sent ({account})";
const NOTE_BODY: &str = "The server refused your answer to {item}, so your message to its organizer wasn't sent.\n\nAccount: {account}\nIn: {place}\nWhen: {when}\n\nYour message:\n\n{note}";

/// What went: its name, where it was (a calendar's or an address book's name; empty for a
/// task), the version that was here as a file (a calendar file, or a contact's for a `card`), and
/// whether the server kept a version of its own (else it deleted it).
pub(super) struct Dropped {
    name: String,
    place: String,
    file: String,
    card: bool,
    kept: bool,
}

/// The appointments the server no longer has, changed here (`gone`, by their item there): the
/// server wins, so they go here too, a series with the occurrences changed here that never had
/// an item of their own. Each as it was, to keep a copy and say so.
pub(super) fn drop_gone_events(p: &mut Pim, gone: &[String], now: i64) -> Vec<Dropped> {
    if gone.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut series: HashSet<(String, String)> = HashSet::new();
    for href in gone.iter().filter(|h| !h.is_empty()) {
        let masters: Vec<(String, String)> = p
            .events
            .iter()
            .filter(|e| e.href == *href && e.event.recurrence_id.is_none())
            .map(|e| (e.calendar.clone(), e.event.uid.clone()))
            .collect();
        let going: Vec<&StoredEvent> = p
            .events
            .iter()
            .filter(|e| {
                e.href == *href
                    || (e.href.is_empty() && e.event.recurrence_id.is_some() && masters.contains(&(e.calendar.clone(), e.event.uid.clone())))
            })
            .collect();
        let Some(first) = going.iter().find(|e| e.event.recurrence_id.is_none()).or_else(|| going.first()) else { continue };
        let place = p.calendars.iter().find(|c| c.id == first.calendar).map_or_else(|| first.calendar.clone(), |c| c.name.clone());
        let events: Vec<CalEvent> = going.iter().map(|e| e.event.clone()).collect();
        out.push(Dropped { name: first.event.summary.clone(), place, file: ical::write(&events, Some("PUBLISH"), now), card: false, kept: false });
        series.extend(masters);
    }
    p.events.retain(|e| {
        let unsent_occurrence = e.href.is_empty() && e.event.recurrence_id.is_some() && series.contains(&(e.calendar.clone(), e.event.uid.clone()));
        (e.href.is_empty() || !gone.contains(&e.href)) && !unsent_occurrence
    });
    out
}

/// The tasks the server no longer has, changed here: gone here too, each as it was.
pub(super) fn drop_gone_tasks(p: &mut Pim, gone: &[String], now: i64) -> Vec<Dropped> {
    if gone.is_empty() {
        return Vec::new();
    }
    let out = p
        .tasks
        .iter()
        .filter(|t| !t.href.is_empty() && gone.contains(&t.href))
        .map(|t| Dropped { name: t.task.subject.clone(), place: String::new(), file: ical::write_task(&t.task, now), card: false, kept: false })
        .collect();
    p.tasks.retain(|t| t.href.is_empty() || !gone.contains(&t.href));
    out
}

/// The tasks whose change the server's copy won over (`set_aside`, by uid), each as it was here, to
/// keep a copy and say so: no longer to send, and the server's copy taken in its place, in this
/// sync or the next (its version isn't kept).
pub(super) fn set_aside_tasks(p: &mut Pim, set_aside: &[String], now: i64) -> Vec<Dropped> {
    let mut out = Vec::new();
    for t in p.tasks.iter_mut().filter(|t| t.dirty && set_aside.contains(&t.task.uid)) {
        let place = p.task_lists.iter().find(|l| l.id == t.list).map(|l| l.name.clone()).unwrap_or_default();
        out.push(Dropped { name: t.task.subject.clone(), place, file: ical::write_task(&t.task, now), card: false, kept: true });
        (t.dirty, t.changed, t.was) = (false, 0, None);
        t.etag.clear();
    }
    out
}

/// The appointments whose change the server's copy won over (`set_aside`, by UID, occurrence and
/// calendar), each meeting as it was here, to keep a copy and say so (the server's copy, read in
/// the same sync, comes back in its place); and the names of the meetings whose messages waited
/// for that change: no longer waiting, they'd go with the server's copy, so they're said unsent.
/// A cancellation waiting for an item to be deleted waits on.
pub(super) fn set_aside_events(p: &mut Pim, set_aside: &[RefusedChange], now: i64) -> (Vec<Dropped>, Vec<String>) {
    if set_aside.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut uids: Vec<&str> = set_aside.iter().map(|r| r.uid.as_str()).collect();
    uids.sort_unstable();
    uids.dedup();
    let mut out = Vec::new();
    for uid in &uids {
        let parts: Vec<&StoredEvent> = p.events.iter().filter(|e| e.event.uid == *uid && set_aside.iter().any(|r| r.names(e, &p.events))).collect();
        let Some(first) = parts.iter().find(|e| e.event.recurrence_id.is_none()).or_else(|| parts.first()) else { continue };
        let place = p.calendars.iter().find(|c| c.id == first.calendar).map_or_else(|| first.calendar.clone(), |c| c.name.clone());
        let events: Vec<CalEvent> = parts.iter().map(|e| e.event.clone()).collect();
        out.push(Dropped { name: first.event.summary.clone(), place, file: ical::write(&events, Some("PUBLISH"), now), card: false, kept: true });
    }
    let mut unsent: Vec<String> = Vec::new();
    p.notices.retain(|n| {
        let waited = n.href.is_empty() && uids.contains(&n.uid.as_str());
        if waited && !unsent.contains(&n.event.summary) {
            unsent.push(n.event.summary.clone());
        }
        !waited
    });
    (out, unsent)
}

/// The contacts the server no longer has, changed here (`gone`, by their item there): gone here
/// too, each as it was.
pub(super) fn drop_gone_cards(p: &mut Pim, gone: &[String]) -> Vec<Dropped> {
    if gone.is_empty() {
        return Vec::new();
    }
    let going = |c: &StoredCard| !c.href.is_empty() && gone.contains(&c.href);
    let out = p.cards.iter().filter(|c| going(c)).map(|c| card_dropped(&p.books, c, false)).collect();
    p.cards.retain(|c| !going(c));
    out
}

/// The contacts whose change the server's copy won over ([`DavSync::cards_set_aside`], by UID),
/// each as it was here, to keep a copy and say so: no longer to send, the server's copy, read in the
/// same sync, comes back in its place. Two changed here under that UID, in two books: the one whose
/// book gave the server's copy, not the one that was stored or still waits.
pub(super) fn set_aside_cards(p: &mut Pim, sync: &DavSync) -> Vec<Dropped> {
    let mut out = Vec::new();
    for uid in &sync.cards_set_aside {
        let several = p.cards.iter().filter(|c| c.dirty && c.card.uid == *uid).nth(1).is_some();
        let has = |cards: &[StoredCard], c: &StoredCard| cards.iter().any(|x| x.card.uid == *uid && x.book == c.book);
        for c in p.cards.iter_mut().filter(|c| c.dirty && c.card.uid == *uid) {
            if several && (!has(&sync.cards, c) || has(&sync.pushed_cards, c)) {
                continue;
            }
            out.push(card_dropped(&p.books, c, true));
            c.dirty = false;
        }
    }
    out
}

/// A contact as it was here, gone or set aside: where it was, its address book's name.
fn card_dropped(books: &[quatrelle_model::pim::BookInfo], c: &StoredCard, kept: bool) -> Dropped {
    let place = books.iter().find(|b| b.id == c.book && !b.name.trim().is_empty()).map_or_else(|| c.book.clone(), |b| b.name.clone());
    Dropped { name: c.card.display(), place, file: quatrelle_model::vcard::write(&c.card), card: true, kept }
}

/// Most characters of an item's name in its file's name.
const FILE_NAME_MAX: usize = 60;

/// A file name for an item's copy: its name, without what file systems refuse, and `ext`.
fn file_name(name: &str, ext: &str) -> String {
    let clean: String =
        name.chars().filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')).take(FILE_NAME_MAX).collect();
    let clean = clean.trim().trim_matches('.');
    format!("{}.{ext}", if clean.is_empty() { "item" } else { clean })
}

impl Session {
    /// One item dropped from `account`: a copy kept in Sync Issues › Conflicts, and said once.
    pub(super) fn keep_conflict(&mut self, account: &str, d: Dropped) {
        let filed = self.file_conflict(account, &d);
        if d.kept {
            if filed {
                self.notice_with(
                    "{event}: the server kept its own version; the change made here was set aside (a copy is in Sync Issues › Conflicts)",
                    &[("event", &d.name)],
                    true,
                );
            } else {
                self.notice_with("{event}: the server kept its own version; the change made here was dropped", &[("event", &d.name)], true);
            }
        } else if filed {
            self.notice_with(
                "{event}: deleted on the server meanwhile; the change made here was dropped (a copy is in Sync Issues › Conflicts)",
                &[("event", &d.name)],
                true,
            );
        } else {
            self.notice_with("{event}: deleted on the server meanwhile; the change made here was dropped", &[("event", &d.name)], true);
        }
    }

    /// The copy, as a message in Sync Issues › Conflicts, the version that was here attached.
    fn file_conflict(&mut self, account: &str, d: &Dropped) -> bool {
        let words = &self.conflict_words;
        let (subject, body) = if d.kept { (&words.kept_subject, &words.kept_body) } else { (&words.subject, &words.body) };
        let (subject, body) = (subject.clone(), body.clone());
        let place = if d.place.is_empty() { words.tasks.clone() } else { d.place.clone() };
        let (ext, mime) = if d.card { ("vcf", "text/vcard") } else { ("ics", "text/calendar; method=PUBLISH") };
        let file = mime::OutAttachment { name: file_name(&d.name, ext), mime: mime.into(), data: d.file.clone().into_bytes(), ..Default::default() };
        self.file_issue(account, (&subject, &body), &[("item", &d.name), ("place", &place)], vec![file])
    }

    /// The words that went with an answer the server refused, kept in Sync Issues › Conflicts for
    /// the user to take back. Whether they are.
    pub(in crate::session) fn keep_refused_note(&mut self, account: &str, r: &crate::RefusedAnswer) -> bool {
        let (subject, body) = (self.conflict_words.note_subject.clone(), self.conflict_words.note_body.clone());
        let calendars = self.pim.get(account).map(|p| p.calendars.as_slice()).unwrap_or_default();
        let place = calendars.iter().find(|c| c.id == r.calendar).map_or_else(|| r.calendar.clone(), |c| c.name.clone());
        self.file_issue(account, (&subject, &body), &[("item", &r.summary), ("place", &place), ("note", &r.note)], Vec::new())
    }

    /// A message in Sync Issues › Conflicts (the mailbox made if it isn't there), its subject and
    /// text filled in from `values`, the account and the time. Without a cache (nowhere to keep
    /// it), none.
    fn file_issue(&mut self, account: &str, (subject, body): (&str, &str), values: &[(&str, &str)], attachments: Vec<mime::OutAttachment>) -> bool {
        if self.store.is_none() {
            return false;
        }
        let (who, email) = self
            .account(account)
            .map(|a| (if a.config.name.trim().is_empty() { a.config.email.clone() } else { a.config.name.clone() }, a.config.email.clone()))
            .unwrap_or_else(|| (account.to_string(), String::new()));
        if !self.ensure_sync_issues() {
            return false;
        }
        let now = self.clock.now;
        let when = quatrelle_model::dates::full_time(now, &self.clock);
        let mut values = values.to_vec();
        values.extend([("account", who.as_str()), ("when", when.as_str())]);
        let seed = {
            use std::hash::{Hash, Hasher};
            let mut h = std::hash::DefaultHasher::new();
            (account, &values).hash(&mut h);
            attachments.iter().for_each(|a| a.data.hash(&mut h));
            h.finish()
        };
        let draft = mime::Draft {
            reply_to: Vec::new(),
            to: Vec::new(),
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: crate::fill(subject, &values),
            body: crate::fill(body, &values),
            in_reply_to: String::new(),
            references: Vec::new(),
            attachments,
            html: None,
            inline: Vec::new(),
            calendar: None,
            importance: 0,
            read_receipt: false,
            voting: String::new(),
            seven_bit: false,
            ..Default::default()
        };
        let id = mime::new_message_id(&email, now, seed);
        let raw = match mime::build(&draft, &quatrelle_model::EmailAddress::new("Quatrelle", email), now, &id) {
            Ok(raw) => raw,
            Err(e) => {
                log::warn!("{account}: the copy of an item dropped couldn't be written: {e}");
                return false;
            }
        };
        match self.file_locally(SYNC_ISSUES, CONFLICTS, &raw, true) {
            Ok(_) => true,
            Err(e) => {
                log::warn!("{account}: the copy of an item dropped couldn't be kept: {e}");
                false
            }
        }
    }

    /// Sync Issues and its Conflicts folder, made the first time (an account on this computer,
    /// as a data file opened here is: no server, never synced), the folder made again if the
    /// user deleted it.
    /// Whether it is there: not made while the list of accounts wasn't read (it can't be saved).
    fn ensure_sync_issues(&mut self) -> bool {
        let folder = Folder { account: SYNC_ISSUES.into(), path: CONFLICTS.into(), selectable: true, ..Default::default() };
        if self.account(SYNC_ISSUES).is_none() {
            if self.accounts_writable().is_err() {
                return false;
            }
            let config = AccountConfig {
                id: SYNC_ISSUES.into(),
                name: "Sync Issues".into(),
                // Never an address, so never "me" (as a data file's is its file's name).
                email: "Sync Issues".into(),
                color: u8::try_from(self.accounts.len() % usize::from(ACCOUNT_COLORS)).unwrap_or(0),
                ..Default::default()
            };
            self.accounts.push(AccountState {
                config,
                folders: Vec::new(),
                status: SyncStatus::Offline,
                quota: None,
                vacation: VacationState::Unknown,
                shared_refused: Vec::new(),
                trash_refused: Vec::new(),
                connections: Vec::new(),
            });
            let _ = self.save_accounts();
        }
        let Some(a) = self.account_mut(SYNC_ISSUES) else { return false };
        if a.folders.iter().any(|f| f.path == CONFLICTS) {
            return true;
        }
        a.folders.push(folder);
        let folders = a.folders.clone();
        // Written after the marks of its messages made before (which write its counts).
        self.finish_local_marks();
        if let Some(store) = &self.store
            && let Err(e) = store.save_folders(SYNC_ISSUES, &folders)
        {
            log::warn!("Sync Issues: its folder not saved: {e}");
        }
        true
    }
}
