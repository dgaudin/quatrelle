// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! `account.findKdcs`: what a Kerberos sign-in would need for an address — the realm proposed
//! and the domain controllers the realm's DNS names — asked of the Autodiscover candidates
//! without any credential being sent (the network layer's `Job::FindKdcs`). The answer is kept
//! as the latest proposal for the address.

use super::*;
use quatrelle_model::addr::kerberos::KerberosProposal;

/// The most addresses whose proposal is kept: past it, the oldest goes.
const KDCS_PROPOSALS_MAX: usize = 32;

impl Session {
    /// Ask the network layer what a Kerberos sign-in would need for `email` signed in as `user`
    /// (`account`: what the trust is built from; it needn't be saved yet): no credential is
    /// sent. The answer comes as [`Event::KdcsProposed`]; the number returned is the lookup's.
    pub fn find_kdcs(&mut self, email: String, user: String, account: AccountConfig) -> u64 {
        self.kdcs_asked = self.kdcs_asked.saturating_add(1);
        self.jobs.push(Job::FindKdcs { email: email.clone(), user, account: Box::new(account) });
        self.kdcs_asked
    }

    /// The network layer's answer: kept as the latest proposal for the address, the oldest
    /// address going past [`KDCS_PROPOSALS_MAX`].
    pub(crate) fn kdcs_proposed(&mut self, email: String, proposal: Option<KerberosProposal>) {
        let email = email.trim().to_ascii_lowercase();
        self.kdcs_proposals.retain(|(e, _)| *e != email);
        while self.kdcs_proposals.len() >= KDCS_PROPOSALS_MAX {
            self.kdcs_proposals.pop_front();
        }
        self.kdcs_proposals.push_back((email, proposal));
    }

    /// The latest proposal for an address, once answered (`account.findKdcs`).
    pub fn kdcs_proposal(&self, email: &str) -> Option<&Option<KerberosProposal>> {
        let email = email.trim().to_ascii_lowercase();
        self.kdcs_proposals.iter().find(|(e, _)| *e == email).map(|(_, p)| p)
    }
}
