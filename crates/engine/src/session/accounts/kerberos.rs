// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! `account.findKdcs`: what a Kerberos sign-in would need for an address — the realm proposed
//! and the domain controllers the realm's DNS names — asked of the Autodiscover candidates
//! without any credential being sent (the network layer's `Job::FindKdcs`). The answer is kept
//! as the latest proposal for the address.

use super::*;
use quatrelle_model::addr::kerberos::KerberosProposal;

impl Session {
    /// Ask the network layer what a Kerberos sign-in would need for `email` signed in as `user`
    /// (`account`: what the trust is built from; it needn't be saved yet): no credential is
    /// sent. The answer comes as [`Event::KdcsProposed`]; the number returned is the lookup's.
    pub fn find_kdcs(&mut self, email: String, user: String, account: AccountConfig) -> u64 {
        let n = self.kdcs_proposals.len() as u64 + 1;
        self.jobs.push(Job::FindKdcs { email: email.clone(), user, account: Box::new(account) });
        n
    }

    /// The network layer's answer: kept as the latest proposal for the address.
    pub(crate) fn kdcs_proposed(&mut self, email: String, proposal: Option<KerberosProposal>) {
        self.kdcs_proposals.insert(email.trim().to_ascii_lowercase(), proposal);
    }

    /// The latest proposal for an address, once answered (`account.findKdcs`).
    pub fn kdcs_proposal(&self, email: &str) -> Option<&Option<KerberosProposal>> {
        self.kdcs_proposals.get(&email.trim().to_ascii_lowercase())
    }
}
