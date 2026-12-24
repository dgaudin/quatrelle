// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Who writes for the first time from another organisation, and the user's word on them. Not written
//! yet: no chat is a stranger's ([`ChatRow::stranger`]), so there is nobody to accept.
//!
//! [`ChatRow::stranger`]: quatrelle_model::pim::teams::ChatRow::stranger

use super::*;

/// [`Job::Vet`]: the user accepts whoever wrote to them from outside in `chat`. Nothing is changed, and
/// nothing asked of Teams.
///
/// [`Job::Vet`]: quatrelle_model::pim::teams::Job::Vet
pub(crate) fn vet(w: &mut Worker, chat: &str) {
    log::warn!("teams: accepting someone outside the organisation isn't written yet ({})", w.hashed(chat));
}
