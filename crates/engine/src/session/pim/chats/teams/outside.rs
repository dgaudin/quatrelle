// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Who writes to the user for the first time from another organisation, until they are accepted
//! ([`ChatRow::stranger`]). Teams has a barrier of its own, which Graph doesn't show: this one is
//! Quatrelle's.
//!
//! What is protected here, whatever the window draws: until the user accepts them, nothing goes to a
//! stranger (a message, a reaction, a call, a pin, a name: each would tell them that somebody is there), and
//! nothing they sent is opened (a file, a picture from elsewhere). What of them is read is read on this
//! computer alone: the worker, which marks it, keeps it from Teams. Leaving their group is the one thing that
//! tells them all the same, as Teams says it to everyone there: it is the user's choice, always allowed them.
//!
//! What is hostile here: a stranger's name is theirs to choose, their organisation's too, and maybe the address
//! Graph gives them ([`assumed::ADDRESS_PROVEN`]). So they are said
//! with that address ([`Session::teams_outsiders`]), or that there is none, and what is wrong with it: a name or a
//! domain that imitates one the user knows, a domain nobody had to register, the user's organisation's own. Who
//! is outside is what the worker says of a stranger, by the same rule ([`is_internal`]): a guest is.

use quatrelle_model::lookalike::SenderWarning;
use quatrelle_model::pim::teams::outside::assumed;
use quatrelle_model::pim::teams::{Member, is_internal, one_line, outside_address_ok, own_domains};

use super::*;

/// The refusal of what a stranger's conversation doesn't allow.
pub const TEAMS_STRANGER: &str = "someone outside your organization began this conversation: accept them first";
/// The refusal to accept where nobody waits for it.
const NOBODY_WAITS: &str = "nobody in that conversation waits to be accepted";
/// The refusal to accept before Teams said who it is ([`ChatRow::members_said`]).
const NOT_SAID_YET: &str = "Teams hasn't said yet who is in that conversation: accept them once it has";
/// The most people of a conversation said one by one: how many more there are is said.
const LOOKED_AT: usize = 5;
/// The domain Microsoft gives an organisation that has none of its own.
const NOT_THEIR_OWN: &str = ".onmicrosoft.com";

/// Someone of another organisation in the open conversation, as they are said before they are accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamsOutsider {
    /// Their name, on one line: what they or their organisation chose.
    pub name: String,
    /// The address Graph gives them; empty when it gives none.
    pub address: String,
    /// Their organisation has no domain of its own: the address says nothing of who it is.
    pub no_domain: bool,
    /// What doesn't add up between their name, their address and the people the user knows.
    pub warning: Option<SenderWarning>,
    /// Their name is that of a colleague the user has a conversation with.
    pub colleagues_name: bool,
    /// The address is at the user's organisation's own domain, which they aren't of.
    pub own_domain: bool,
}

/// The people of other organisations in the open conversation, as they are said before they are accepted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TeamsOutsiders {
    /// The first of them.
    pub people: Vec<TeamsOutsider>,
    /// How many more there are.
    pub more: usize,
    /// Who is in the conversation is all known, the user among them.
    pub whole: bool,
}

impl TeamsState {
    /// Refused when `chat` is a stranger's, not accepted yet.
    pub(crate) fn past_the_barrier(&self, chat: &str) -> Result<(), CmdError> {
        match self.row(chat) {
            Some(r) if r.stranger => Err(CmdError::Disabled(TEAMS_STRANGER.into())),
            _ => Ok(()),
        }
    }

    /// Whether the open conversation is a stranger's.
    pub(super) fn open_is_strangers(&self) -> bool {
        self.open.as_deref().and_then(|c| self.row(c)).is_some_and(|r| r.stranger)
    }

    /// Whether `name` is that of a colleague in a conversation of two of the list.
    fn colleagues_name(&self, name: &str) -> bool {
        self.colleagues.contains_key(&name.to_lowercase())
    }
}

impl Session {
    /// Whoever wrote to the user from outside in `chat` accepted ([`teams::Job::Vet`]): their links and
    /// files come on, and they can be answered. Shown at once, working offline too; they aren't told.
    /// Refused where nobody waits for it, and, whoever asks, until Teams said who they are, or that it doesn't say.
    pub(crate) fn teams_accept(&mut self, chat: &str) -> Result<(), CmdError> {
        let row = self.teams.index.get(chat).and_then(|&i| self.teams.rows.get_mut(i)).filter(|r| r.stranger);
        let row = row.ok_or_else(|| CmdError::Disabled(NOBODY_WAITS.into()))?;
        if !row.members_said {
            return Err(CmdError::Disabled(NOT_SAID_YET.into()));
        }
        row.stranger = false;
        self.push_job(Job::Teams { job: teams::Job::Vet { chat: chat.to_string() } });
        Ok(())
    }

    /// The people of other organisations in the open conversation, the guests of the user's among them, the first
    /// [`LOOKED_AT`]: each with the address Graph gives them, and what is wrong with them as the sender check last
    /// gathered knows it. Nobody while its members aren't here yet.
    pub fn teams_outsiders(&self) -> TeamsOutsiders {
        let (me, tenant) = (self.prefs.teams.object_id.as_str(), self.prefs.teams.tenant_id.as_str());
        let mine = |m: &Member| m.user_id.eq_ignore_ascii_case(me);
        let outside: Vec<&Member> = self.teams.members.iter().filter(|m| !mine(m) && !is_internal(m, tenant)).collect();
        let said = |m: &&Member| self.teams_outsider(&m.name, if outside_address_ok(&m.address) { &m.address } else { "" });
        TeamsOutsiders {
            people: outside.iter().take(LOOKED_AT).map(said).collect(),
            more: outside.len().saturating_sub(LOOKED_AT),
            whole: self.teams.members.iter().any(mine),
        }
    }

    /// Someone of another organisation, by their name and the address Graph gives them (empty: none), with what
    /// is wrong with them as the sender check last gathered knows it.
    pub(crate) fn teams_outsider(&self, name: &str, address: &str) -> TeamsOutsider {
        let (name, address) = (one_line(name), address.to_string());
        let from = quatrelle_model::EmailAddress::new(name.clone(), address.clone());
        let domain = address.rsplit_once('@').map(|(_, d)| d).unwrap_or_default();
        TeamsOutsider {
            no_domain: address.to_ascii_lowercase().ends_with(NOT_THEIR_OWN),
            warning: self.senders.as_ref().and_then(|s| s.check.check(&from)),
            colleagues_name: self.teams.colleagues_name(&name),
            own_domain: !assumed::ADDRESS_PROVEN && own_domains(&self.prefs.teams).iter().any(|own| own.eq_ignore_ascii_case(domain)),
            name,
            address,
        }
    }
}
