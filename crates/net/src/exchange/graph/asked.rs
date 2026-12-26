// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What's asked of a message beyond Graph's own fields (`$expand` of its extended properties),
//! longest first: with the votes, without them, then the last thing done with it alone. A
//! server that refuses one is asked the next, and what it refused isn't asked again.

use std::sync::atomic::{AtomicU8, Ordering};

/// The voting buttons (`PidLidVerbStream`), asked for with a message's details, with the last
/// thing done with it ([`VERB_EXPAND`]).
const VOTING_EXPAND: &str = "$expand=singleValueExtendedProperties($filter=id%20eq%20'Binary%20%7B00062008-0000-0000-C000-000000000046%7D%20Id%200x8520'\
     %20or%20id%20eq%20'Integer%200x1081'%20or%20id%20eq%20'SystemTime%200x1082')";
/// With what a message is, as Exchange keeps it: its class (`PidTagMessageClass`) and its icon
/// (`PidTagIconIndex`), how it asks to be treated (`PidTagSensitivity`) and until when it's worth
/// reading (`PidTagExpiryTime`).
const KINDS_VOTING_EXPAND: &str = "$expand=singleValueExtendedProperties($filter=id%20eq%20'Binary%20%7B00062008-0000-0000-C000-000000000046%7D%20Id%200x8520'\
     %20or%20id%20eq%20'Integer%200x1081'%20or%20id%20eq%20'SystemTime%200x1082'%20or%20id%20eq%20'Integer%200x1080'%20or%20id%20eq%20'String%200x001A'\
     %20or%20id%20eq%20'Integer%200x0036'%20or%20id%20eq%20'SystemTime%200x0015')";
/// With the choice a vote carries (`PidLidVerbResponse`) too.
const VOTES_VOTING_EXPAND: &str = "$expand=singleValueExtendedProperties($filter=id%20eq%20'Binary%20%7B00062008-0000-0000-C000-000000000046%7D%20Id%200x8520'\
     %20or%20id%20eq%20'Integer%200x1081'%20or%20id%20eq%20'SystemTime%200x1082'%20or%20id%20eq%20'Integer%200x1080'%20or%20id%20eq%20'String%200x001A'\
     %20or%20id%20eq%20'Integer%200x0036'%20or%20id%20eq%20'SystemTime%200x0015'\
     %20or%20id%20eq%20'String%20%7B00062008-0000-0000-C000-000000000046%7D%20Id%200x8524')";
/// The last thing done with a message, as Outlook keeps it and Graph has no field for: replied
/// to or forwarded (`PidTagLastVerbExecuted`), and when (`PidTagLastVerbExecutionTime`), asked
/// for wherever its marks are.
pub(super) const VERB_EXPAND: &str =
    "$expand=singleValueExtendedProperties($filter=id%20eq%20'Integer%200x1081'%20or%20id%20eq%20'SystemTime%200x1082')";
/// [`VERB_EXPAND`] with what the message is, for a folder's listing.
const KINDS_VERB_EXPAND: &str = "$expand=singleValueExtendedProperties($filter=id%20eq%20'Integer%200x1081'%20or%20id%20eq%20'SystemTime%200x1082'\
     %20or%20id%20eq%20'Integer%200x1080'%20or%20id%20eq%20'String%200x001A'\
     %20or%20id%20eq%20'Integer%200x0036'%20or%20id%20eq%20'SystemTime%200x0015')";
/// With its voting buttons and the choice a vote carries too.
const VOTES_VERB_EXPAND: &str = "$expand=singleValueExtendedProperties($filter=id%20eq%20'Integer%200x1081'%20or%20id%20eq%20'SystemTime%200x1082'\
     %20or%20id%20eq%20'Integer%200x1080'%20or%20id%20eq%20'String%200x001A'\
     %20or%20id%20eq%20'Integer%200x0036'%20or%20id%20eq%20'SystemTime%200x0015'\
     %20or%20id%20eq%20'Binary%20%7B00062008-0000-0000-C000-000000000046%7D%20Id%200x8520'\
     %20or%20id%20eq%20'String%20%7B00062008-0000-0000-C000-000000000046%7D%20Id%200x8524')";

/// How much is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    /// What messages are, and their votes.
    Votes,
    /// What messages are.
    Kinds,
    /// The last thing done with them alone.
    Plain,
}

impl Ask {
    /// What's asked once this one was refused.
    pub(super) fn shorter(self) -> Option<Ask> {
        match self {
            Ask::Votes => Some(Ask::Kinds),
            Ask::Kinds => Some(Ask::Plain),
            Ask::Plain => None,
        }
    }

    /// For a folder's listing.
    pub(super) fn listing(self) -> &'static str {
        match self {
            Ask::Votes => VOTES_VERB_EXPAND,
            Ask::Kinds => KINDS_VERB_EXPAND,
            Ask::Plain => VERB_EXPAND,
        }
    }

    /// For messages' details.
    pub(super) fn details(self) -> &'static str {
        match self {
            Ask::Votes => VOTES_VOTING_EXPAND,
            Ask::Kinds => KINDS_VOTING_EXPAND,
            Ask::Plain => VOTING_EXPAND,
        }
    }
}

/// What a session's server was found to take.
#[derive(Debug, Default)]
pub(super) struct Asks(AtomicU8);

impl Asks {
    pub(super) fn now(&self) -> Ask {
        match self.0.load(Ordering::Relaxed) {
            0 => Ask::Votes,
            1 => Ask::Kinds,
            _ => Ask::Plain,
        }
    }

    /// `ask` went through: a longer one refused before it isn't asked again. The log says it once.
    pub(super) fn took(&self, ask: Ask) {
        let n = ask as u8;
        if self.0.fetch_max(n, Ordering::Relaxed) < n {
            let what = if ask == Ask::Kinds { "the votes messages carry" } else { "what messages are" };
            log::warn!("Graph refused asking {what}; not asked again in this session");
        }
    }

    /// Ask by `of`, then by a shorter one each time it's `refused`; one that `took` is what's
    /// asked from then on.
    pub(super) fn each<T>(&self, of: impl Fn(Ask) -> T, refused: impl Fn(&T) -> bool, took: impl Fn(&T) -> bool) -> T {
        let mut ask = self.now();
        let mut said = of(ask);
        while refused(&said)
            && let Some(shorter) = ask.shorter()
        {
            ask = shorter;
            said = of(ask);
        }
        if took(&said) {
            self.took(ask);
        }
        said
    }
}
