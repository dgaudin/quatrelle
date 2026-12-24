// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The Teams Meeting menu's **People outside** and **Who can present**: who comes in without waiting, and who
//! presents, for a meeting to make or one there already.

use quatrelle_engine::model::pim::teams::{MeetingAccess, MeetingRef};

use super::*;

/// Who comes in to the window's Teams meeting and who presents, as far as the window knows.
#[derive(Clone, Debug, Default)]
pub struct TeamsAccess {
    /// Chosen here for a meeting to make; none: the options' default.
    pub(crate) chosen: Option<MeetingAccess>,
    /// Asked of Teams, the answer not in: its number, the meeting, and the change (none: read).
    wait: Option<(u64, MeetingRef, Option<MeetingAccess>)>,
    /// What Teams said of a meeting.
    known: Option<(MeetingRef, MeetingAccess)>,
    /// One Teams didn't say it of: not asked again until the menu is opened again.
    unread: Option<MeetingRef>,
    /// The meeting made here was made without what was chosen.
    without: bool,
    /// What Teams didn't do, and why.
    said: Option<(&'static str, TeamsMeetingError)>,
}
