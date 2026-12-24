// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Under a Teams message not sent because its file couldn't be shared with someone outside the organisation:
//! who, and the ways out: OneDrive's own page, where it can be shared once by hand, and a mail with the file.
//! Each opens something for the user to go on with: nothing is shared nor sent by a click here. And one whose
//! file would have gone to someone outside the user wasn't told of: all those it goes to are named, and Retry
//! sends it.
//!
//! What is hostile here: the addresses and the page are the worker's word, which the engine checked (whole
//! addresses, the user's own OneDrive) and checks again when the button is clicked: they aren't in what the
//! button asks for, the message's number is.

use egui::{Label, RichText, Ui};
use quatrelle_engine::model::pim::teams::{OutKind, OutState, Outgoing, Unsent};

use super::super::{Pane, Service};
use crate::Action;
use crate::conversations::writing::people_said;
use crate::theme::Tokens;

/// Why a message whose file was refused to people outside, or would go to others than was said, wasn't sent,
/// them named; or one with no file that waited for a conversation Teams says nobody of; `None` for any other, and
/// for one of which it isn't known any more (Quatrelle started since).
pub(super) fn refused(o: &Outgoing) -> Option<String> {
    let OutState::NotSent { reason, .. } = o.state else { return None };
    if reason == Unsent::MembersUnknown && o.parts.is_empty() {
        return Some(tl!("Teams doesn't say who else is here").into());
    }
    let people = Some(&o.refused).filter(|p| !p.is_empty()).map(|p| people_said(p))?;
    match reason {
        Unsent::OutsideNotShared => Some(tf!("OneDrive didn't let you share it with {people} yet", people = people)),
        Unsent::OutsideChanged => Some(tf!("Someone outside your organization joined since: Retry shares the file with {people}", people = people)),
        _ => None,
    }
}

/// The ways there are, beside Retry and Delete.
#[derive(Clone, Copy, Default)]
pub(super) struct Ways {
    /// The file's page is known: it can be shared there.
    page: bool,
    mail: bool,
    /// Whom it goes to is said, and Retry is the way.
    said: bool,
}

/// The ways out for `o`: none but for a message of Teams' with files that couldn't be given to people outside,
/// or to people Teams doesn't name; a mail only with an account to write it from.
pub(super) fn ways(p: &Pane, o: &Outgoing) -> Ways {
    let OutState::NotSent { reason, .. } = &o.state else { return Ways::default() };
    if p.view.service != Service::Teams || o.what != OutKind::Send || o.parts.is_empty() {
        return Ways::default();
    }
    Ways {
        page: *reason == Unsent::OutsideNotShared && o.page.is_some(),
        mail: matches!(reason, Unsent::OutsideNotShared | Unsent::MembersUnknown) && !p.s.accounts.is_empty(),
        said: *reason == Unsent::OutsideChanged,
    }
}

impl Ways {
    pub(super) fn any(self) -> bool {
        self.page || self.mail || self.said
    }

    /// What sharing it on OneDrive's page does, over the buttons.
    pub(super) fn said(self, ui: &mut Ui, t: &Tokens) {
        if self.page {
            let said = tl!("Share it there once, then choose Retry: OneDrive may add them to your organization as a guest");
            ui.add(Label::new(RichText::new(said).size(11.5).color(t.dim)).wrap());
        }
    }

    /// Their buttons, from the right, after the message's own; `which` names it.
    pub(super) fn buttons(self, ui: &mut Ui, which: &serde_json::Value, acts: &mut Vec<Action>) {
        if self.mail && ui.button(tl!("Send it by e-mail")).clicked() {
            acts.push(Action::Run("teams.mailInstead", which.clone()));
        }
        if self.page && ui.button(tl!("Share it in OneDrive")).clicked() {
            acts.push(Action::Run("teams.shareInOneDrive", which.clone()));
        }
    }
}
