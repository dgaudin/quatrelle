// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Other people's folders opened here by their address (Outlook's Open Calendar, Open Shared
//! Contacts, Open Shared Tasks): the ids they're kept under, read-only.

use super::{CalendarInfo, Pim, StoredEvent};

mod refused;
mod withheld;

pub use refused::RefusedChange;
pub use withheld::{withhold_events, withholds_private};

/// The id of someone else's calendar opened by their address.
pub fn shared_calendar_id(email: &str) -> String {
    format!("shared:{}", email.trim().to_ascii_lowercase())
}

/// Whose calendar a shared calendar's id is (`shared:<address>`).
pub fn shared_calendar_owner(id: &str) -> Option<&str> {
    id.strip_prefix("shared:").filter(|e| !e.is_empty())
}

/// Whether a calendar is kept among the account's own by its id: not one opened by its owner's
/// address, nor a public folder's, nor one subscribed to by its link. That says where it's read
/// and kept, not whose it is: Microsoft 365 lists a colleague's calendar among the account's own,
/// under an ordinary id. Whose it is: [`Pim::owns`].
pub fn kept_with_own(id: &str) -> bool {
    shared_calendar_owner(id).is_none() && !id.starts_with("public:") && !super::is_web_calendar(id)
}

impl CalendarInfo {
    /// Whether this calendar is the user's own: not a colleague's, opened by their address or
    /// listed by the server among the account's own ([`CalendarInfo::not_own`]), nor a public
    /// folder's, nor one subscribed to by its link (a holiday list is someone else's, as Outlook
    /// has it).
    pub fn is_own(&self) -> bool {
        !self.not_own && kept_with_own(&self.id)
    }
}

/// Whether `calendar` is the user's own among `calendars`, an account's ([`CalendarInfo::is_own`]):
/// the one rule for the whole engine and interface. One not listed goes by its id.
pub fn owned(calendars: &[CalendarInfo], calendar: &str) -> bool {
    kept_with_own(calendar) && !calendars.iter().any(|c| c.not_own && c.id == calendar)
}

impl Pim {
    /// Whether `calendar` is the user's own ([`owned`]).
    pub fn owns(&self, calendar: &str) -> bool {
        owned(&self.calendars, calendar)
    }

    /// Whether `e` is in someone else's calendar and on its server: a guest's copy, when the user
    /// organizes the meeting (one made here and not sent yet is still theirs).
    pub fn guests_copy(&self, e: &StoredEvent) -> bool {
        !e.href.is_empty() && !self.owns(&e.calendar)
    }
}

/// The most other people's address books, and task lists, an account opens; the most tasks kept
/// of each.
pub const MAX_SHARED_FOLDERS: usize = 20;
pub const MAX_OTHERS_TASKS: usize = 2000;

/// The id of someone else's Contacts opened by their address: a read-only address book.
pub fn shared_book_id(email: &str) -> String {
    format!("shared-book:{}", email.trim().to_ascii_lowercase())
}

/// Whose Contacts an address book's id is (`shared-book:<address>`).
pub fn shared_book_owner(id: &str) -> Option<&str> {
    id.strip_prefix("shared-book:").filter(|e| !e.is_empty())
}

/// The list someone else's tasks are kept in, opened by their address.
pub fn shared_tasks_id(email: &str) -> String {
    format!("shared-tasks:{}", email.trim().to_ascii_lowercase())
}

/// Whose Tasks a list's id is (`shared-tasks:<address>`).
pub fn shared_tasks_owner(id: &str) -> Option<&str> {
    id.strip_prefix("shared-tasks:").filter(|e| !e.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A colleague's calendar the server lists among the account's own, under an ordinary id,
    /// isn't the user's; one not listed goes by its id.
    #[test]
    fn a_calendar_is_the_users_by_whose_it_is_not_by_its_id_alone() {
        let c = |id: &str, not_own: bool| CalendarInfo { id: id.into(), not_own, ..Default::default() };
        let p = Pim { calendars: vec![c("AAMkMine", false), c("AAMkAna", true), c("shared:ana@example.com", false)], ..Default::default() };
        for (id, own) in [("AAMkMine", true), ("AAMkAna", false), ("shared:ana@example.com", false), ("public:x", false), ("AAMkUnlisted", true)] {
            assert_eq!(p.owns(id), own, "{id}");
        }
        assert!(p.calendars[0].is_own() && !p.calendars[1].is_own() && !p.calendars[2].is_own());
        assert!(kept_with_own("AAMkAna"), "read and kept with the account's own all the same");
    }

    #[test]
    fn other_peoples_folders_are_told_by_their_ids() {
        assert_eq!(shared_book_id(" Ana@Contoso.example "), "shared-book:ana@contoso.example");
        assert_eq!(shared_book_owner(&shared_book_id("ana@contoso.example")), Some("ana@contoso.example"));
        assert_eq!(shared_tasks_owner(&shared_tasks_id("ana@contoso.example")), Some("ana@contoso.example"));
        assert_eq!(shared_calendar_owner(&shared_calendar_id("ana@contoso.example")), Some("ana@contoso.example"));
        for id in ["shared-book:", "shared-tasks:", "ews:contacts", "shared:ana@contoso.example"] {
            assert!(shared_book_owner(id).is_none() || id.starts_with("shared-book:x"), "{id}");
            assert!(shared_tasks_owner(id).is_none(), "{id}");
        }
    }
}
