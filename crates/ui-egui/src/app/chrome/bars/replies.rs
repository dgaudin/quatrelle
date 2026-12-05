// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Automatic replies being sent now (issue #330): a bar over the panes while they're on, as
//! Outlook has, with Turn off. They're easily forgotten, and answer everyone till then. As in
//! Outlook, for the account on screen (the first one in a view of every account). Replies another
//! program's filters send (issue #243) are turned off in that program: the bar says so instead.

use crate::*;
use quatrelle_engine::VacationState;

/// An account's automatic replies going out now, as the bar shows them.
pub(crate) struct RepliesOn {
    /// The account's address.
    pub account: String,
    /// When they stop, as shown.
    pub until: Option<String>,
    /// What turns them off (`account.setVacation`): Quatrelle's own only.
    pub off: Option<serde_json::Value>,
    /// Another program's filters send them (that script's name), not Quatrelle's.
    pub by: Option<String>,
}

impl MailApp {
    /// The account on screen, if the server is sending its automatic replies now (on, inside
    /// their times) as last read.
    pub(crate) fn replies_on(&self) -> Vec<RepliesOn> {
        let clock = &self.session.clock;
        self.session
            .current_account()
            .into_iter()
            .filter_map(|a| match &a.vacation {
                VacationState::Loaded(v) if crate::dialogs::replies_now(v, clock) => Some(RepliesOn {
                    account: a.config.email.clone(),
                    until: crate::dialogs::shown_when(v, clock).1,
                    off: v.sent_by.is_none().then(|| crate::dialogs::off_params(&a.config.id, v)),
                    by: v.sent_by.clone(),
                }),
                _ => None,
            })
            .collect()
    }

    /// The bar: a line for the account whose replies are going out, with Turn off where they're
    /// Quatrelle's, and where they come from where they aren't.
    pub(crate) fn replies_bar(&self, ui: &mut Ui, on: Vec<RepliesOn>, acts: &mut Vec<Action>) {
        let t = self.ui.tokens;
        for r in on {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                icons::paint(ui.painter(), rect, Icon::AutoReply, t.warn);
                ui.label(RichText::new(tl!("Automatic replies are on")).color(t.text).strong());
                let detail = match r.until {
                    Some(when) => tf!("{account}: until {when}", account = r.account, when = when),
                    None => r.account,
                };
                ui.label(RichText::new(detail).color(t.dim));
                if let Some(name) = &r.by {
                    let from = tf!("Sent by your other filters on the server (“{name}”): turn them off where they were made", name = name);
                    ui.label(RichText::new(from).color(t.dim));
                }
                if let Some(off) = r.off
                    && ui.button(tl!("Turn off")).clicked()
                {
                    acts.push(Action::Run("account.setVacation", off));
                }
            });
        }
    }
}
