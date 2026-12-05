// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Automatic replies being sent now (issue #330): a bar over the panes while they're on, as
//! Outlook has, with Turn off. They're easily forgotten, and answer everyone till then. As in
//! Outlook, for the account on screen (the first one in a view of every account).

use crate::*;
use quatrelle_engine::VacationState;

impl MailApp {
    /// The account on screen, if the server is sending its automatic replies now (on, inside
    /// their times) as last read: its address and when they stop, and the params turning them off.
    pub(crate) fn replies_on(&self) -> Vec<(String, Option<String>, serde_json::Value)> {
        let clock = &self.session.clock;
        self.session
            .current_account()
            .into_iter()
            .filter_map(|a| match &a.vacation {
                VacationState::Loaded(v) if crate::dialogs::replies_now(v, clock) => {
                    Some((a.config.email.clone(), crate::dialogs::shown_when(v, clock).1, crate::dialogs::off_params(&a.config.id, v)))
                }
                _ => None,
            })
            .collect()
    }

    /// The bar: a line for the account whose replies are going out, with Turn off.
    pub(crate) fn replies_bar(&self, ui: &mut Ui, on: Vec<(String, Option<String>, serde_json::Value)>, acts: &mut Vec<Action>) {
        let t = self.ui.tokens;
        for (account, until, off) in on {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                icons::paint(ui.painter(), r, Icon::AutoReply, t.warn);
                ui.label(RichText::new(tl!("Automatic replies are on")).color(t.text).strong());
                let detail = match until {
                    Some(when) => tf!("{account}: until {when}", account = account, when = when),
                    None => account,
                };
                ui.label(RichText::new(detail).color(t.dim));
                if ui.button(tl!("Turn off")).clicked() {
                    acts.push(Action::Run("account.setVacation", off));
                }
            });
        }
    }
}
