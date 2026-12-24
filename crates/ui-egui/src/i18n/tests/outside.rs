// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Catalog tests: what the window says of Teams with people outside the organisation, in every catalog
//! before each part of it is drawn. Once a text is drawn, [`super::every_interface_string_is_translated`]
//! sees it too.

use super::super::{LANGUAGES, tc};

/// The texts, by what they are about; those looked up with a context (`tc("stranger", "Accept")`) are in
/// [`STRANGER`].
const TEXTS: &[&str] = &[
    // A conversation begun with them.
    "Guest",
    "In their own Teams",
    "They must switch to your organization in Teams to see this conversation",
    "Teams didn't let you write to {address}",
    "Either no one uses Teams at this address, or one of the two organizations doesn't allow it.",
    "A personal address can be reached from Teams only",
    "Open in Teams",
    "Write an e-mail instead",
    "They may have to accept in Teams before they can answer",
    // Files.
    "Send it by e-mail",
    "Shared with {people}, outside your organization",
    "OneDrive didn't let you share it with {people} yet",
    "Share it in OneDrive",
    "Share it there once, then choose Retry: OneDrive may add them to your organization as a guest",
    "Teams doesn't say who is in this conversation: the file can't be shared here",
    "In another organization's OneDrive",
    "Shared with people outside your organization",
    "{name} (address not known)",
    "Someone outside your organization joined since: Retry shares the file with {people}",
    "Someone outside your organization joined before the file was shared",
    "Open in browser",
    "Send files to people outside my organization",
    // Who writes for the first time.
    "This person is outside your organization",
    "Links and files stay off until you accept",
    "Their organization has no domain of its own",
    "They have the name of someone you know, at another address",
    "Their address is at your organization's domain, but they aren't in your organization",
    "Waiting for Teams to say who this is",
    "Teams gives no address for {name}",
    "Block or report in Teams",
    "Someone outside your organization wants to chat",
    "Teams doesn't say who else is here",
    // Meetings.
    "People outside",
    "What my organization decides",
    "People of trusted organizations come in directly",
    "Anyone with the link comes in directly",
    "Everyone waits for me",
    "Who can present",
    "Everyone",
    "My organization",
    "Only me",
    "Guests outside your organization may have to wait in the lobby",
];

/// Said with the context `stranger`: elsewhere, a language says these otherwise (an invitation accepted, a
/// misspelt word passed over).
const STRANGER: &[&str] = &["Accept", "Ignore"];

#[test]
fn everything_about_people_outside_is_in_every_catalog() {
    for l in LANGUAGES.iter().skip(1) {
        let missing: Vec<&&str> = TEXTS.iter().filter(|s| !l.catalog().contains_key(**s)).collect();
        assert!(missing.is_empty(), "{}: {missing:?}", l.code);
        for s in STRANGER {
            let key = format!("stranger{}{s}", super::super::CTX);
            assert!(l.catalog().contains_key(&key), "{}: {s}", l.code);
        }
    }
    assert_eq!(tc("stranger", "Accept"), "Accept", "in English, the word itself");
}
