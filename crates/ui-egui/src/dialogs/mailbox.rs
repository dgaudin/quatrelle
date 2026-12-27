// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Dialogs: an account's automatic replies (`replies.rs`), an Exchange mailbox's delegates
//! (`delegates.rs`).

use super::*;

mod delegates;
mod replies;
pub use delegates::DelegatesForm;
pub(crate) use delegates::open_delegates;
pub use replies::VacationForm;
pub(crate) use replies::{off_params, replies_ended, replies_now, shown_when};

pub(super) fn draw(ui: &mut Ui, d: &mut Dialog, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    match d {
        Dialog::Vacation(f) => replies::vacation(ui, f, t, acts),
        Dialog::Delegates(f) => delegates::draw(ui, f, s, t, acts),
        // Every other kind is shown by its own group (`body`).
        _ => true,
    }
}
