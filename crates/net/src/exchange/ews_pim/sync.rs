// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! EWS calendars and contacts: the sync — what changed here sent first, then every calendar,
//! address book, the notes and the tasks read by their changes ([`changes`](super::changes)).

use quatrelle_model::pim::{Tombstone, plain_name};

use super::changes::{
    Public, notes_read, others_tasks_read, public_calendar, public_contacts, read_contacts, read_own_calendar, shared_books, shared_calendar,
};
use super::*;

/// Send what changed here, then read the calendar and contacts again.
pub fn sync(c: &Client, pim: &Pim, now: i64) -> Result<DavSync> {
    sync_as(c, pim, now, false)
}

/// What the server told of in the account's own calendar or contacts: what changed here sent,
/// then those two read by their changes, the other calendars, the public folders, the notes and
/// the tasks left as they are (`partial`). A few requests, where the whole sync read every
/// appointment again (06/11).
pub fn sync_changes(c: &Client, pim: &Pim, now: i64) -> Result<DavSync> {
    let mut out = DavSync { caldav_home: Some("ews".into()), carddav_home: Some("ews".into()), checked: now, partial: true, ..Default::default() };
    let mut refused = delete_gone(c, pim.deleted.iter().filter(|t| !t.href.starts_with("task:") && !t.href.starts_with("note:")), &mut out);
    push_events(c, pim, &mut out);
    refused.extend(changes_refused(pim, &out));
    push_cards(c, pim, &mut out);
    match read_own_changes(c, pim, now, &refused, &mut out) {
        Ok(()) => Ok(out),
        Err(e) => salvage(out, &refused, e),
    }
}

/// [`sync_changes`]' reading, once what changed here is sent.
fn read_own_changes(c: &Client, pim: &Pim, now: i64, refused: &[Tombstone], out: &mut DavSync) -> Result<()> {
    let state = read_own_calendar(c, pim, now, &again_in(refused, CALENDAR), out)?;
    answer_pending(c, pim, out);
    reminders::answer_all(c, pim, out);
    // Named as it was: the server isn't asked again.
    let own = pim.calendars.iter().find(|k| k.id == CALENDAR).cloned();
    let name =
        own.as_ref().map(|k| k.name.clone()).filter(|n| !n.is_empty()).or_else(|| folder_name(c, "calendar")).unwrap_or_else(|| "Calendar".into());
    out.calendars = Some(vec![CalendarInfo { id: CALENDAR.into(), name, ctag: state, main: true, ..own.unwrap_or_default() }]);
    let book = pim.books.iter().find(|b| b.id == CONTACTS).map(|b| b.name.clone()).filter(|n| !n.is_empty());
    let book = book.or_else(|| folder_name(c, "contacts")).unwrap_or_else(|| "Contacts".into());
    read_contacts(c, pim, book, &hrefs(refused), out)?;
    quatrelle_model::pim::separate_shared_uids(&mut out.events);
    Ok(())
}

/// A sync that failed after it sent what changed here: what it did is said all the same, the
/// rest left as it is (`partial`, nothing read), so none of it is sent again — a contact or a book
/// made twice. A deletion the server refused stays to delete (it's read back once it's refused
/// again). Nothing done: the failure, as it was. Graph's sync ends the same way.
pub(crate) fn salvage(out: DavSync, refused: &[Tombstone], e: NetError) -> Result<DavSync> {
    let mut deleted = out.deleted;
    deleted.retain(|h| !refused.iter().any(|t| t.href == *h));
    let did = !(deleted.is_empty()
        && out.pushed_events.is_empty()
        && out.pushed_cards.is_empty()
        && out.book_changes_done.is_empty()
        && out.book_changes_refused.is_empty()
        && out.gone_events.is_empty()
        && out.responded.is_empty()
        && out.responded_at.is_empty()
        && out.refused_answers.is_empty()
        && out.refused_changes.is_empty()
        && out.answered.is_empty());
    if !did {
        return Err(e);
    }
    log::info!("calendars and contacts: the sync stopped once what changed here was sent ({e}): what it did is kept");
    let (mut errors, warnings) = (out.errors, out.warnings);
    errors.push(e.to_string());
    Ok(DavSync {
        caldav_home: out.caldav_home,
        carddav_home: out.carddav_home,
        checked: out.checked,
        deleted,
        pushed_events: out.pushed_events,
        pushed_cards: out.pushed_cards,
        cards_from: out.cards_from,
        book_changes_done: out.book_changes_done,
        book_changes_refused: out.book_changes_refused,
        gone_events: out.gone_events,
        responded: out.responded,
        responded_at: out.responded_at,
        refused_answers: out.refused_answers,
        refused_changes: out.refused_changes,
        answered: out.answered,
        errors,
        warnings,
        partial: true,
        ..Default::default()
    })
}

/// The sync, or (`calendars_only`, the calendar just opened) the calendars alone: the address
/// books, notes and tasks left as they are (public address books of 1,400 contacts took longer
/// than every calendar ticked, 28/10).
fn sync_as(c: &Client, pim: &Pim, now: i64, calendars_only: bool) -> Result<DavSync> {
    let mut out = DavSync { caldav_home: Some("ews".into()), carddav_home: Some("ews".into()), checked: now, ..Default::default() };
    let others = |t: &&quatrelle_model::pim::Tombstone| ["contact:", "note:", "task:"].iter().any(|p| t.href.starts_with(p));
    // Address books made, renamed or deleted here, first: the contacts then go where they are.
    if !calendars_only {
        super::contact_folders::apply_changes(c, pim, &mut out)?;
    }
    let mut refused = delete_gone(c, pim.deleted.iter().filter(|t| !calendars_only || !others(t)), &mut out);
    push_events(c, pim, &mut out);
    refused.extend(changes_refused(pim, &out));
    if !calendars_only {
        push_cards(c, pim, &mut out);
    }
    match read_after_sending(c, pim, now, calendars_only, &refused, &mut out) {
        Ok(()) => Ok(out),
        Err(e) => salvage(out, &refused, e),
    }
}

/// [`sync_as`]' reading, once what changed here is sent.
fn read_after_sending(c: &Client, pim: &Pim, now: i64, calendars_only: bool, refused: &[Tombstone], out: &mut DavSync) -> Result<()> {
    // Then the account's own calendar, by its changes.
    let state = read_own_calendar(c, pim, now, &again_in(refused, CALENDAR), out)?;
    answer_pending(c, pim, out);
    // Reminders dismissed or snoozed here (issue #40), once the server said its version.
    reminders::answer_all(c, pim, out);
    // Named as the server names it, in the mailbox's language ("Agenda"), as Outlook shows it.
    let own = folder_name(c, "calendar").unwrap_or_else(|| "Calendar".into());
    let mut calendars = vec![CalendarInfo {
        id: CALENDAR.into(),
        name: own,
        color: 0,
        read_only: false,
        ctag: state,
        group: String::new(),
        main: true,
        not_own: false,
        sees_private: false,
    }];
    // Other people's calendars: those opened here by their address, and those Outlook keeps in
    // the groups of its Calendar pane (under the group's name). Their mailbox's calendar folder
    // is read where the permissions they gave allow, and changed where they let this account.
    // Contacts first: People shows them, and a first sync's whole address book mustn't wait
    // behind a dozen colleagues' calendars.
    if !calendars_only {
        let name = folder_name(c, "contacts").unwrap_or_else(|| "Contacts".into());
        read_contacts(c, pim, name, &hrefs(refused), out)?;
        // Then the other address books (folders of contacts under it), after the Contacts: new
        // contacts go to the first.
        let mut books = out.books.take().unwrap_or_default();
        super::contact_folders::read_all(c, pim, &mut books, out)?;
        // Other people's Contacts opened here, read-only.
        shared_books(c, pim, &mut books, out);
        out.books = Some(books);
    }
    if pim.own_only {
        // The calendar isn't shown: this account's own is enough (the others are read once it is).
        out.calendars = Some(calendars);
        out.partial = true;
        finish(c, pim, refused, out, calendars_only);
        return Ok(());
    }
    // The mailbox's own other calendars, each read by its changes as its Calendar is.
    super::own_calendars::read_all(c, pim, now, refused, &mut calendars, out)?;
    // Opened here by their address, then the calendars of the shared mailboxes the account opens
    // (Outlook lists a shared mailbox's calendar with its mail), then those Outlook keeps in the
    // groups of its Calendar pane, under the group's name. `asked` says which were opened by hand:
    // theirs is the one that says why it's missing.
    let mut others: Vec<(String, String, String, bool)> = pim.shared.iter().map(|e| (e.clone(), e.clone(), String::new(), true)).collect();
    for m in c.shared_mailboxes() {
        if !others.iter().any(|(e, _, _, _)| e.eq_ignore_ascii_case(&m.address)) {
            others.push((m.address, m.name, String::new(), false));
        }
    }
    match calendar_links_knowing(c, &pim.shared) {
        Ok(shortcuts) => {
            let links = shortcuts.links;
            // The account's own calendars in a group: Outlook's shortcuts name them as the
            // folders are named. The group holding the main calendar is "My Calendars", which is
            // the account's own (the pane shows it first), not a group of its own.
            let main_name = calendars.first().map(|k| plain_name(&k.name)).unwrap_or_default();
            let my_calendars = links
                .iter()
                .find(|l| l.email.is_empty() && l.name.eq_ignore_ascii_case(&main_name))
                .map(|l| l.group.clone())
                .filter(|g| !g.is_empty());
            // The pane draws My Calendars itself: the server's name for it isn't a group.
            out.calendar_groups =
                Some(shortcuts.groups.iter().filter(|g| my_calendars.as_deref() != Some(g.name.as_str())).map(|g| g.name.clone()).collect());
            out.own_calendar_groups = Some(shortcuts.groups.iter().filter(|g| g.ours).map(|g| g.name.clone()).collect());
            out.read_only_calendar_groups = Some(shortcuts.groups.iter().filter(|g| g.read_only).map(|g| g.name.clone()).collect());
            out.my_calendar_group = my_calendars.clone();
            for l in links.iter().filter(|l| l.email.is_empty()) {
                let Some(k) = calendars.iter_mut().find(|k| plain_name(&k.name).eq_ignore_ascii_case(&l.name)) else { continue };
                if !l.group.is_empty() && my_calendars.as_deref() != Some(l.group.as_str()) && k.group.is_empty() {
                    k.group = l.group.clone();
                }
            }
            for l in links.iter().filter(|l| !l.email.is_empty()) {
                match others.iter_mut().find(|(e, _, _, _)| e.eq_ignore_ascii_case(&l.email)) {
                    Some(o) => {
                        if !l.name.is_empty() {
                            o.1 = l.name.clone();
                        }
                        if o.2.is_empty() {
                            o.2 = l.group.clone();
                        }
                    }
                    None => others.push((l.email.clone(), l.name.clone(), l.group.clone(), false)),
                }
            }
        }
        Err(e) => log::info!("no calendar groups: {e}"),
    }
    // A profile that knows nothing of other people's calendars yet (a first sync): they're
    // listed, none read. Outlook leaves them unticked, and ticking is what reads one; the engine
    // records the ticks as soon as it sees the list, so the next sync reads the ones ticked.
    let known = pim.calendars.iter().any(|c| quatrelle_model::pim::shared_calendar_owner(&c.id).is_some());
    let ticked = others.iter().filter(|(e, _, _, _)| !known || !pim.leaves_unread(&quatrelle_model::pim::shared_calendar_id(e))).count();
    if !others.is_empty() {
        log::info!("{} other people's calendars, {ticked} ticked{}", others.len(), if known { " and read" } else { " (listed, none read yet)" });
    }
    for (n, (email, name, group, asked)) in others.iter().enumerate() {
        let id = quatrelle_model::pim::shared_calendar_id(email);
        // Its state and rights as kept, to go on from.
        let before = pim.calendars.iter().find(|k| k.id == id);
        let entry = CalendarInfo {
            name: name.clone(),
            color: u8::try_from((n + 1) % 8).unwrap_or(0),
            read_only: before.is_none_or(|k| k.read_only),
            ctag: before.map(|k| k.ctag.clone()).unwrap_or_default(),
            group: group.clone(),
            id,
            main: false,
            not_own: false,
            sees_private: before.is_some_and(|k| k.sees_private),
        };
        if !*asked && !known {
            calendars.push(entry);
            continue;
        }
        // Unticked, or removed from the list: listed as it was, not read (the fork keeps
        // Outlook's ticks), whether this account may change it as known from before: asked of
        // the server only the first time (each of fifty colleagues' was, at every sync, 28/10).
        if pim.leaves_unread(&entry.id) {
            let (read_only, sees_private) = match pim.calendars.iter().find(|k| k.id == entry.id) {
                Some(k) => (k.read_only, k.sees_private),
                None => rights_on(c, &calendar_folder(Some(&c.address_of(email)))).map_or((true, false), |r| (!r.edit, r.private)),
            };
            calendars.push(CalendarInfo { read_only, sees_private, ..entry });
            continue;
        }
        if let Some(info) = read_other(c, pim, email, *asked, entry, now, refused, out) {
            calendars.push(info);
        }
    }
    out.calendars = Some(calendars);
    let mut books = out.books.take().unwrap_or_default();
    // The organisation's shared contacts and calendars kept as public folders (on-premises
    // Exchange): read-only, as Outlook shows them under Public Folders. A server without public
    // folders has none.
    match c.public_pim_folders() {
        Ok(list) => {
            // Said in the log, found or not: what a "where are my shared contacts?" needs.
            let contacts = list.iter().filter(|f| f.class.starts_with("IPF.Contact")).count();
            log::info!("public folders: {contacts} address books, {} calendars", list.len() - contacts);
            for (n, f) in list.into_iter().take(MAX_PUBLIC_PIM).enumerate() {
                let (id, name, class) = (f.id, f.path, f.class);
                if calendars_only && class.starts_with("IPF.Contact") {
                    continue;
                }
                let key = format!("public:{id}");
                let color = u8::try_from((n + 3) % 8).unwrap_or(0);
                // A public calendar unticked or removed from the list: listed, not read (its state
                // kept with what's kept of it).
                if !class.starts_with("IPF.Contact") && pim.leaves_unread(&key) {
                    let ctag = pim.calendars.iter().find(|k| k.id == key).map(|k| k.ctag.clone()).unwrap_or_default();
                    if let Some(cals) = out.calendars.as_mut() {
                        cals.push(CalendarInfo {
                            id: key,
                            name,
                            color,
                            read_only: true,
                            ctag,
                            group: String::new(),
                            main: false,
                            not_own: false,
                            sees_private: false,
                        });
                    }
                    continue;
                }
                // A public calendar from six months back, as the others; contacts whole. Each by
                // its changes once read.
                let p = Public { id: &id, replica: f.replica.as_deref(), total: f.total, name: &name };
                if class.starts_with("IPF.Contact") {
                    match public_contacts(c, pim, &p, &key, out) {
                        Ok(ctag) => books.push(BookInfo { id: key, name, read_only: true, ctag }),
                        Err(e) => out.errors.push(format!("{name}: {e}")),
                    }
                    continue;
                }
                match public_calendar(c, pim, &p, &key, now - CALENDAR_BACK, out) {
                    Ok(ctag) => {
                        if let Some(cals) = out.calendars.as_mut() {
                            cals.push(CalendarInfo {
                                id: key,
                                name,
                                color,
                                read_only: true,
                                ctag,
                                group: String::new(),
                                main: false,
                                not_own: false,
                                sees_private: false,
                            });
                        }
                    }
                    Err(e) => out.errors.push(format!("{name}: {e}")),
                }
            }
        }
        // A server with public folders that can't list them for now (their store unavailable,
        // the connection lost) says why. One that refuses them has none: Exchange may have none,
        // or none this person may see, and grommunio announces a public folder mailbox whose root
        // it then refuses. Noted in the log, once.
        Err(e) if c.public_hierarchy_mailbox().is_some() && !matches!(e, NetError::No(_)) => out.errors.push(format!("Public folders: {e}")),
        Err(e) => no_public(c.email(), &e),
    }
    if !calendars_only {
        out.books = Some(books);
    }
    finish(c, pim, refused, out, calendars_only);
    Ok(())
}

/// The accounts whose public folders were said to be none this run (by address, a few hundred at
/// most): said once in the log, not at each read of the calendars.
static NO_PUBLIC: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn no_public(email: &str, why: &NetError) {
    let mut said = NO_PUBLIC.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if said.iter().any(|e| e == email) {
        log::debug!("no public contacts or calendars: {why}");
        return;
    }
    if said.len() < 256 {
        said.push(email.to_string());
    }
    log::info!("no public contacts or calendars: {why}");
}

/// The notes and tasks read with the rest (`refused`: deletions refused, to read again); the
/// calendars alone, their appointments told apart.
fn finish(c: &Client, pim: &Pim, refused: &[Tombstone], out: &mut DavSync, calendars_only: bool) {
    if calendars_only {
        quatrelle_model::pim::separate_shared_uids(&mut out.events);
    } else {
        read_notes(c, pim, &hrefs(refused), out);
        read_tasks(c, pim, refused, out);
        let others = others_tasks_read(c, pim, out);
        out.others_tasks = Some(others);
    }
}

/// The deletions the server refused in calendar `id` (the account's own: those of no other
/// calendar), to read again: they come back.
pub(super) fn again_in(refused: &[Tombstone], id: &str) -> Vec<String> {
    refused
        .iter()
        .filter(|t| !["contact:", "note:", "task:"].iter().any(|p| t.href.starts_with(p)))
        .filter(|t| if id == CALENDAR { t.calendar.is_empty() || t.calendar == CALENDAR } else { t.calendar == id })
        .map(|t| t.href.clone())
        .collect()
}

/// The appointments whose change the server refused for good ([`DavSync::refused_changes`]),
/// read again with the deletions it refused: the server's copy comes back in place of the one
/// changed here, which a calendar read by its changes kept (its item unchanged there). The copy
/// refused alone: the user's own copy of a meeting refused in a colleague's calendar went, or
/// waits to.
fn changes_refused(pim: &Pim, out: &DavSync) -> Vec<Tombstone> {
    let refused = |e: &StoredEvent| out.refused_changes.iter().any(|r| r.names(e, &pim.events));
    pim.events
        .iter()
        .filter(|e| e.dirty && !e.href.is_empty() && refused(e))
        .map(|e| Tombstone { href: e.href.clone(), calendar: e.calendar.clone(), ..Default::default() })
        .collect()
}

/// What the deletions the server refused named (contacts, notes and tasks are told by their
/// prefix).
fn hrefs(refused: &[Tombstone]) -> Vec<String> {
    refused.iter().map(|t| t.href.clone()).collect()
}

/// Other people's calendars alone (just ticked), not everything again: their appointments and
/// their entries in the list, the rest left as it is (`partial`). A few seconds, where a full
/// sync of a large account took half a minute. None named: every calendar ticked (the calendar just
/// opened), without the address books.
pub fn sync_calendars(c: &Client, pim: &Pim, ids: &[String], now: i64) -> Result<DavSync> {
    if ids.is_empty() {
        return sync_as(c, pim, now, true);
    }
    let mut out = DavSync { caldav_home: Some("ews".into()), carddav_home: Some("ews".into()), checked: now, partial: true, ..Default::default() };
    let mut calendars = Vec::new();
    for id in ids {
        let Some(email) = quatrelle_model::pim::shared_calendar_owner(id) else { continue };
        // As the list has it (its name, colour and group).
        let entry = pim.calendars.iter().find(|k| k.id == *id).cloned().unwrap_or_else(|| CalendarInfo {
            id: id.clone(),
            name: email.to_string(),
            read_only: true,
            ..Default::default()
        });
        let asked = pim.shared.iter().any(|e| e.eq_ignore_ascii_case(email));
        if let Some(info) = read_other(c, pim, email, asked, entry, now, &[], &mut out) {
            calendars.push(info);
        }
    }
    out.calendars = Some(calendars);
    quatrelle_model::pim::separate_shared_uids(&mut out.events);
    Ok(out)
}

/// `email`'s calendar read into `out` (from six months back), by its changes from the state its
/// entry keeps once read, and its entry in the list as `entry` has it, editable or not as the
/// server says. `refused`: deletions the server refused, those of this calendar read again.
/// `None`: a shared mailbox whose calendar isn't shared with this account (said in the log, then
/// not asked again this session); one opened by hand (`asked`) says why it's missing, and stays
/// listed with what's kept of it.
#[allow(clippy::too_many_arguments)]
fn read_other(
    c: &Client,
    pim: &Pim,
    email: &str,
    asked: bool,
    entry: CalendarInfo,
    now: i64,
    refused: &[Tombstone],
    out: &mut DavSync,
) -> Option<CalendarInfo> {
    if !asked && c.has_no_calendar(email) {
        return None;
    }
    let parent = calendar_folder(Some(&c.address_of(email)));
    // Editable when the folder's rights say so, or (some servers say nothing useful about
    // another mailbox's folder) when its events do, as Outlook finds by trying.
    let folder_rights = rights_on(c, &parent);
    let mut can_edit = folder_rights.as_ref().is_ok_and(|r| r.edit);
    // Its private appointments: what's kept of them was read under the right of before (withheld, or
    // whole), so another right has it read whole.
    let sees_private = folder_rights.as_ref().map_or(entry.sees_private, |r| r.private);
    let state = if sees_private == entry.sees_private { entry.ctag.clone() } else { String::new() };
    if sees_private != entry.sees_private {
        log::info!("{email}'s calendar: its private appointments are {}", if sees_private { "seen" } else { "withheld" });
    }
    let entry = CalendarInfo { sees_private, ..entry };
    match shared_calendar(c, pim, &parent, &entry.id, email, &state, now, &again_in(refused, &entry.id), out) {
        Ok(read) => {
            // Read by its changes, none of them read: as it was.
            can_edit |= read.may_change || (read.nothing_read && !entry.read_only);
            if !can_edit && let Err(e) = &folder_rights {
                log::info!("{email}'s calendar rights: {e}");
            }
            return Some(CalendarInfo { read_only: !can_edit, ctag: read.state, ..entry });
        }
        // A distribution group's address opened by hand (issue #320): a group has no calendar
        // ("No mailbox with such guid"), so the engine opens its people's instead.
        Err(e) if asked && let Some(group) = found_group(c, email, &e) => {
            out.groups.push(group);
            return None;
        }
        Err(e) if asked => out.errors.push(format!("{email}'s calendar: {e}")),
        Err(e) => {
            log::info!("shared mailbox {email}: no calendar ({e})");
            // Refused (not a server busy or out of reach): no calendar there this session.
            if matches!(e, NetError::No(_)) {
                c.note_no_calendar(email);
            }
            return None;
        }
    }
    // Not read: from its state next time, or whole still when that's what its new right asked for.
    Some(CalendarInfo { read_only: !can_edit, ctag: state, ..entry })
}

/// The tasks alone, as the server tells of a change in their folder: those deleted and changed
/// here sent, then the folder read again. The calendars and address books aren't in it (`None`):
/// they stay as they are.
pub fn sync_tasks(c: &Client, pim: &Pim, now: i64) -> DavSync {
    let mut out = DavSync { caldav_home: Some("ews".into()), carddav_home: Some("ews".into()), checked: now, ..Default::default() };
    let refused = delete_gone(c, pim.deleted.iter().filter(|t| t.href.starts_with("task:")), &mut out);
    read_tasks(c, pim, &refused, &mut out);
    out
}

/// What was deleted here, deleted on the server; those it refused, to read again (their item
/// there), as they stay on the server and so come back here.
fn delete_gone<'a>(c: &Client, gone: impl Iterator<Item = &'a Tombstone>, out: &mut DavSync) -> Vec<Tombstone> {
    let mut refused = Vec::new();
    for t in gone {
        let task = t.href.starts_with("task:");
        match delete(c, t.href.trim_start_matches("contact:").trim_start_matches("note:").trim_start_matches("task:"), task, t.notify && !task) {
            // Deleted, or gone already (deleted in Outlook too).
            Ok(()) => out.deleted.push(t.href.clone()),
            Err(e) if crate::gone(&e) => out.deleted.push(t.href.clone()),
            // Refused: it stays on the server, so it comes back here, and why is said.
            Err(NetError::No(why)) => {
                out.deleted.push(t.href.clone());
                out.errors.push(format!("not deleted on the server: {why}"));
                refused.push(t.clone());
            }
            // Not now (offline, the server busy): tried again next time, still deleted here.
            Err(e) => out.errors.push(e.to_string()),
        }
    }
    refused
}

/// A calendar's items, read, into `out`: each appointment and series as an event, and the
/// occurrences of a series changed on their own (moved, renamed) as instances of their own —
/// the series lists their items, which are read in a batch — so that a meeting moved in
/// Outlook, or dragged here, shows on its new day rather than its old one. One the server
/// doesn't give is made from what its series says of it (its own times).
/// `owner`: the calendar's mailbox (the organizer of the meetings it organizes); `since`: what
/// the calendar is read from (the occurrences changed before then aren't).
/// Each appointment comes with its files ([`super::files`]): kept for the account's own calendar,
/// listed for the others.
pub(super) fn read_calendar(c: &Client, list: Vec<El>, calendar: &str, owner: &str, since: i64, out: &mut DavSync) {
    let mut files = Vec::new();
    read_appointments(c, list, calendar, owner, since, out, &mut files);
    super::files::fill(c, out, files, own_mailbox_calendar(calendar));
}

/// [`read_calendar`] without the files: those of each event read noted in `files`, by its place
/// in `out.events`.
fn read_appointments(
    c: &Client,
    list: Vec<El>,
    calendar: &str,
    owner: &str,
    since: i64,
    out: &mut DavSync,
    files: &mut Vec<(usize, Vec<super::files::Listed>)>,
) {
    let mut note = |out: &DavSync, it: &El| {
        let listed = super::files::listed(it);
        if !listed.is_empty() {
            files.push((out.events.len(), listed));
        }
    };
    let id_of = |it: &El| {
        it.child("ItemId").map(|i| (i.attr("Id").unwrap_or("").to_string(), i.attr("ChangeKey").unwrap_or("").to_string())).unwrap_or_default()
    };
    let stored = |href: String, etag: String, event: CalEvent| StoredEvent {
        calendar: calendar.into(),
        href,
        etag,
        event,
        dirty: false,
        notify: false,
        respond: None,
        changed_too: false,
        teams_meeting_taken_off: false,
        talk_link_taken_off: false,
        was: None,
        guests_wait: Default::default(),
        proposed: None,
        reply: Default::default(),
    };
    let mut changed: Vec<String> = Vec::new();
    // Each of those as its series says of it, for one the server doesn't give.
    let mut listed: Vec<(String, String, CalEvent)> = Vec::new();
    // The series that listed each (by its item): the occurrence read is that series' whatever
    // UID the server gives it.
    let mut series_of: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for it in &list {
        if let Some(mut event) = event_of(it) {
            own_organizer(&mut event, it, owner);
            for o in modified_occurrences(it, Some(since)) {
                let (href, etag) = id_of(o);
                if let Some(mut e) = listed_exception(&event, o) {
                    awaited_if_moved(&mut e, &event, owner);
                    listed.push((href.clone(), etag, e));
                }
                series_of.insert(href.clone(), event.uid.clone());
                changed.push(href);
            }
            let (href, etag) = id_of(it);
            note(out, it);
            out.events.push(stored(href, etag, event));
        }
    }
    changed.truncate(MAX_ITEMS);
    if changed.is_empty() {
        return;
    }
    // Said in the log with what they cost, as the calendar's own items are.
    let all: usize = list.iter().filter_map(|it| it.child("ModifiedOccurrences")).map(|m| m.children("Occurrence").count()).sum();
    let (began, before) = (std::time::Instant::now(), c.spent());
    let found = get_items(c, &changed, Shape::Appointment).unwrap_or_else(|e| {
        out.errors.push(format!("changed occurrences: {e}"));
        Vec::new()
    });
    // The occurrences given, by series and place in it.
    let mut given: std::collections::HashSet<(String, i64)> = std::collections::HashSet::new();
    for it in &found {
        if let Some(mut event) = exception_of(it) {
            own_organizer(&mut event, it, owner);
            let (href, etag) = id_of(it);
            if let Some(uid) = series_of.get(&href) {
                event.uid.clone_from(uid);
            }
            given.extend(event.recurrence_id.map(|r| (event.uid.clone(), r)));
            note(out, it);
            out.events.push(stored(href, etag, event));
        }
    }
    let mut from_series = 0;
    for (href, etag, event) in listed {
        if event.recurrence_id.is_some_and(|r| !given.contains(&(event.uid.clone(), r))) {
            from_series += 1;
            out.events.push(stored(href, etag, event));
        }
    }
    let t = c.spent().since(before);
    log::info!(
        "{} occurrences changed on their own read in {:.1} s ({} older left out{}): {:.1} s waiting for the server",
        changed.len(),
        began.elapsed().as_secs_f32(),
        all.saturating_sub(changed.len()),
        if from_series > 0 { format!("; {from_series} not given, shown from their series") } else { String::new() },
        t.server.as_secs_f32()
    );
}

/// Notes: what changed here goes up, then the folder is read by its changes (`again`: deletions
/// refused, to read again).
fn read_notes(c: &Client, pim: &Pim, again: &[String], out: &mut DavSync) {
    // Notes (Outlook's sticky notes): what changed here goes up (made again, as contacts are),
    // then the folder is read again. A mailbox without one keeps notes on this computer.
    for n in pim.notes.iter().filter(|n| n.dirty) {
        if let Some(old) = n.href.strip_prefix("note:")
            && let Err(e) = delete(c, old, false, false)
            && !crate::gone(&e)
        {
            out.errors.push(format!("{}: {e}", n.note.title()));
            continue;
        }
        // A note is a message to Exchange, which wants it said that it is only saved (it refused
        // with "MessageDisposition attribute is required").
        let create = |sized: bool| {
            c.call_one(&format!(
                "<m:CreateItem MessageDisposition=\"SaveOnly\"><m:SavedItemFolderId><t:DistinguishedFolderId Id=\"notes\"/></m:SavedItemFolderId><m:Items>{}</m:Items></m:CreateItem>",
                note_xml(&n.note, sized)
            ))
        };
        let mut sent = n.note.clone();
        let r = match create(true) {
            // A server that won't take the window's size: the note goes without it, and its size
            // goes back to the server's (none), said with the rest.
            Err(NetError::No(e)) if n.note.size().is_some() => {
                log::info!("ews: a note's size refused ({e}): made without it");
                let r = create(false);
                if r.is_ok() {
                    (sent.width, sent.height) = (0, 0);
                    out.notes_size_refused.push(n.note.uid.clone());
                    out.errors.push(format!("{}: the server didn't keep its size ({e})", n.note.title()));
                }
                r
            }
            r => r,
        };
        match r {
            Ok(m) => {
                let (id, etag) = new_id(&m);
                out.pushed_notes.push(StoredNote { href: format!("note:{id}"), etag, note: sent, dirty: false });
            }
            Err(x) => out.errors.push(format!("{}: {x}", n.note.title())),
        }
    }
    match notes_read(c, pim, again) {
        Ok((list, state)) => {
            out.notes = Some(list);
            out.notes_state = state;
        }
        Err(e) => log::info!("no Notes folder: {e}"),
    }
    // A scheduling tool can send several plain appointments under one series' UID: the engine
    // keeps events by UID, so they would collapse into one.
    quatrelle_model::pim::separate_shared_uids(&mut out.events);
}

/// The group `email` is, when its calendar couldn't be read for `why` (a refusal, not a server
/// out of reach) and the server lists people in it: its people, and its name as the directory
/// gives it. A server that can't say is taken as saying it isn't one.
fn found_group(c: &Client, email: &str, why: &NetError) -> Option<quatrelle_model::pim::FoundGroup> {
    if !matches!(why, NetError::No(_)) {
        return None;
    }
    let people = match c.group_people(email) {
        Ok(found) => found?,
        Err(e) => {
            log::info!("{email}: whether it's a group: {e}");
            return None;
        }
    };
    log::info!("{email} is a group of {} people: their calendars instead", people.len());
    Some(quatrelle_model::pim::FoundGroup { address: email.to_string(), name: c.group_name_of(email), people })
}
