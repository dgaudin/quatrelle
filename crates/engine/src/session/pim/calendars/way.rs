// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! How to show a calendar that can't be read the way its account is connected (upstream #420).

use super::*;

/// How to show a calendar that can't be read the way its account is connected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarWay {
    /// Outlook.com or Microsoft 365 over IMAP, whose sign-in is for mail alone: Microsoft Graph.
    Graph,
    /// Gmail with an app password, which Google takes for mail alone: the calendar's private
    /// address, subscribed to.
    PrivateAddress,
}

impl Session {
    /// The way to show `account`'s calendar, when it can't be read as the account is connected:
    /// the calendar was empty, and nothing said why. `None` once it's shown, or the user hid
    /// this ([`Session::keep_calendar_local`]).
    pub fn calendar_way(&self, account: &str) -> Option<CalendarWay> {
        let a = self.account(account).filter(|a| !a.is_local())?;
        let c = &a.config;
        // An Exchange, Graph or JMAP account reads its calendar from its server.
        if c.ews.is_some() || c.graph.is_some() || c.jmap.is_some() {
            return None;
        }
        // A calendar of its server's is listed (CalDAV's home, given by hand, says so), or the
        // notice was hidden.
        if self
            .pim
            .get(account)
            .is_some_and(|p| p.hide_not_synced || p.calendars.iter().any(|x| x.id != quatrelle_model::pim::LOCAL && own_calendar(&x.id)))
        {
            return None;
        }
        if self.can_use_graph(account) {
            return Some(CalendarWay::Graph);
        }
        // In its private address, Google names the calendar by the account's own.
        let name = format!("/{}/", c.email.trim().to_lowercase().replace('@', "%40"));
        let shown = |url: &str| {
            let url = url.to_lowercase().replace('@', "%40");
            url.starts_with("https://calendar.google.com/") && url.contains(&name)
        };
        let google = c.oauth.is_none() && quatrelle_model::google_mailbox(&c.imap.host, &c.smtp.host);
        (google && !self.pim.values().flat_map(|p| &p.subscribed).any(|w| shown(&w.url))).then_some(CalendarWay::PrivateAddress)
    }

    /// The "calendar isn't synced" notice hidden for `account` ("Hide"): not said again.
    pub fn keep_calendar_local(&mut self, account: &str) -> CmdResult {
        if self.account(account).is_none() {
            return Err(CmdError::Params(format!("no account `{account}`")));
        }
        self.pim_mut(account).hide_not_synced = true;
        self.after_pim_change(account, false);
        Ok(serde_json::json!({ "account": account }))
    }
}
