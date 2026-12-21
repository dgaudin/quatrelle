// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A distribution group opened as someone's calendar (issue #320): a group has no calendar of its
//! own (Exchange says "No mailbox with such guid"), so its people's are opened instead, as Outlook
//! opens them, each as a colleague's calendar is.

use quatrelle_model::pim::{FoundGroup, shared_calendar_id};

use super::*;

/// The most calendars of others that can be open.
const OPEN_MAX: usize = 50;

impl Session {
    /// Addresses opened as someone's calendar that the server says are a distribution group's: the
    /// address is taken out of what's open, and its people's calendars open in its place, read
    /// on their own at once. The user, and the group itself, are left out; as many open as can
    /// ([`OPEN_MAX`] in all); those left out, and a group with no one in it, are said.
    pub(crate) fn open_found_groups(&mut self, account: &str, found: &[FoundGroup]) {
        let own = self.account(account).map(|a| a.config.email.to_ascii_lowercase()).unwrap_or_default();
        for g in found {
            let address = g.address.trim().to_ascii_lowercase();
            let id = shared_calendar_id(&address);
            let p = self.pim_mut(account);
            // Closed again meanwhile: nothing to open in its place.
            if !p.shared.contains(&address) {
                continue;
            }
            p.shared.retain(|e| *e != address);
            p.calendars.retain(|c| c.id != id);
            p.events.retain(|e| e.calendar != id);
            let name: String = g.name.trim().chars().filter(|c| !c.is_control()).take(100).collect();
            let name = if name.is_empty() { address.clone() } else { name };
            let mut people: Vec<String> = Vec::new();
            for e in &g.people {
                let e = e.trim().to_ascii_lowercase();
                if quatrelle_model::addr::is_valid_email(&e) && e != own && e != address && !people.contains(&e) {
                    people.push(e);
                }
            }
            let (mut opened, mut room) = (0usize, p.shared.len());
            for e in &people {
                if p.shared.contains(e) {
                    opened += 1;
                } else if room < OPEN_MAX {
                    p.shared.push(e.clone());
                    room += 1;
                    opened += 1;
                }
            }
            for e in &people {
                self.prefs.hidden_calendars.remove(&Session::calendar_key(account, &shared_calendar_id(e)));
            }
            let max = OPEN_MAX.to_string();
            if opened == 0 {
                if people.is_empty() {
                    self.notice_with("{name}'s calendar: a group with no one in it whose calendar can be opened", &[("name", &name)], true);
                } else {
                    self.notice_with(
                        "{name}'s calendar: a group: at most {max} other calendars can be open",
                        &[("name", &name), ("max", &max)],
                        true,
                    );
                }
            } else if opened < people.len() {
                let (n, o) = (people.len().to_string(), opened.to_string());
                self.notice_with(
                    "{name}'s calendar: a group of {people} people; {opened} of their calendars opened (at most {max} other calendars can be open)",
                    &[("name", &name), ("people", &n), ("opened", &o), ("max", &max)],
                    true,
                );
            }
            let opened: Vec<String> =
                people.iter().filter(|e| self.pim.get(account).is_some_and(|p| p.shared.contains(e))).map(|e| shared_calendar_id(e)).collect();
            self.read_opened_calendars(account, opened);
        }
    }
}
