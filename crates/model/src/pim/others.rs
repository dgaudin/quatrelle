// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Other people's folders opened here by their address (Outlook's Open Calendar, Open Shared
//! Contacts, Open Shared Tasks): the ids they're kept under, read-only.

mod refused;

pub use refused::RefusedChange;

/// The id of someone else's calendar opened by their address.
pub fn shared_calendar_id(email: &str) -> String {
    format!("shared:{}", email.trim().to_ascii_lowercase())
}

/// Whose calendar a shared calendar's id is (`shared:<address>`).
pub fn shared_calendar_owner(id: &str) -> Option<&str> {
    id.strip_prefix("shared:").filter(|e| !e.is_empty())
}

/// Whether a calendar is the user's own: not a colleague's shared one, nor a public folder's,
/// nor one subscribed to by its link (a holiday list is someone else's, as Outlook has it).
pub fn own_calendar(id: &str) -> bool {
    shared_calendar_owner(id).is_none() && !id.starts_with("public:") && !super::is_web_calendar(id)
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
