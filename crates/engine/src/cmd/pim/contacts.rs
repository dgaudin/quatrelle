// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: People's address books made, renamed, deleted and described (its Folder tab), and a
//! contact's marks (categories, private, follow-up), moved to another book or forwarded as a
//! vCard (its Home tab). The interface asks before a book is deleted; none of these opens a
//! dialog.

use super::*;
use crate::session::pim::FlagChange;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("book.create", "New address book", "People › Folder", |s, v| s.create_book(p::req_str(v, "account")?, p::req_str(v, "name")?))
            .params(r#"{"account": string, "name": string (up to 255 characters)} (on this computer at once, or on the account's server, CardDAV's or Exchange's, at the next sync, which brings it in)"#),
        CommandSpec::new("book.rename", "Rename address book", "People › Folder", |s, v| {
            s.rename_book(p::req_str(v, "account")?, p::req_str(v, "book")?, p::req_str(v, "name")?)
        })
        .params(r#"{"account": string, "book": string, "name": string (up to 255 characters)} (not the account's own, where new contacts go, nor one shared with you)"#),
        CommandSpec::new("book.delete", "Delete address book", "People › Folder", |s, v| s.delete_book(p::req_str(v, "account")?, p::req_str(v, "book")?))
            .params(r#"{"account": string, "book": string} (with its contacts; not the account's own, nor one shared with you)"#)
            .asks(),
        CommandSpec::new("book.properties", "Address book properties", "People › Folder", |s, v| {
            s.book_properties(p::req_str(v, "account")?, p::req_str(v, "book")?)
        })
        .params(r#"{"account": string, "book": string} → {"name", "kept": "here"|"carddav"|"exchange"|"microsoft365", "contacts", "shared", "main", "whyNot"}"#),
        CommandSpec::new("contact.categorize", "Categorize", "People › Home › Tags", |s, v| {
            s.categorize_contact(&p::contact(v)?, p::req_str(v, "category")?, p::bool(v, "on"))
        })
        .params(r#"{"uid": string (or "ref": string, as contact.list gives it), "category": string, "on"?: bool (else the opposite of how it stands)}"#),
        CommandSpec::new("contact.private", "Private", "People › Home › Tags", |s, v| s.set_contact_private(&p::contact(v)?, p::bool(v, "on")))
            .params(r#"{"uid": string (or "ref": string, as contact.list gives it), "on"?: bool (else the opposite of how it stands)} (not for a Microsoft 365 contact)"#),
        CommandSpec::new("contact.flag", "Follow up", "People › Home › Tags", |s, v| {
            let who = p::contact(v)?;
            let change = FlagChange::from_params(s, p::str(v, "due"), p::bool(v, "complete").unwrap_or(false), p::bool(v, "on"))?;
            s.flag_contact(&who, change)
        })
        .params(r#"{"uid": string (or "ref": string, as contact.list gives it), "due"?: "today"|"tomorrow"|"thisWeek"|"nextWeek"|"none"|"YYYY-MM-DD", "complete"?: bool, "on"?: false (clear)} (Exchange keeps it on the contact; for the others, on this computer)"#),
        CommandSpec::new("contact.move", "Move to another address book", "People › Home › Actions", |s, v| {
            s.move_contact(&p::contact(v)?, p::str(v, "account"), p::req_str(v, "book")?)
        })
        .params(r#"{"uid": string (or "ref": string, as contact.list gives it), "book": string, "account"?: string (another account's book; default the contact's)} (never out of a book shared with you)"#),
        CommandSpec::new("contact.forward", "Forward contact", "People › Home › Share", |s, v| s.forward_contact(&p::contact(v)?, p::str(v, "account")))
            .params(r#"{"uid": string (or "ref": string, as contact.list gives it), "account"?: string (whose message)} (its card as a .vcf file on a new message, to address and send)"#),
    ]
}
