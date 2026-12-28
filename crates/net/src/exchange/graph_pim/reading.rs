// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Exchange Online's calendars and contacts read again, once what changed here is sent
//! ([`sync`](super::sync)): every calendar's events, the calendars of others opened here, the
//! answers waiting for a meeting not yet here, each series' lost and changed occurrences, the
//! contacts.

use super::contacts::CONTACT_FIELDS;
use super::*;

/// Read the calendars `calendars` (their events where `events_at` says) and the contacts into
/// `out`. A calendar of the account's own that won't open fails it, as the contacts do; one in a
/// group, someone else's, or a series the server fails on, is said.
pub(super) fn read_all(c: &Client, pim: &Pim, mut calendars: Vec<CalendarInfo>, events_at: &[(String, String)], out: &mut DavSync) -> Result<()> {
    for (id, at) in events_at {
        // The account's own fail the sync; one in a group that won't open says why.
        let list = match c.all(&format!("{at}?$top=100&{}", events_query()), MAX_ITEMS) {
            Ok(list) => list,
            Err(e) if at.starts_with("/me/calendarGroups/") => {
                out.errors.push(format!("{}: {e}", calendars.iter().find(|x| x.id == *id).map_or("a calendar", |x| x.name.as_str())));
                continue;
            }
            Err(e) => return Err(e),
        };
        let before = out.events.len();
        for v in &list {
            if let Some(event) = event_of(v) {
                out.events.push(StoredEvent {
                    calendar: id.clone(),
                    href: s(v, "id"),
                    etag: s(v, "changeKey"),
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
                });
            }
        }
        // Their files: kept for the account's own calendars, listed for the others.
        let own = at.starts_with("/me/calendars/") && calendars.iter().any(|x| x.id == *id && !x.read_only);
        if let Some(read) = out.events.get_mut(before..) {
            files::fill(c, pim, at, &list, read, own);
        }
        out.synced_calendars.push(id.clone());
    }
    // Other people's calendars opened here, by their address: editable where their owner let this
    // account edit them (Calendars.ReadWrite.Shared), read-only otherwise.
    for email in &pim.shared {
        let id = quatrelle_model::pim::shared_calendar_id(email);
        let n = calendars.len();
        let rights = c.get(&format!("/users/{}/calendar?$select=canEdit,canViewPrivateItems", seg(email))).unwrap_or_default();
        let can_edit = rights.get("canEdit").and_then(Value::as_bool);
        match c.all(&format!("/users/{}/calendar/events?$top=100&{}", seg(email), events_query()), MAX_ITEMS) {
            Ok(list) => {
                let before = out.events.len();
                for v in &list {
                    if let Some(event) = event_of(v) {
                        out.events.push(StoredEvent {
                            calendar: id.clone(),
                            href: s(v, "id"),
                            etag: s(v, "changeKey"),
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
                        });
                    }
                }
                if let Some(read) = out.events.get_mut(before..) {
                    files::fill(c, pim, &format!("/users/{}/calendar/events", seg(email)), &list, read, false);
                }
                out.synced_calendars.push(id.clone());
            }
            Err(e) => out.errors.push(format!("{email}'s calendar: {e}")),
        }
        calendars.push(CalendarInfo {
            id,
            name: email.clone(),
            color: u8::try_from(n % 8).unwrap_or(0),
            read_only: can_edit != Some(true),
            ctag: String::new(),
            group: String::new(),
            main: false,
            not_own: true,
            sees_private: super::sees_private(&rights),
        });
    }
    out.calendars = Some(calendars);
    // Answers to meetings that weren't in the calendar here yet.
    answering::pending(c, pim, out);
    // The occurrences each series has lost there, taken out here too, and those changed there.
    occurrences::read_series(c, &mut out.events, &mut out.errors)?;
    let contacts = c.all(&format!("/me/contacts?$top=100&$select={CONTACT_FIELDS}"), MAX_ITEMS)?;
    for v in &contacts {
        if let Some(card) = card_of(v) {
            out.cards.push(StoredCard { book: CONTACTS.into(), href: format!("contact:{}", card.uid), etag: s(v, "changeKey"), card, dirty: false });
        }
    }
    out.books = Some(vec![BookInfo { id: CONTACTS.into(), name: "Contacts".into(), read_only: false, ctag: String::new() }]);
    out.synced_books.push(CONTACTS.into());
    quatrelle_model::pim::separate_shared_uids(&mut out.events);
    Ok(())
}
