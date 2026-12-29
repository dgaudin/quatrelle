// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The dialogs' contacts fields, made ready before they draw: Add calendar's (with its address
//! book), Open another mailbox's, a rule's conditions' and actions', and the Search Folder's, numbered apart as
//! dialog window 0 ([`DIALOG_WINDOWS`]).

use quatrelle_engine::Session;

use super::{DIALOG_WINDOWS, PeopleFields, accepts_of, dialog_field};
use crate::dialogs::Dialog;

/// The windows the open dialog's fields belong to, kept live while it's open (`settle` lets the
/// others' fields, and an OK held for them, go).
pub(crate) fn dialog_windows(d: &Dialog) -> Vec<u64> {
    match d {
        Dialog::OpenSharedCalendar(_) | Dialog::OpenSharedMailbox { .. } | Dialog::ForwardMeeting(_) | Dialog::Group(_) => vec![DIALOG_WINDOWS],
        Dialog::EditRule(f) => f.people_fields().into_iter().map(|(field, _)| field.window).collect(),
        Dialog::EditFormat(f) => f.people_fields().into_iter().map(|(field, _)| field.window).collect(),
        Dialog::SearchFolder(f) if f.needs().0 => vec![DIALOG_WINDOWS],
        _ => Vec::new(),
    }
}

/// The open dialog's field made ready (its text parsed when it changed, the names the engine
/// settled taken, suggestions for what's typed), and Add calendar's address book listed. Each
/// frame before the dialog draws, and before a held OK is looked at (`send_when_resolved`), so a
/// name the directory has just answered is taken before the wait concludes.
pub(crate) fn prepare(people: &mut PeopleFields, s: &mut Session, d: &mut Dialog) {
    match d {
        Dialog::OpenSharedCalendar(f) => {
            let field = dialog_field(0, "calendar");
            // (Names being checked: with the account they were asked of, to the end.)
            if !people.holding(DIALOG_WINDOWS) {
                f.with.settle(s, f.what.folders(), people.first_address(field).as_deref());
            }
            let account = f.with.id();
            let another = people.asked_of(s, field, &f.with.account, f.with.chosen);
            // With several accounts, the people listed are those of the one shown, whose server is
            // asked: as the window opens, and with each other account. (Another list picked in the
            // window stays until then.)
            let opening = f.search.source.is_empty();
            f.search.open(s);
            if another || opening && s.sharing_accounts(f.what.folders()).nth(1).is_some() {
                let directory = s.own_directory(&f.with.account).is_some();
                f.search.follow(&f.with.account, directory);
            }
            f.search.refresh(s);
            people.prepare(s, field, account.as_deref(), accepts_of("calendar"), &f.text);
        }
        Dialog::OpenSharedMailbox { with, email, .. } => {
            let field = dialog_field(0, "mailbox");
            if !people.holding(DIALOG_WINDOWS) {
                with.settle(s, false, people.first_address(field).as_deref());
            }
            people.asked_of(s, field, &with.account, with.chosen);
            people.prepare(s, field, Some(&with.account), accepts_of("mailbox"), email);
        }
        Dialog::ForwardMeeting(f) => {
            let field = dialog_field(0, crate::pim_dialogs::FORWARD_FIELD);
            people.prepare(s, field, Some(&f.account), accepts_of(field.name), &f.to);
        }
        Dialog::Group(f) => {
            f.refresh(s);
            let account = f.account(s);
            let field = dialog_field(0, crate::pim_dialogs::GROUP_FIELD);
            people.prepare(s, field, account.as_deref(), accepts_of(field.name), &f.add);
        }
        // Their address books, listed when shown.
        Dialog::Permissions(f) if f.book => f.search.refresh(s),
        Dialog::Share(f) if f.book => f.search.refresh(s),
        Dialog::Delegates(f) if f.book => f.search.refresh(s),
        Dialog::EditRule(f) => {
            let account = s.directory_account(f.account.as_deref());
            for (field, text) in f.people_fields() {
                people.prepare(s, field, account.as_deref(), accepts_of(field.name), text);
            }
        }
        Dialog::EditFormat(f) => {
            let account = s.directory_account(None);
            for (field, text) in f.people_fields() {
                people.prepare(s, field, account.as_deref(), accepts_of(field.name), text);
            }
        }
        Dialog::SearchFolder(f) if f.needs().0 => {
            let account = s.directory_account(None);
            people.prepare(s, dialog_field(0, "search-people"), account.as_deref(), accepts_of("search-people"), &f.people);
        }
        _ => {}
    }
}
