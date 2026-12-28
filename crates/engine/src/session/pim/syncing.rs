// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What a CalDAV / CardDAV (or Exchange) sync found, merged into an account's calendars and
//! address books: changes made here since stay (and go to the server next time); everything else
//! follows the server.
//!
//! Saved, and the address book worked out again, only when something changed. While the
//! calendar is shown, other people's appointments are in memory (25,000 in a large
//! organisation), and a sync that found nothing new, every minute or two, wrote them all again,
//! compressed, on the window's thread; each appointment it read was looked for through all of
//! them, twice. The window answered late (27/10).

use std::collections::{HashMap, HashSet};

use quatrelle_model::pim::{HeldKind, is_local_book, is_web_calendar};

/// The most distinct DAV sync errors told per account per session; past it, the oldest fall out.
pub(crate) const DAV_ERRORS_SAID_MAX: usize = 32;

use super::*;

impl Session {
    /// Merge what a CalDAV / CardDAV sync found. Changes made here since stay (and go to the
    /// server next time); everything else follows the server.
    pub fn apply_dav(&mut self, account: &str, sync: &quatrelle_model::pim::DavSync) {
        self.read_while_parked(account, sync);
        // Found by a sync already on its way when the user removed the site: not kept, or it would
        // bring the site back. What wasn't found stays to look for.
        let caldav_kept = !self.home_withdrawn(account, sync.caldav_home.as_deref());
        let carddav_kept = !self.home_withdrawn(account, sync.carddav_home.as_deref());
        let now = self.clock.now;
        let groups_were = self.group_versions(account);
        let p = self.pim_mut(account);
        // As it was, to tell whether the sync changed anything: the appointments by their digest,
        // the rest as it is.
        let events_were = events_digest(&p.events);
        let events = std::mem::take(&mut p.events);
        let was = p.clone();
        p.events = events;
        // Answers the server refused again (one refused once is sent again) are let go before its
        // copies are weighed: the meeting is then read back as the server keeps it (unanswered)
        // at once, not shown answered until the next sync.
        self.drop_refused_answers(account, sync);
        let p = self.pim_mut(account);
        if caldav_kept {
            p.caldav_home = sync.caldav_home.clone().or_else(|| Some(String::new()));
            // Whether its server sends meeting messages itself; not known this time, what was
            // known stays (see `invite::notices`).
            if let Some(schedules) = sync.auto_schedule {
                p.auto_schedule = schedules;
            }
        }
        if carddav_kept {
            p.carddav_home = sync.carddav_home.clone().or_else(|| Some(String::new()));
        }
        if caldav_kept && carddav_kept {
            p.dav_checked = Some(sync.checked);
            // Not unset by an Exchange's sync, which has no homes to check.
            if sync.homes_checked {
                p.dav_homes_checked = true;
            }
        }
        if sync.looked {
            p.dav_untrusted.clone_from(&sync.untrusted);
        }
        p.deleted.retain(|t| !sync.deleted.contains(&t.href));
        // Made by this sync, deleted here meanwhile: deleted there by the next one, as anything
        // deleted here, and what this one read of them not taken in (`merge_events`).
        let buried = deleting::settle_held(p, &sync.pushed_events);
        // Reminder answers the server took (one given again meanwhile still waits).
        p.reminder_answers.retain(|a| !sync.answered.contains(a));
        // Dropped, the server no longer having them: a copy of each is kept (below).
        let mut gone = conflicts::drop_gone_events(p, &sync.gone_events, now);
        gone.extend(conflicts::drop_gone_tasks(p, &sync.gone_tasks, now));
        gone.extend(conflicts::set_aside_tasks(p, &sync.tasks_set_aside, now));
        // Changes the server's copy won over: set aside (a copy kept, below), and the meeting
        // messages that waited for them not sent with the server's copy.
        let (set_aside, unsent) = conflicts::set_aside_events(p, &sync.set_aside, now);
        gone.extend(set_aside);
        // Contacts the server no longer has, or whose change its copy won over: gone here too, or
        // no longer to send, the server's copy read in this sync in their place (a copy of each
        // kept, below).
        gone.extend(conflicts::drop_gone_cards(p, &sync.gone_cards));
        gone.extend(conflicts::set_aside_cards(p, sync));
        // Guests' copies answered over the server's own: the server takes the answer to the
        // organizer, so it isn't mailed from here as well.
        if !sync.servers_copies.is_empty() {
            p.guest_copies.retain(|u| !sync.servers_copies.contains(u));
            for n in p.notices.iter_mut().filter(|n| n.method == "REPLY" && sync.servers_copies.contains(&n.uid)) {
                // But for the user's own words, which no server carries.
                n.by_mail = !n.note.is_empty();
            }
        }
        // A change the server refused for good (a field it won't let be set, issue #312): not sent
        // again, and the server's copy, read in this sync, comes back in its place. A changed
        // occurrence made here that the server never stored has no copy to come back: it goes,
        // else it stayed, as if stored, for good. Only the one refused: the series and its other
        // occurrences share its UID, and a change of theirs that failed otherwise goes again; so
        // do the user's own copy of a meeting and a colleague's, each in its calendar.
        if !sync.refused_changes.is_empty() {
            let refused: Vec<bool> = p.events.iter().map(|e| sync.refused_changes.iter().any(|r| r.names(e, &p.events))).collect();
            for (e, _) in p.events.iter_mut().zip(&refused).filter(|(_, r)| **r) {
                e.dirty = false;
                e.notify = false;
            }
            let mut at = 0;
            p.events.retain(|e| {
                let refused = refused.get(at).copied().unwrap_or(false);
                at += 1;
                !(refused
                    && e.href.is_empty()
                    && e.event.recurrence_id.is_some()
                    && e.calendar != quatrelle_model::pim::LOCAL
                    && !quatrelle_model::pim::is_web_calendar(&e.calendar))
            });
        }
        // What was stored: its address and version, and no longer to send (unless it changed
        // again meanwhile).
        for (at, x) in sync.pushed_events.iter().enumerate() {
            if buried.contains(&at) {
                continue;
            }
            // Moved and then deleted here while this sync stored the move (issue #317): the
            // deletion goes with the version just stored; the one before would be refused.
            if !x.etag.is_empty() {
                for t in p.deleted.iter_mut().filter(|t| t.href == x.href) {
                    t.etag.clone_from(&x.etag);
                }
            }
            // Its copy in the calendar it was stored in when there's one: a colleague's calendar
            // opened here has its own copy of a meeting, which stays theirs; else the one not
            // stored before, or stored under that item.
            let this = |e: &StoredEvent| e.event.uid == x.event.uid && e.event.recurrence_id == x.event.recurrence_id;
            let same_calendar = p.events.iter().any(|e| this(e) && e.calendar == x.calendar);
            let stored = |e: &StoredEvent| this(e) && if same_calendar { e.calendar == x.calendar } else { e.href.is_empty() || e.href == x.href };
            for e in p.events.iter_mut().filter(|e| stored(e)) {
                e.href = x.href.clone();
                e.etag = x.etag.clone();
                // Stored in another calendar (a new event goes to the server's default one).
                e.calendar = x.calendar.clone();
                // Whether the copy stored leaves the meeting's messages to Quatrelle, as the
                // server now has it.
                e.event.client_scheduled = x.event.client_scheduled;
                // Stored without the change to its guests: that's still to go, its guests told
                // then, from what the server has now.
                let waits = sync.guests_waiting.contains(&x.href);
                e.dirty &= waits || e.event != x.event;
                e.guests_wait = if waits { x.guests_wait } else { Default::default() };
                // Changed again meanwhile: from what was just stored.
                e.was = if waits { x.was.clone() } else { e.dirty.then(|| Box::new(x.event.clone())) };
                // An answer kept quiet: the server has it.
                if !e.dirty {
                    e.reply = Default::default();
                }
                // The server told the guests with that change; a later change asks again.
                e.notify &= e.dirty;
                // A copy sent without the Teams meeting's id took its property off (or the server
                // never had that id): nothing more to take off. One sent with it took nothing
                // off: a removal made since still waits to go.
                e.teams_meeting_taken_off &= x.event.teams_meeting_id.is_some();
                // The same for a Talk link: sent without it, written empty; sent with it, a
                // removal made since still waits.
                e.talk_link_taken_off &= x.event.talk_link.is_some();
            }
        }
        // A series just stored that the server names by a uid of its own: its changed occurrences
        // still to send go under that uid (adapted from upstream 00b1194c).
        let renamed = occurrences_follow(p, sync);
        // Occurrences to cancel with their series' change: done once the series is on the server
        // (one the server refused stays there, and was said); the series gone, nothing to do.
        if !p.cancel_occurrences.is_empty() {
            let waiting: HashSet<String> =
                p.events.iter().filter(|e| e.dirty && e.event.recurrence_id.is_none()).map(|e| e.event.uid.clone()).collect();
            p.cancel_occurrences.retain(|(uid, _)| waiting.contains(uid));
        }
        // Notes stored on the server: their item there, and no longer to send. One whose size
        // the server refused has the server's size back (none).
        let buried_notes =
            deleting::settle_held_other(p, HeldKind::Note, sync.pushed_notes.iter().map(|x| (x.note.uid.as_str(), x.href.as_str(), x.etag.as_str())));
        for (at, x) in sync.pushed_notes.iter().enumerate() {
            if buried_notes.contains(&at) {
                continue;
            }
            let sized = !sync.notes_size_refused.contains(&x.note.uid);
            for n in p.notes.iter_mut().filter(|n| n.note.uid == x.note.uid) {
                n.href = x.href.clone();
                n.etag = x.etag.clone();
                if !sized {
                    (n.note.width, n.note.height) = (x.note.width, x.note.height);
                }
                n.dirty &= n.note != x.note;
            }
        }
        // The server's notes, by their item there; those changed here (and those never sent)
        // stay.
        if let Some(server) = &sync.notes {
            // The state they were read up to, kept with them.
            p.notes_state.clone_from(&sync.notes_state);
            // A note keeps the name it has here when the server's copy takes its place (the
            // server names a note by its item, which changes each time the note is sent): its
            // open window and the selection follow it by that name.
            let names: std::collections::HashMap<String, String> =
                p.notes.iter().filter(|n| !n.href.is_empty()).map(|n| (n.href.clone(), n.note.uid.clone())).collect();
            p.notes.retain(|n| n.dirty || n.href.is_empty());
            for x in server {
                // Deleted here, the server not told yet (offline): it stays deleted.
                let deleting = p.deleted.iter().any(|d| d.href == x.href);
                if !deleting && !p.notes.iter().any(|n| !n.href.is_empty() && n.href == x.href) {
                    let mut x = x.clone();
                    if let Some(name) = names.get(&x.href) {
                        x.note.uid.clone_from(name);
                    }
                    p.notes.push(x);
                }
            }
        }
        let buried_tasks = tasks::merge_tasks(p, sync);
        let buried_cards = deleting::settle_held_cards(p, sync);
        for (at, x) in sync.pushed_cards.iter().enumerate() {
            if buried_cards.contains(&at) {
                continue;
            }
            // Its server kept only its first instant-messaging address: the card holds what it
            // kept, not to send again (unless they were changed here since).
            let from = sync.cards_from.get(&x.href).map_or(x.href.as_str(), String::as_str);
            let Some(sent) = sent_from(p, sync, x, from) else {
                deleting::sent_and_gone(p, x, from);
                continue;
            };
            if sync.ims_kept_first.contains(&x.card.uid)
                && let Some(c) = p.cards.get_mut(sent).filter(|c| c.card.ims.starts_with(&x.card.ims))
            {
                c.card.ims.clone_from(&x.card.ims);
            }
            pushed_card(p, sent, x);
        }
        // An item a contact here has isn't one to delete: it was left once, and made again there.
        if !sync.pushed_cards.is_empty() && !p.deleted.is_empty() {
            let here: HashSet<&str> = p.cards.iter().map(|c| c.href.as_str()).filter(|h| !h.is_empty()).collect();
            p.deleted.retain(|t| !here.contains(t.href.as_str()));
        }
        let mut refiled = 0;
        if let Some(server) = &sync.calendars {
            // The calendar on this computer goes once the server has calendars, unless it holds
            // events (they stay there).
            let keep_local = server.is_empty() || p.events.iter().any(|e| e.calendar == LOCAL);
            let mut list: Vec<quatrelle_model::pim::CalendarInfo> = server.clone();
            if keep_local && let Some(l) = p.calendars.iter().find(|c| c.id == LOCAL) {
                list.push(l.clone());
            }
            // Only some looked at (this account's own, or a calendar just ticked): the others
            // stay, with their events, where the side pane lists them.
            if sync.partial {
                let mut merged: Vec<quatrelle_model::pim::CalendarInfo> = p
                    .calendars
                    .iter()
                    .filter(|c| c.id != LOCAL || list.iter().any(|x| x.id == LOCAL))
                    .map(|c| list.iter().find(|x| x.id == c.id).cloned().unwrap_or_else(|| c.clone()))
                    .collect();
                for x in list {
                    if !merged.iter().any(|m| m.id == x.id) {
                        merged.push(x);
                    }
                }
                list = merged;
            }
            // Calendars subscribed to by their links aren't the server's: they stay (issue #7).
            let web: Vec<_> = p.calendars.iter().filter(|c| is_web_calendar(&c.id) && !list.iter().any(|x| x.id == c.id)).cloned().collect();
            list.extend(web);
            // A calendar the server lists no more (deleted elsewhere): what was made here in it
            // and never sent goes to the account's main calendar, to be made there.
            if !sync.partial {
                refiled = refile_unsent(p, &list);
            }
            let listed: HashSet<&str> = list.iter().map(|c| c.id.as_str()).collect();
            p.events.retain(|e| e.calendar == LOCAL || listed.contains(e.calendar.as_str()) || e.dirty);
            merge_events(p, sync, &renamed);
            p.calendars = list;
        }
        if let Some(my) = &sync.my_calendar_group {
            p.my_calendar_group = my.clone();
        }
        if let Some(own) = &sync.own_calendar_groups {
            p.own_calendar_groups = own.clone();
        }
        if let Some(fixed) = &sync.read_only_calendar_groups {
            p.read_only_calendar_groups = fixed.clone();
        }
        self.note_new_calendars();
        if let Some(groups) = &sync.calendar_groups {
            self.take_calendar_groups(account, groups);
        }
        // Groups opened as someone's calendar: their people's instead (issue #320).
        if !sync.groups.is_empty() {
            self.open_found_groups(account, &sync.groups);
        }
        if refiled > 0 {
            log::info!("{account}: {refiled} appointments not yet sent moved to the main calendar, theirs gone from the server");
            self.notice("Appointments not yet sent went to the main calendar: the calendar they were in was deleted elsewhere", false);
        }
        let p = self.pim_mut(account);
        if let Some(server) = &sync.books {
            let keep_local = server.is_empty() || p.cards.iter().any(|c| c.book == LOCAL);
            let mut list: Vec<quatrelle_model::pim::BookInfo> = server.clone();
            if keep_local && let Some(l) = p.books.iter().find(|b| b.id == LOCAL) {
                list.push(l.clone());
            }
            // The other books made here stay: they're this computer's, not the server's.
            list.extend(p.books.iter().filter(|b| b.id != LOCAL && is_local_book(&b.id)).cloned());
            if sync.partial {
                let kept: Vec<_> = p.books.iter().filter(|b| !is_local_book(&b.id) && !list.iter().any(|x| x.id == b.id)).cloned().collect();
                list.extend(kept);
            }
            let listed: HashSet<&str> = list.iter().map(|b| b.id.as_str()).collect();
            p.cards.retain(|c| is_local_book(&c.book) || listed.contains(c.book.as_str()) || c.dirty);
            // One made here in a book the server no longer has goes to the account's main one, to
            // be made there (it would be refused there for good).
            if !sync.partial
                && let Some(main) = list.iter().find(|b| !b.read_only && !is_local_book(&b.id)).map(|b| b.id.clone())
            {
                for c in p.cards.iter_mut().filter(|c| c.dirty && c.href.is_empty() && !is_local_book(&c.book) && !listed.contains(c.book.as_str())) {
                    c.book.clone_from(&main);
                }
            }
            merge_cards(p, sync);
            p.books = list;
            if !sync.partial {
                p.cards_read_as = quatrelle_model::pim::CARDS_READ_AS;
            }
        }
        // What's kept of how the server had a contact goes once there's nothing more to send.
        let changed: HashSet<&str> = p.cards.iter().filter(|c| c.dirty).map(|c| c.href.as_str()).collect();
        p.card_bases.retain(|h, _| changed.contains(h.as_str()));
        // The changes to books the server did; those still waiting kept as made here.
        let flags = Session::books_after_sync(p, sync);
        // Other people's opened here: one closed meanwhile doesn't come back with a sync already on
        // its way; their tasks as read.
        let (books_open, tasks_open) = (p.shared_books.clone(), p.shared_tasks.clone());
        let open = |owner: Option<&str>, list: &[String]| owner.is_none_or(|e| list.iter().any(|o| o == e));
        p.books.retain(|b| open(quatrelle_model::pim::shared_book_owner(&b.id), &books_open));
        p.cards.retain(|c| open(quatrelle_model::pim::shared_book_owner(&c.book), &books_open));
        if let Some(tasks) = &sync.others_tasks {
            let theirs = |t: &&quatrelle_model::pim::StoredTask| {
                quatrelle_model::pim::shared_tasks_owner(&t.list).is_some_and(|e| tasks_open.iter().any(|o| o == e))
            };
            p.others_tasks = tasks.iter().filter(theirs).cloned().collect();
        }
        p.ensure_defaults();
        self.put_flags_back(account, flags);
        let p = self.pim_mut(account);
        // Kept by a version from before (see `Pim::version`): now as this one keeps them, once
        // nothing changed then waits to go.
        if p.version < quatrelle_model::pim::PIM_VERSION && !p.events.iter().any(|e| e.dirty && !e.href.is_empty()) {
            p.version = quatrelle_model::pim::PIM_VERSION;
        }
        self.drop_lone_occurrences(account);
        // Each distinct error is told once per account per session: a sync every minute or two
        // wouldn't repeat the same refusal each time. Bounded: past the cap, the oldest fall out.
        let mut fresh = Vec::new();
        {
            let said = self.dav_errors_said.entry(account.to_string()).or_default();
            for e in sync.errors.iter().take(3) {
                if !said.contains(e) {
                    if said.len() >= DAV_ERRORS_SAID_MAX {
                        said.pop_front();
                    }
                    said.push_back(e.clone());
                    fresh.push(e.clone());
                }
            }
        }
        for e in &fresh {
            // Of an appointment: in its own wording, which the interface has in its language.
            if let Some(w) = sync.warning_of(e) {
                self.notice_with(w.said.template(), &w.values(), true);
                continue;
            }
            // Of someone else's, opened here: with the account it was asked for with, which may
            // not be the one whose server knows them.
            if let Some((template, who, why)) = self.pim.get(account).and_then(|p| super::calendars::of_someone_elses(p, e)) {
                let email = self.account(account).map_or_else(|| account.to_string(), |a| a.config.email.clone());
                let values = [("who", who), ("account", email.as_str()), ("error", why)];
                self.notice_with(template, &values, true);
                continue;
            }
            self.notice_with("calendars, contacts and tasks: {error}", &[("error", e.as_str())], true);
        }
        let left_out = sync.pushed_cards.iter().filter(|x| sync.ims_kept_first.contains(&x.card.uid));
        for x in left_out.take(3) {
            self.notice_with("{name}: the server kept only the first IM address", &[("name", &x.card.display())], true);
        }
        for d in gone {
            self.keep_conflict(account, d);
        }
        for name in unsent {
            self.notice_with("{event}: the meeting message waiting for this change wasn't sent", &[("event", name.as_str())], true);
        }
        // Invitations the server answered (and what was changed around their answer, to send), and
        // copies of invitations to answer instead.
        if self.settle_answers(account, sync) {
            log::info!("{account}: invitations' answers, or changes made around them, to send");
            self.ask_pim_sync(account);
        }
        // Meeting messages waiting for a calendar server that schedules, sent once it has what
        // they're about (see `invite::notices`).
        self.after_dav_sync(account);
        // Saved only when something changed (when the server was last asked isn't a change, unless
        // the look stopped at a site to allow: the worker reads the saved time, and would look,
        // and ask, again at each sync rather than a day later), and the address book worked out
        // again only when the contacts did.
        let p = self.pim_mut(account);
        // How the server had an appointment goes with the change it was kept for.
        for e in p.events.iter_mut().filter(|e| !e.dirty) {
            e.was = None;
        }
        let events_changed = events_digest(&p.events) != events_were;
        let events = std::mem::take(&mut p.events);
        let checked = p.dav_checked;
        let contacts_changed = p.cards != was.cards || p.books != was.books;
        let rest_changed = *p != Pim { dav_checked: checked, ..was } || sync.untrusted.is_some();
        p.events = events;
        if contacts_changed {
            self.save_pim(account);
        } else if events_changed || rest_changed {
            self.write_pim(account);
        }
        if contacts_changed {
            self.forget_changed_groups(account, &groups_were);
            self.seen_groups_follow(account);
            self.forget_gone_photos();
        }
        let buried_all = buried.len() + buried_notes.len() + buried_tasks + buried_cards.len();
        if buried_all > 0 {
            log::info!("{account}: {buried_all} items made on the server as they were deleted here, to delete there");
            self.ask_pim_sync(account);
        }
        // Contacts moved here from another account: their originals go once their copies are made.
        self.settle_moves_out(account);
        // The occurrences that took a series' new uid go now, under it.
        if !renamed.is_empty() {
            log::info!("{account}: {} series named anew by the server, their changed occurrences to send", renamed.len());
            self.ask_pim_sync(account);
        }
        // Invitations that arrived before the calendars were found.
        self.place_waiting_invitations(account);
    }
}

/// Where the card that `x`, of the answer `sync`, was sent from is among those kept here: the one
/// that has the item it's stored as already (a second sync left before this one's answer was taken
/// in, and stored it again), or that of the item it was sent from (`from`), wherever it's moved
/// since; a new one (`from` empty), the one of its uid with no item yet, in the book it was made in
/// or moved from it since to another its server keeps. By its uid first: two that trade books each
/// have, for a moment, the item the other had. `None`: it's no longer here. Never another of its
/// uid: that one has an item of its own, or is still to be made.
fn sent_from(p: &Pim, sync: &quatrelle_model::pim::DavSync, x: &StoredCard, from: &str) -> Option<usize> {
    let at = |of: &dyn Fn(&StoredCard) -> bool| p.cards.iter().position(of);
    let uid = |c: &StoredCard| c.card.uid == x.card.uid;
    let has = |c: &StoredCard, href: &str| !href.is_empty() && c.href == href;
    // (A contact moved beside another of its uid has had one of its own since.)
    let known = at(&|c| uid(c) && has(c, &x.href))
        .or_else(|| at(&|c| uid(c) && has(c, from)))
        .or_else(|| at(&|c| has(c, from)))
        .or_else(|| at(&|c| has(c, &x.href)));
    if known.is_some() || !from.is_empty() {
        return known;
    }
    at(&|c| uid(c) && deleting::unmade(c) && c.book == x.book).or_else(|| at(&|c| uid(c) && deleting::unmade(c) && !deleting::made_by(sync, c)))
}

/// A card stored on the server (`x`, as it was sent, from the one at `sent` here): its item there
/// and version, the book it's in there, and no longer to send unless it changed again meanwhile.
/// Moved again here while that sync was on its way, it stays in the book it went to, to move next
/// time (a sync answering late never takes a move back). On CardDAV, a card moved is made in its
/// new book first: the copy in the old one is deleted now that it's there.
fn pushed_card(p: &mut Pim, sent: usize, x: &StoredCard) {
    // (Its book taken by another meanwhile, its item is that one's, with how the server had it.)
    let another = p.cards.get(sent).is_some_and(|c| !c.href.is_empty() && p.cards.iter().filter(|o| o.href == c.href).nth(1).is_some());
    let Some(c) = p.cards.get_mut(sent) else { return };
    let (was, etag) = (std::mem::replace(&mut c.href, x.href.clone()), std::mem::replace(&mut c.etag, x.etag.clone()));
    // As the server had it, where it was (what's here, when nothing waited to be sent).
    let base = match p.card_bases.get(&was) {
        Some(_) if !another => p.card_bases.remove(&was),
        Some(_) => None,
        None => (!c.dirty).then(|| quatrelle_model::pim::CardBase { book: c.book.clone(), card: c.card.clone() }),
    };
    let moved_since = c.book != x.book && p.books.iter().any(|b| b.id == c.book);
    if !moved_since {
        c.book.clone_from(&x.book);
    }
    c.dirty = (c.dirty && c.card != x.card) || moved_since;
    if c.dirty && !x.href.is_empty() {
        p.card_bases.insert(x.href.clone(), quatrelle_model::pim::CardBase { book: x.book.clone(), card: x.card.clone() });
        // Exchange knows it by its item's id, as every reading of the book names it: under
        // the uid given here, it would be there twice until it's sent again.
        if let Some(id) = x.href.strip_prefix("contact:") {
            c.card.uid = id.to_string();
        }
    }
    // A group Exchange took holds nothing more of its members: the server says them.
    if !c.dirty && c.href.starts_with("contact:") && c.card.is_group() {
        c.card.remove_members(|_| true);
    }
    let left = !was.is_empty() && was != x.href && !was.starts_with("contact:");
    if let Some(base) = base.filter(|b| left && b.book != x.book)
        && !p.deleted.iter().any(|t| t.href == was)
    {
        p.deleted.push(Tombstone::of_card(&was, &etag, &base.card));
    }
}

/// The appointments made here and never sent (no item on the server) filed in one of the
/// account's own calendars that `list` no longer has, moved to the account's main calendar there,
/// still to send. How many. One filed in someone else's calendar (opened by address, in a group,
/// not the account's) stays as it is: made the account's own, it would invite from the account.
/// So does every one when the server names no main calendar (CalDAV, JMAP): which are the
/// account's own can't be told then.
fn refile_unsent(p: &mut Pim, list: &[quatrelle_model::pim::CalendarInfo]) -> usize {
    let Some(main) = list.iter().find(|c| c.main).map(|c| c.id.clone()) else { return 0 };
    // The account's own calendars as they were listed before this sync, gone from it now.
    let gone: HashSet<String> = p
        .calendars
        .iter()
        .filter(|c| c.id != LOCAL && c.is_own() && c.group.is_empty())
        .filter(|c| !list.iter().any(|x| x.id == c.id))
        .map(|c| c.id.clone())
        .collect();
    let mut moved = 0;
    for e in p.events.iter_mut().filter(|e| e.dirty && e.href.is_empty() && gone.contains(&e.calendar)) {
        e.calendar.clone_from(&main);
        moved += 1;
    }
    moved
}

/// A digest of an account's appointments as kept, whatever their order: what a sync changes in
/// one (its item on the server, its version, its calendar) or what changed here (sent or not,
/// answered or not, its sequence).
fn events_digest(events: &[StoredEvent]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut sum: u64 = events.len() as u64;
    for e in events {
        let mut h = std::hash::DefaultHasher::new();
        (&e.calendar, &e.href, &e.etag, &e.event.uid, e.event.recurrence_id, e.event.sequence).hash(&mut h);
        (e.dirty, e.notify, &e.respond, e.proposed, &e.reply, e.changed_too, e.teams_meeting_taken_off, e.talk_link_taken_off).hash(&mut h);
        // (What it had goes with the change or is what was last stored: its version changes too.)
        e.was.is_some().hash(&mut h);
        sum = sum.wrapping_add(h.finish());
    }
    sum
}

/// The server's appointments of the calendars it read in place of those kept here: one gone
/// from the server goes, one changed here stays (by its address, or its UID for one never
/// sent), one the server has as it's kept here stays where it is, and the others come in. The
/// same item there (its address) and an appointment kept here that never went (no address) are
/// replaced. Two items may share a UID — some Exchange series arrive as separate items keeping
/// the series' UID — and each is kept, since the server's address tells them apart. One CalDAV
/// item holds a series and its moved occurrences: each is kept too. Each is found by an index,
/// not by a pass through them all.
fn merge_events(p: &mut Pim, sync: &quatrelle_model::pim::DavSync, renamed: &HashSet<String>) {
    type Key<'a> = (&'a str, Option<i64>);
    // The events the server sent, each under the uid kept here for it (see `as_kept`).
    let events = as_kept(&p.events, &sync.events);
    let synced: HashSet<&str> = sync.synced_calendars.iter().map(String::as_str).collect();
    let kept: HashSet<&str> = sync.kept.iter().map(String::as_str).collect();
    // Deleted here, the server not told yet (a sync read it before it went): it stays deleted.
    let deleting: HashSet<&str> = p.deleted.iter().map(|t| t.href.as_str()).filter(|h| !h.is_empty()).collect();
    // Read again (a whole calendar read): weighed against what came below, rather than taken out
    // and put back.
    let read: HashSet<Key<'_>> = events.iter().filter(|x| !x.href.is_empty()).map(|x| (x.href.as_str(), x.event.recurrence_id)).collect();
    p.events.retain(|e| {
        !synced.contains(e.calendar.as_str())
            || e.dirty
            || e.href.is_empty()
            || kept.contains(e.href.as_str())
            || read.contains(&(e.href.as_str(), e.event.recurrence_id))
    });
    let (gone, add) = {
        let mut edited_href: HashSet<&str> = HashSet::new();
        let mut edited_uid: HashSet<&str> = HashSet::new();
        let mut by_href: HashMap<Key<'_>, Vec<usize>> = HashMap::new();
        let mut unsent: HashMap<Key<'_>, Vec<usize>> = HashMap::new();
        for (i, e) in p.events.iter().enumerate() {
            if e.dirty {
                edited_href.insert(&e.href);
                // (An occurrence still to send whose series the server just named anew doesn't
                // hold that series back: it's the server's copy that comes in.)
                if e.href.is_empty() && !renamed.contains(&e.event.uid) {
                    edited_uid.insert(&e.event.uid);
                }
            } else if e.href.is_empty() && !is_web_calendar(&e.calendar) {
                // (One of a calendar subscribed to by its link never goes to the server: it
                // isn't replaced by the server's with the same UID.)
                unsent.entry((&e.event.uid, e.event.recurrence_id)).or_default().push(i);
            }
            by_href.entry((&e.href, e.event.recurrence_id)).or_default().push(i);
        }
        let mut gone: HashSet<usize> = HashSet::new();
        // What comes in, a later one with the same address (or UID, without one) in place of an
        // earlier one, as each replaced what came before it.
        let mut add: Vec<Option<&StoredEvent>> = Vec::new();
        let mut added_href: HashMap<Key<'_>, usize> = HashMap::new();
        let mut added_unsent: HashMap<Key<'_>, usize> = HashMap::new();
        for x in events.iter().filter(|x| synced.contains(x.calendar.as_str()) && !deleting.contains(x.href.as_str())) {
            if edited_href.contains(x.href.as_str()) || edited_uid.contains(x.event.uid.as_str()) {
                continue;
            }
            let rid = x.event.recurrence_id;
            let mut same: Vec<usize> = Vec::new();
            if !x.href.is_empty() {
                same.extend(by_href.get(&(x.href.as_str(), rid)).into_iter().flatten().copied());
                if let Some(slot) = added_href.remove(&(x.href.as_str(), rid)).and_then(|a| add.get_mut(a)) {
                    *slot = None;
                }
            }
            same.extend(unsent.get(&(x.event.uid.as_str(), rid)).into_iter().flatten().copied());
            same.retain(|i| !gone.contains(i));
            if let [one] = same.as_slice()
                && p.events.get(*one) == Some(x)
            {
                continue;
            }
            gone.extend(same);
            if x.href.is_empty() {
                if let Some(slot) = added_unsent.insert((x.event.uid.as_str(), rid), add.len()).and_then(|a| add.get_mut(a)) {
                    *slot = None;
                }
            } else {
                added_href.insert((x.href.as_str(), rid), add.len());
            }
            add.push(Some(x));
        }
        (gone, add.into_iter().flatten().cloned().collect::<Vec<StoredEvent>>())
    };
    if gone.is_empty() && add.is_empty() {
        return;
    }
    let mut i = 0usize;
    p.events.retain(|_| {
        i += 1;
        !gone.contains(&(i - 1))
    });
    p.events.extend(add);
}

/// The server's cards of the address books it read in place of those kept here: one gone from
/// the server goes, one changed here stays, one the server has as it's kept here stays where it
/// is, and the others take the place of the card of their UID in their book. That UID in another
/// book is another contact (RFC 6352 §5.1: it's its card's own in its address book alone): the last
/// one read took the first one's place, which was no longer shown. Each found by an index. An
/// Exchange contact's picture set here stays in its card while the item is as it was sent: the
/// server's card comes without it.
fn merge_cards(p: &mut Pim, sync: &quatrelle_model::pim::DavSync) {
    let synced: HashSet<&str> = sync.synced_books.iter().map(String::as_str).collect();
    let kept: HashSet<&str> = sync.kept.iter().map(String::as_str).collect();
    fn place(c: &StoredCard) -> (&str, &str) {
        (c.book.as_str(), c.card.uid.as_str())
    }
    let read: HashSet<(&str, &str)> = sync.cards.iter().map(place).collect();
    // Deleted here, the server not told yet (a sync read it before it went): it stays deleted;
    // so does one moved to another account, its original kept there until the copy is made.
    let deleting: HashSet<&str> =
        p.deleted.iter().map(|t| t.href.as_str()).chain(p.moves_out.iter().map(|m| m.was.href.as_str())).filter(|h| !h.is_empty()).collect();
    let pictures: HashMap<(String, String), quatrelle_model::vcard::Photo> = p
        .cards
        .iter()
        .filter(|c| !c.etag.is_empty() && c.href.starts_with("contact:"))
        .filter_map(|c| Some(((c.href.clone(), c.etag.clone()), c.card.photo.clone()?)))
        .collect();
    let pictured = |x: &StoredCard| {
        let photo = if pictures.is_empty() || x.card.photo.is_some() { None } else { pictures.get(&(x.href.clone(), x.etag.clone())).cloned() };
        photo.map(|photo| StoredCard { card: quatrelle_model::vcard::Card { photo: Some(photo), ..x.card.clone() }, ..x.clone() })
    };
    p.cards
        .retain(|c| !synced.contains(c.book.as_str()) || c.dirty || c.href.is_empty() || kept.contains(c.href.as_str()) || read.contains(&place(c)));
    let (gone, add) = {
        // Changed here: in its place, or by its item, moved here from the book it's still in there.
        let edited: HashSet<(&str, &str)> = p.cards.iter().filter(|c| c.dirty).map(place).collect();
        let edited_items: HashSet<&str> = p.cards.iter().filter(|c| c.dirty && !c.href.is_empty()).map(|c| c.href.as_str()).collect();
        let mut by_place: HashMap<(&str, &str), Vec<usize>> = HashMap::new();
        for (i, c) in p.cards.iter().enumerate() {
            by_place.entry(place(c)).or_default().push(i);
        }
        let mut gone: HashSet<usize> = HashSet::new();
        let mut add: Vec<Option<StoredCard>> = Vec::new();
        let mut added: HashMap<(&str, &str), usize> = HashMap::new();
        for book in &sync.synced_books {
            for x in sync.cards.iter().filter(|x| &x.book == book) {
                let at = place(x);
                if edited.contains(&at) || edited_items.contains(x.href.as_str()) || deleting.contains(x.href.as_str()) {
                    continue;
                }
                if let Some(slot) = added.remove(&at).and_then(|a| add.get_mut(a)) {
                    *slot = None;
                }
                let x = pictured(x).map_or(std::borrow::Cow::Borrowed(x), std::borrow::Cow::Owned);
                let same: Vec<usize> = by_place.get(&at).into_iter().flatten().copied().filter(|i| !gone.contains(i)).collect();
                if let [one] = same.as_slice()
                    && p.cards.get(*one) == Some(x.as_ref())
                {
                    continue;
                }
                gone.extend(same);
                added.insert(at, add.len());
                add.push(Some(x.into_owned()));
            }
        }
        (gone, add.into_iter().flatten().collect::<Vec<StoredCard>>())
    };
    if gone.is_empty() && add.is_empty() {
        return;
    }
    let mut i = 0usize;
    p.cards.retain(|_| {
        i += 1;
        !gone.contains(&(i - 1))
    });
    p.cards.extend(add);
}

/// The events a server sent, each under the uid kept here for it. A meeting's uid is kept as
/// its organizer wrote it, and a server stores it without the characters a line can't hold
/// (`ical::stored_uid`): its copy is that meeting's, not another one beside it, and an answer
/// still names the uid the organizer looks for. The local events are keyed by where they live
/// on the server (calendar and href), so only that resource's copy is renamed — another
/// resource holding the same stored uid, a real meeting beside an invitation to it, keeps
/// its own. Nearly always the server's, as they are.
fn as_kept<'a>(here: &[StoredEvent], server: &'a [StoredEvent]) -> std::borrow::Cow<'a, [StoredEvent]> {
    let odd = |uid: &str| uid.contains(|c| !quatrelle_model::ical::allowed(c));
    let kept: HashMap<(&str, &str), &str> = here
        .iter()
        .filter(|e| !e.href.is_empty() && odd(&e.event.uid))
        .map(|e| ((e.calendar.as_str(), e.href.as_str()), e.event.uid.as_str()))
        .collect();
    if kept.is_empty() {
        return std::borrow::Cow::Borrowed(server);
    }
    let mut server = server.to_vec();
    for e in &mut server {
        if let Some(uid) = kept.get(&(e.calendar.as_str(), e.href.as_str()))
            && e.event.uid == quatrelle_model::ical::stored_uid(uid)
        {
            e.event.uid = (*uid).to_string();
        }
    }
    std::borrow::Cow::Owned(server)
}

/// A series stored on the server, which the server named by a uid of its own (Exchange makes one
/// when none is given), read back so, whether by the sync that sent it or a later one: its changed
/// occurrences still to send take that uid, as they go to the server by their series. Under the
/// old one they had no series any more, and were never sent ("the series isn't on the server yet"
/// at every sync). The uids taken.
fn occurrences_follow(p: &mut Pim, sync: &quatrelle_model::pim::DavSync) -> HashSet<String> {
    let mut renamed = HashSet::new();
    let waiting =
        |e: &StoredEvent| e.dirty && e.href.is_empty() && e.event.recurrence_id.is_some() && e.calendar != LOCAL && !is_web_calendar(&e.calendar);
    let old: HashSet<&str> = p.events.iter().filter(|e| waiting(e)).map(|e| e.event.uid.as_str()).collect();
    if old.is_empty() {
        return renamed;
    }
    // The server's series as read, each under the uid kept here for it (`as_kept`), by where it is.
    let read = as_kept(&p.events, &sync.events);
    let theirs: HashMap<(&str, &str), &str> = read
        .iter()
        .filter(|x| x.event.recurrence_id.is_none() && !x.href.is_empty() && !x.event.uid.is_empty())
        .map(|x| ((x.calendar.as_str(), x.href.as_str()), x.event.uid.as_str()))
        .collect();
    // The old uid and the calendar: the new uid.
    let mut to: HashMap<(String, String), String> = HashMap::new();
    for e in p.events.iter().filter(|e| e.event.recurrence_id.is_none() && !e.href.is_empty() && !e.dirty && old.contains(e.event.uid.as_str())) {
        if let Some(uid) = theirs.get(&(e.calendar.as_str(), e.href.as_str())).filter(|uid| **uid != e.event.uid) {
            to.insert((e.event.uid.clone(), e.calendar.clone()), (*uid).to_string());
        }
    }
    if to.is_empty() {
        return renamed;
    }
    for e in &mut p.events {
        if let Some(uid) = to.get(&(e.event.uid.clone(), e.calendar.clone())) {
            e.event.uid.clone_from(uid);
            renamed.insert(uid.clone());
        }
    }
    renamed
}
