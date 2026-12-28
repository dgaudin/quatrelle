// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The account another person's calendar, contacts, tasks or mailbox is opened with, when several
//! can: shown, and the user's to choose. Only that one's server is asked, for the names typed as
//! for what's opened: a colleague's address is no business of the others'.

use quatrelle_engine::model::lookalike::domain_of;

use super::*;

/// The account a window opens other people's with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenWith {
    /// Its id; empty until the window is first drawn, and when no account can.
    pub account: String,
    /// The one proposed when no address says better.
    from: String,
    /// The user chose it: an address typed doesn't change it.
    pub chosen: bool,
}

impl OpenWith {
    /// `account`, which the window was asked from.
    pub fn of(account: impl Into<String>, chosen: bool) -> OpenWith {
        let account = account.into();
        OpenWith { from: account.clone(), account, chosen }
    }

    /// The account's id, when there's one.
    pub(crate) fn id(&self) -> Option<String> {
        Some(self.account.clone()).filter(|a| !a.is_empty())
    }

    /// One proposed, unless the user chose.
    pub(crate) fn propose(&mut self, account: &str) {
        if !self.chosen {
            *self = OpenWith::of(account, false);
        }
    }

    /// Kept to an account that can (`folders`: open contacts and tasks), the first otherwise; and
    /// unless one was chosen, the one with the domain of `address`, the first entered.
    pub(crate) fn settle(&mut self, s: &Session, folders: bool, address: Option<&str>) {
        let can: Vec<(&str, String)> = s.sharing_accounts(folders).map(|a| (a.config.id.as_str(), domain_of(&a.config.email))).collect();
        let able = |account: &str| can.iter().any(|(id, _)| *id == account);
        if self.chosen && able(&self.account) {
            return;
        }
        if self.chosen || !able(&self.from) {
            *self = OpenWith::of(can.first().map(|(id, _)| *id).unwrap_or_default(), false);
        }
        let domain = address.map(domain_of).filter(|d| !d.is_empty());
        let its: Vec<&str> = can.iter().filter(|(_, d)| domain.as_ref() == Some(d)).map(|(id, _)| *id).collect();
        let first = its.first().filter(|_| !its.contains(&self.from.as_str()));
        self.account = first.map_or_else(|| self.from.clone(), |id| (*id).to_string());
    }

    /// Whether `address` goes to the account shown: chosen, or the one it would propose.
    pub(crate) fn fits(&self, s: &Session, folders: bool, address: &str) -> bool {
        let mut its = self.clone();
        its.settle(s, folders, Some(address));
        its.account == self.account
    }

    /// Its row, when there's a choice (`waiting`: the names are being checked, with this one).
    pub(crate) fn draw(&mut self, ui: &mut Ui, t: &Tokens, s: &Session, folders: bool, waiting: bool) {
        let can: Vec<(&str, &str)> = s.sharing_accounts(folders).map(|a| (a.config.id.as_str(), a.config.email.as_str())).collect();
        if can.len() < 2 {
            return;
        }
        ui.horizontal(|ui| {
            let label = ui.label(RichText::new(tl!("Account")).color(t.dim));
            let shown = can.iter().find(|(id, _)| *id == self.account).map_or("", |(_, email)| *email);
            ui.add_enabled_ui(!waiting, |ui| {
                let list = egui::ComboBox::from_id_salt("open-with-account").width(320.0).truncate().selected_text(shown).show_ui(ui, |ui| {
                    for (id, email) in &can {
                        if ui.selectable_label(*id == self.account, *email).clicked() {
                            *self = OpenWith::of(*id, true);
                        }
                    }
                });
                list.response.labelled_by(label.id);
            });
        });
        ui.add_space(8.0);
    }
}
