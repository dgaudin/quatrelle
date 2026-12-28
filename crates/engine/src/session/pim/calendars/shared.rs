// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Other people's calendars opened from an Exchange account (Outlook's Open Calendar › From
//! Address Book), and closed.

use super::*;

impl Session {
    /// Open someone else's calendar from an Exchange account (Outlook's Open Calendar › From
    /// Address Book): read with the account's own, read-only, once the server shows it.
    pub fn open_shared_calendar(&mut self, account: Option<&str>, email: &str) -> CmdResult {
        let account = match account {
            Some(a) => self.pim_account(Some(a))?,
            None => self
                .accounts
                .iter()
                .find(|a| a.config.graph.is_some() || a.config.ews.is_some())
                .map(|a| a.config.id.clone())
                .ok_or_else(|| CmdError::Disabled("other people's calendars open from an Exchange account".into()))?,
        };
        if !self.account(&account).is_some_and(|a| a.config.graph.is_some() || a.config.ews.is_some()) {
            return Err(CmdError::Params("other people's calendars open from an Exchange account".into()));
        }
        let email = email.trim().to_ascii_lowercase();
        let ok =
            quatrelle_model::addr::parse_list(&email).is_ok_and(|l| l.len() == 1 && l.first().is_some_and(|a| a.email.eq_ignore_ascii_case(&email)));
        if !ok {
            return Err(CmdError::Params(format!("not an email address: {email}")));
        }
        // Best effort, by the field's own rule: a kind the session knows that Add calendar doesn't
        // take (a list has no calendar) is refused. An address it doesn't know goes through.
        if !quatrelle_model::addr::Accepts::CALENDARS.takes(self.addressee_kind(Some(&account), &email)) {
            return Err(CmdError::Params(format!("a distribution list's calendar can't be opened: {email}")));
        }
        let mine = self.account(&account).is_some_and(|a| a.config.email.eq_ignore_ascii_case(&email));
        if mine {
            return Err(CmdError::Params("that's this account's own calendar".into()));
        }
        let p = self.pim_mut(&account);
        if !p.shared.contains(&email) {
            if p.shared.len() >= 50 {
                return Err(CmdError::Params("at most 50 other calendars can be open".into()));
            }
            p.shared.push(email.clone());
        }
        // Asked for: shown, even when it came unticked with a calendar group.
        let id = quatrelle_model::pim::shared_calendar_id(&email);
        self.prefs.hidden_calendars.remove(&Session::calendar_key(&account, &id));
        self.read_opened_calendars(&account, vec![id.clone()]);
        Ok(serde_json::json!({"account": account, "calendar": id}))
    }

    /// Close someone else's calendar: it and its events go from this computer. The one open in
    /// `account`: the same person's may be in two (else in the first that has it).
    pub fn close_shared_calendar(&mut self, account: Option<&str>, email: &str) -> CmdResult {
        let email = email.trim().to_ascii_lowercase();
        let id = quatrelle_model::pim::shared_calendar_id(&email);
        let open = |p: &quatrelle_model::pim::Pim| p.shared.contains(&email) || p.calendars.iter().any(|c| c.id == id);
        let account = self.pim.iter().find(|(a, p)| account.is_none_or(|w| w == a.as_str()) && open(p)).map(|(a, _)| a.clone());
        let Some(account) = account else { return Err(CmdError::Params(format!("no calendar of {email} is open"))) };
        let p = self.pim_mut(&account);
        p.shared.retain(|e| *e != email);
        p.calendars.retain(|c| c.id != id);
        p.events.retain(|e| e.calendar != id);
        // Its appointments set aside away from the calendar go too: the worker reads them with
        // the calendar's, and they stood beside the user's own meetings under the same UIDs.
        if let Some(store) = self.store.clone() {
            let mut aside: Vec<StoredEvent> = store.load_account_doc(&account, quatrelle_model::pim::PARKED_DOC).unwrap_or_default();
            let n = aside.len();
            aside.retain(|e| e.calendar != id);
            if aside.len() != n
                && let Err(e) = store.save_account_doc(&account, quatrelle_model::pim::PARKED_DOC, &aside)
            {
                log::warn!("{account}: the closed calendar's appointments stay set aside: {e}");
            }
        }
        self.after_pim_change(&account, false);
        Ok(serde_json::json!({"closed": email}))
    }

    /// Other people's calendars just opened, kept, then read from the server at once. On
    /// Exchange (EWS) they're read alone, as one ticked is: away from the calendar, its sync reads
    /// the account's own calendar only, and one opened from there (the CLI's, an assistant's) was
    /// read only once the calendar was shown. Graph's sync reads them with the rest.
    pub(crate) fn read_opened_calendars(&mut self, account: &str, ids: Vec<String>) {
        let ews = self.account(account).is_some_and(|a| a.config.ews.is_some());
        self.after_pim_change(account, !ews);
        if ews && !ids.is_empty() {
            let job = Job::SyncCalendars { account: account.to_string(), calendars: ids };
            if !self.jobs.contains(&job) {
                self.jobs.push(job);
            }
        }
    }
}

/// What a sync says of someone else's calendar, contacts or tasks it couldn't read, with the account
/// they were asked for with: that one's server may not be theirs.
pub const SOMEONE_ELSES_ERRORS: [&str; 3] = [
    "{who}'s calendar, asked for with the account {account}: {error}",
    "{who}'s contacts, asked for with the account {account}: {error}",
    "{who}'s tasks, asked for with the account {account}: {error}",
];

/// A sync's `error` about the calendar, contacts or tasks of someone else opened in the account: its
/// wording ([`SOMEONE_ELSES_ERRORS`]), whose, and why. Only of an address opened there: an error's
/// words may be a server's.
pub(in crate::session::pim) fn of_someone_elses<'e>(p: &quatrelle_model::pim::Pim, error: &'e str) -> Option<(&'static str, &'e str, &'e str)> {
    let kinds = [(&p.shared, "'s calendar: "), (&p.shared_books, "'s contacts: "), (&p.shared_tasks, "'s tasks: ")];
    kinds.into_iter().zip(SOMEONE_ELSES_ERRORS).find_map(|((opened, what), wording)| {
        let (who, why) = error.split_once(what)?;
        opened.iter().any(|x| x.eq_ignore_ascii_case(who)).then_some((wording, who, why))
    })
}
