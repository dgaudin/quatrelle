// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Deleting appointments, in the calendar they're in, and the occurrences changed here whose
//! series is gone.

use quatrelle_model::pim::{DavSync, HeldDeletion, HeldKind, MAX_HELD, StoredCard, is_local_book};

use super::*;

impl Session {
    /// Delete an event, or one occurrence of a recurring one (`occurrence`: its start), in the
    /// calendar it's in: the copies of a meeting in colleagues' calendars stay theirs (all
    /// those under its UID went, and were deleted from the server where the user may change
    /// them). An occurrence changed on its own whose series is gone goes alone. `notify`: a
    /// meeting the user organizes is cancelled with its guests, by its server where it does
    /// that (Exchange), else not at all here (the caller mails the cancellation); someone else's
    /// is declined to its organizer by a calendar server that schedules. In a colleague's calendar
    /// the copy alone goes, nobody told: a meeting of the user's stays on ([`Session::guests_copy`]),
    /// and an answer there isn't theirs to give.
    pub fn delete_event(&mut self, uid: &str, occurrence: Option<i64>, notify: bool) -> CmdResult {
        let found = self.find_event(uid).map(|(a, e)| (a.to_string(), e.calendar.clone(), e.event.uid.clone()));
        let (account, calendar, real) = match (found, occurrence) {
            (Some(f), _) => f,
            (None, Some(at)) => self.lone_occurrence(uid, at).ok_or_else(|| self.no_event(uid))?,
            (None, None) => return Err(self.no_event(uid)),
        };
        let kept = self.find_event(&real).map(|(_, e)| e);
        if let Some(refused) = self.read_only_refusal(&account, &calendar).or_else(|| kept.and_then(|e| self.withheld_refusal(&account, e))) {
            return Err(refused);
        }
        let guests = self.find_event(&real).is_some_and(|(a, e)| self.guests_copy(a, e));
        let others = guests || self.find_event(&real).is_some_and(|(a, e)| self.organized_by_other(a, &e.event));
        let quiet = !notify || !self.calendar_is_mine(&account, &calendar);
        // A meeting the user organizes, on Exchange: the server tells its guests it's off as it
        // deletes it, under the meeting's own UID (`event.delete` mails nothing then); asked to
        // tell no one, it doesn't.
        let tell =
            notify && !guests && self.server_tells_guests(&account) && self.find_event(&real).is_some_and(|(a, e)| self.organizes_in(a, &e.event));
        let synced = self.account(&account).is_some_and(|a| !a.is_local());
        let p = self.pim_mut(&account);
        let here = |e: &StoredEvent| e.calendar == calendar && e.event.uid == real;
        let mut remote = false;
        match occurrence {
            Some(at) if p.events.iter().any(|e| here(e) && e.event.rrule.is_some()) => {
                // One occurrence: an exception on the rule, and any changed instance goes. One
                // that is an item of its own on the server (not the series') is deleted there
                // too, once (adapted from upstream 2c4e820a).
                let master_href = p.events.iter().find(|e| here(e) && e.event.recurrence_id.is_none()).map(|e| e.href.clone()).unwrap_or_default();
                let own: Vec<StoredEvent> = p
                    .events
                    .iter()
                    .filter(|e| here(e) && e.event.recurrence_id == Some(at) && !e.href.is_empty() && e.href != master_href)
                    .cloned()
                    .collect();
                for g in &own {
                    if !p.deleted.iter().any(|t| t.href == g.href) {
                        p.deleted.push(Tombstone {
                            href: g.href.clone(),
                            etag: g.etag.clone(),
                            calendar: g.calendar.clone(),
                            notify: tell,
                            quiet,
                            card: None,
                        });
                    }
                    remote = true;
                }
                p.events.retain(|e| !(here(e) && e.event.recurrence_id == Some(at)));
                if let Some(m) = p.events.iter_mut().find(|e| here(e) && e.event.recurrence_id.is_none()) {
                    m.changing();
                    if !m.event.exdates.contains(&at) {
                        m.event.exdates.push(at);
                    }
                    if !others {
                        m.event.sequence = m.event.sequence.saturating_add(1);
                    }
                    remote = m.calendar != LOCAL;
                    m.changed_here(remote);
                    if quiet && others && remote {
                        written_quietly(p, &calendar, &real);
                    }
                    // Its guests told by the server as it deletes the occurrence, once the
                    // series' change goes: a cancellation mailed from here was a message with a
                    // file their calendars didn't take in.
                    if tell && remote && !p.cancel_occurrences.iter().any(|(u, t)| *u == real && *t == at) {
                        if p.cancel_occurrences.len() >= MAX_HELD {
                            p.cancel_occurrences.remove(0);
                        }
                        p.cancel_occurrences.push((real.clone(), at));
                    }
                }
            }
            _ => {
                let gone: Vec<StoredEvent> = p.events.iter().filter(|e| here(e)).cloned().collect();
                for g in &gone {
                    if !g.href.is_empty() {
                        remote = true;
                        // An item the series and a moved occurrence share goes once.
                        if !p.deleted.iter().any(|t| t.href == g.href) {
                            p.deleted.push(Tombstone {
                                href: g.href.clone(),
                                etag: g.etag.clone(),
                                calendar: g.calendar.clone(),
                                notify: tell,
                                quiet,
                                card: None,
                            });
                        }
                    } else if synced {
                        // Not on the server as far as this computer knows, but a sync may be
                        // making it there now (made, then deleted at once), and its result would
                        // bring it back: held until a result says where it was made.
                        hold_unsent(p, g, tell, quiet);
                    }
                }
                p.events.retain(|e| !here(e));
            }
        }
        self.after_pim_change(&account, remote);
        Ok(serde_json::json!({"deleted": real}))
    }

    /// Take the meeting `uid`, called off by its organizer, out of the calendar (what
    /// [`Session::cancelled_part`] says of it), here and on the server, no one told. From the user's
    /// own calendar, its cancellation and its invitations in the Inbox go to Deleted Items, as
    /// when it's removed from the cancellation (`Prefs::tidy_answered_invites`).
    pub(crate) fn remove_cancelled(&mut self, uid: &str, occurrence: Option<i64>) -> CmdResult {
        let Some(part) = self.cancelled_part(uid, occurrence) else {
            if self.find_event(uid).is_none() {
                return Err(self.no_event(uid));
            }
            return Err(CmdError::Disabled("only a meeting its organizer cancelled is removed from the calendar: delete this one".into()));
        };
        let found = self.find_event(uid).map(|(a, e)| (a.to_string(), e.calendar.clone(), e.event.uid.clone()));
        let copy = found.or_else(|| self.lone_occurrence(uid, part?)).filter(|(account, calendar, _)| self.calendar_is_mine(account, calendar));
        let gone: Vec<CalEvent> = copy
            .as_ref()
            .and_then(|(account, calendar, real)| Some((self.pim.get(account)?, calendar, real)))
            .map(|(p, calendar, real)| {
                let taken = |e: &&StoredEvent| &e.calendar == calendar && &e.event.uid == real && (part.is_none() || e.event.recurrence_id == part);
                p.events.iter().filter(taken).map(|e| e.event.clone()).collect()
            })
            .unwrap_or_default();
        let r = self.delete_event(uid, part, false)?;
        let only = part.map(|at| vec![at]);
        let moved =
            copy.map_or(0, |(account, _, real)| self.tidy_meeting_mail(&account, &real, &["REQUEST", "CANCEL"], only.as_deref(), &gone, None));
        Ok(serde_json::json!({"removed": r["deleted"], "occurrence": part, "moved": moved}))
    }

    /// What removing the meeting `uid`, called off by its organizer, takes out of the calendar
    /// (`occurrence`: the occurrence the user is on): the whole meeting when it was called off
    /// (`Some(None)`), else that occurrence when it alone was (`Some(Some(at))`); `None` when it
    /// wasn't called off, or isn't here. As [`Session::find_event`] finds it (the calendar a
    /// command names first).
    pub fn cancelled_part(&self, uid: &str, occurrence: Option<i64>) -> Option<Option<i64>> {
        self.cancelled_part_of("", "", uid, occurrence)
    }

    /// [`Session::cancelled_part`] of the copy in `calendar` of `account` ([`Session::find_event_copy`]).
    pub fn cancelled_part_of(&self, account: &str, calendar: &str, uid: &str, occurrence: Option<i64>) -> Option<Option<i64>> {
        let off = |e: &CalEvent| e.status.eq_ignore_ascii_case("CANCELLED");
        let (account, calendar, real) = match self.find_event_copy(account, calendar, uid) {
            Some((a, e)) => (a.to_string(), e.calendar.clone(), e.event.uid.clone()),
            None => self.lone_occurrence(uid, occurrence?)?,
        };
        let p = self.pim.get(&account)?;
        let mut parts = p.events.iter().filter(|e| e.calendar == calendar && e.event.uid == real).map(|e| &e.event);
        if parts.clone().any(|e| e.recurrence_id.is_none() && off(e)) {
            return Some(None);
        }
        let at = occurrence?;
        parts.any(|e| e.recurrence_id == Some(at) && off(e)).then_some(Some(at))
    }

    /// An occurrence changed on its own whose series is in no calendar of the account any more
    /// (`at`: its place in the series): its account, calendar and UID. Kept as Exchange
    /// read it then, the series is now its single appointments: the change could never be
    /// sent, nor the occurrence deleted.
    pub(super) fn lone_occurrence(&self, uid: &str, at: i64) -> Option<(String, String, String)> {
        self.pim.iter().find_map(|(account, p)| {
            let e = p.events.iter().find(|e| e.event.uid == uid && e.event.recurrence_id == Some(at) && p.owns(&e.calendar))?;
            let series = p.events.iter().any(|m| m.calendar == e.calendar && m.event.uid == e.event.uid && m.event.recurrence_id.is_none());
            (!series).then(|| (account.clone(), e.calendar.clone(), e.event.uid.clone()))
        })
    }

    /// After a sync: occurrences changed here whose series the server no longer has (deleted,
    /// or read since as single appointments) are let go, and the user told once — sent again
    /// at every sync, each was refused with "the series isn't on the server yet", forever.
    /// (A calendar subscribed to by its link never goes to the server: an occurrence it
    /// publishes without its series stays.)
    pub(super) fn drop_lone_occurrences(&mut self, account: &str) {
        let Some(p) = self.pim.get_mut(account) else { return };
        let lone = |e: &StoredEvent, all: &[StoredEvent]| {
            e.event.recurrence_id.is_some()
                && e.href.is_empty()
                && e.calendar != LOCAL
                && !quatrelle_model::pim::is_web_calendar(&e.calendar)
                && !all.iter().any(|m| m.calendar == e.calendar && m.event.uid == e.event.uid && m.event.recurrence_id.is_none())
        };
        let gone: Vec<String> = p.events.iter().filter(|e| lone(e, &p.events)).map(|e| e.event.summary.clone()).collect();
        if gone.is_empty() {
            return;
        }
        let all = p.events.clone();
        p.events.retain(|e| !lone(e, &all));
        for what in gone {
            self.notice_with(
                "{event}: a change to one occurrence couldn't be sent: its series is no longer on the server",
                &[("event", &what)],
                true,
            );
        }
    }
}

/// The series `uid` of `calendar`, someone else's, is to be written again without an occurrence,
/// its organizer told nothing: a calendar server that schedules is asked so (`Schedule-Reply: F`,
/// RFC 6638 §8.1) and leaves the user's copy to Quatrelle from then on, as an answer kept quiet
/// does; another occurrence's answer still to be told goes by mail, as the server won't.
pub(crate) fn written_quietly(p: &mut Pim, calendar: &str, uid: &str) {
    if !p.auto_schedule {
        return;
    }
    let Some(m) = p.events.iter_mut().find(|e| e.calendar == calendar && e.event.uid == uid && e.event.recurrence_id.is_none()) else { return };
    m.reply.quiet = true;
    if !p.guest_copies.iter().any(|u| u == uid) {
        p.guest_copies.push(uid.to_string());
    }
    for n in p.notices.iter_mut().filter(|n| n.uid == uid && n.method == "REPLY") {
        n.by_mail = true;
    }
}

/// An appointment deleted here with no item on the server, held ([`Pim::held`]): once, at most
/// [`MAX_HELD`] of them (the oldest go first).
/// A copy with no item on the server, in a calendar of the server's, held; one on this computer
/// or in a calendar subscribed to by its link is never sent, and goes without a trace. `notify`:
/// the server is to tell its guests it's off ([`Tombstone::notify`]); `quiet`: to tell its
/// organizer nothing ([`Tombstone::quiet`]).
pub(crate) fn hold_unsent(p: &mut Pim, e: &StoredEvent, notify: bool, quiet: bool) {
    if e.calendar != LOCAL && !quatrelle_model::pim::is_web_calendar(&e.calendar) {
        hold(p, e, notify, quiet);
    }
}

fn hold(p: &mut Pim, e: &StoredEvent, notify: bool, quiet: bool) {
    let (uid, recurrence_id) = (&e.event.uid, e.event.recurrence_id);
    hold_item(&mut p.held, HeldDeletion { uid: uid.clone(), recurrence_id, kind: HeldKind::Event, notify, quiet, book: String::new() });
}

/// A task or note deleted here with no item on the server ([`Pim::held`]).
pub(super) fn hold_other(held: &mut Vec<HeldDeletion>, kind: HeldKind, uid: &str) {
    hold_item(held, HeldDeletion { uid: uid.to_string(), kind, ..Default::default() });
}

/// The contact `uid` of `book`, deleted here with no item on the server ([`Pim::held`]).
pub(super) fn hold_card(held: &mut Vec<HeldDeletion>, book: &str, uid: &str) {
    hold_item(held, HeldDeletion { uid: uid.to_string(), kind: HeldKind::Card, book: book.to_string(), ..Default::default() });
}

fn hold_item(held: &mut Vec<HeldDeletion>, h: HeldDeletion) {
    if !held.contains(&h) {
        held.push(h);
    }
    let over = held.len().saturating_sub(MAX_HELD);
    held.drain(..over);
}

/// What a sync made on the server that was deleted here meanwhile ([`Pim::held`]): deleted
/// there as anything deleted here, now that the server says where it is, and that sync's
/// copy of it not taken in. One made here again since under the same UID (no item yet, or
/// that one) is what the server made: it stays, and takes its item as usual. The places in
/// `made` of those deleted.
pub(super) fn settle_held(p: &mut Pim, made: &[StoredEvent]) -> Vec<usize> {
    let mut deleted = Vec::new();
    for (at, x) in made.iter().enumerate() {
        let same = |uid: &str, rid: Option<i64>| uid == x.event.uid && rid == x.event.recurrence_id;
        // (Made where the server didn't say: still held.)
        let Some(h) = p.held.iter().position(|h| h.kind.is_event() && same(&h.uid, h.recurrence_id)).filter(|_| !x.href.is_empty()) else { continue };
        let HeldDeletion { notify, quiet, .. } = p.held.remove(h);
        if p.events.iter().any(|e| same(&e.event.uid, e.event.recurrence_id) && (e.href.is_empty() || e.href == x.href)) {
            continue;
        }
        if !p.deleted.iter().any(|t| t.href == x.href) {
            p.deleted.push(Tombstone { href: x.href.clone(), etag: x.etag.clone(), calendar: x.calendar.clone(), notify, quiet, card: None });
        }
        deleted.push(at);
    }
    deleted
}

/// What a sync made on the server that was a task or note deleted here meanwhile
/// ([`Pim::held`]): deleted there as anything deleted here, now that the server says where it is
/// (`made`: each one's name here, its item and its version there). Made here again since under
/// the same name (no item yet, or that one), it stays. The places in `made` of those deleted.
pub(super) fn settle_held_other<'a>(p: &mut Pim, kind: HeldKind, made: impl Iterator<Item = (&'a str, &'a str, &'a str)>) -> Vec<usize> {
    let mut deleted = Vec::new();
    for (at, (uid, href, etag)) in made.enumerate() {
        // (Made where the server didn't say: still held.)
        let Some(h) = p.held.iter().position(|h| h.kind == kind && h.uid == uid).filter(|_| !href.is_empty()) else { continue };
        p.held.remove(h);
        let again = match kind {
            HeldKind::Task => p.tasks.iter().any(|t| t.task.uid == uid && (t.href.is_empty() || t.href == href)),
            HeldKind::Note => p.notes.iter().any(|n| n.note.uid == uid && (n.href.is_empty() || n.href == href)),
            HeldKind::Card | HeldKind::Event => false,
        };
        if again {
            continue;
        }
        if !p.deleted.iter().any(|t| t.href == href) {
            p.deleted.push(Tombstone { href: href.to_string(), etag: etag.to_string(), ..Default::default() });
        }
        deleted.push(at);
    }
    deleted
}

/// The contact `c`, deleted here, to delete on its server: as the server last had it, when that's
/// known.
pub(super) fn card_to_delete(p: &Pim, c: &StoredCard) -> Tombstone {
    let theirs = if c.dirty { p.card_bases.get(&c.href).map(|b| &b.card) } else { Some(&c.card) };
    match theirs {
        Some(card) => Tombstone::of_card(&c.href, &c.etag, card),
        None => Tombstone { href: c.href.clone(), etag: c.etag.clone(), ..Default::default() },
    }
}

/// [`settle_held_other`] for the new contacts a sync made (`sync`'s, those it changed aside): the
/// one deleted is that of the address book it was made in, or, moved before it was deleted, the
/// only one of its uid there was to make. Another of that uid still to be made in another book
/// takes nothing of it.
pub(super) fn settle_held_cards(p: &mut Pim, sync: &DavSync) -> Vec<usize> {
    let mut deleted = Vec::new();
    for (at, x) in sync.pushed_cards.iter().enumerate() {
        let new = sync.cards_from.get(&x.href).is_some_and(String::is_empty);
        // (Made where the server didn't say: still held.)
        if !new || x.href.is_empty() {
            continue;
        }
        let uid = x.card.uid.as_str();
        let held = |of: &dyn Fn(&HeldDeletion) -> bool| p.held.iter().position(|h| h.kind == HeldKind::Card && h.uid == uid && of(h));
        let new_here = |c: &StoredCard| c.card.uid == uid && unmade(c);
        // The one deleted in that book; or one moved before it was deleted, when nobody of that uid
        // is still to be made that this can be, nor did this sync make the one deleted.
        let mine = p.cards.iter().any(|c| new_here(c) && (c.book == x.book || !made_by(sync, c)));
        let elsewhere = |h: &HeldDeletion| !mine && !made_in(sync, uid, &h.book);
        let Some(h) = held(&|h| h.book == x.book).or_else(|| held(&elsewhere)) else { continue };
        // Made here again since under the same name, in its place: it's what the server made.
        let again = p.cards.iter().any(|c| c.href == x.href || new_here(c) && c.book == x.book);
        p.held.remove(h);
        if !again {
            bury(p, x);
            deleted.push(at);
        }
    }
    deleted
}

/// Whether `c` is still to be made on its server.
pub(super) fn unmade(c: &StoredCard) -> bool {
    c.href.is_empty() && !is_local_book(&c.book)
}

/// Whether `sync` made the new contact `c`, where it is.
pub(super) fn made_by(sync: &DavSync, c: &StoredCard) -> bool {
    made_in(sync, &c.card.uid, &c.book)
}

/// Whether `sync` made a new contact `uid` in `book`.
fn made_in(sync: &DavSync, uid: &str, book: &str) -> bool {
    let new = |x: &StoredCard| sync.cards_from.get(&x.href).is_some_and(String::is_empty);
    sync.pushed_cards.iter().any(|x| x.card.uid == uid && x.book == book && new(x))
}

/// The contact `x`, as a sync just stored it, was deleted here, or moved to another account, while
/// it was sent from the item `from`: what waits to be deleted is what the sync left on the server,
/// as it left it. (A new one deleted: [`settle_held_cards`].)
pub(super) fn sent_and_gone(p: &mut Pim, x: &StoredCard, from: &str) {
    // Known by the item it's stored as: where it was, or said already by another sync's answer.
    let mut known = p.deleted.iter().any(|t| t.href == x.href);
    if known {
        bury(p, x);
    }
    for m in p.moves_out.iter_mut().filter(|m| m.was.href == x.href) {
        stored_as(&mut m.was, x);
        known = true;
    }
    if known || from.is_empty() || from == x.href {
        return;
    }
    // Moved to another account: its original is where the sync put it; the one it left (CardDAV
    // makes a contact moved anew, Exchange moves its item) needn't wait for the copy.
    if let Some(m) = p.moves_out.iter_mut().find(|m| m.was.href == from) {
        let left = std::mem::replace(&mut m.was, Tombstone::of_card(&x.href, &x.etag, &x.card));
        if !from.starts_with("contact:") && !p.deleted.iter().any(|t| t.href == left.href) {
            p.deleted.push(left);
        }
    } else if p.deleted.iter().any(|t| t.href == from) {
        bury(p, x);
    }
}

/// `x`, as the server has it now, to delete there.
fn bury(p: &mut Pim, x: &StoredCard) {
    match p.deleted.iter_mut().find(|t| t.href == x.href) {
        Some(t) => stored_as(t, x),
        None => p.deleted.push(Tombstone::of_card(&x.href, &x.etag, &x.card)),
    }
}

/// `t` as the server has it since it stored `x`.
fn stored_as(t: &mut Tombstone, x: &StoredCard) {
    if !x.etag.is_empty() {
        t.etag.clone_from(&x.etag);
    }
    t.card = Some(quatrelle_model::pim::books::card_print(&x.card));
}
