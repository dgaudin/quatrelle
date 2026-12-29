// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The chat modules, Teams, Talk and Webex, which share the announcer of their new messages
//! (`announce.rs`), the list of what a conversation offers (`actions.rs`) and what is asked of
//! each in the same words (`common.rs`). The paths outside this folder are the same as before the
//! move.

use super::*;

mod actions;
mod announce;
mod common;
mod previews;
mod talk;
mod teams;
mod webex;

pub use actions::*;
pub use announce::{Announced, TeamsAnnouncement};
pub use common::{ChatService, chat_change_in};
pub use talk::{
    AgentTalk, AgentTalkDoes, AgentTalkField, AgentTalkSaid, Groups, IDLE_AWAY_SECS, OpenThread, PollMaking, Polls, PrivateReply, RingChange,
    Settling, TALK_INVITATIONS_MAX, TALK_KNOWN_MAX, TALK_NEEDS_NETWORK, TALK_NO_CHAT, TALK_ONLY_ONE, TALK_SEARCH_AGAIN, TALK_TOO_LONG, TalkBegun,
    TalkChats, TalkEntering, TalkFollowed, TalkFoundPeople, TalkHeard, TalkLaterLeft, TalkLaters, TalkListed, TalkMembers, TalkNoted, TalkParcel,
    TalkParcelLeft, TalkRing, TalkSaved, TalkSavedHow, TalkSearch, TalkSearchGroup, TalkShared, TalkSharedList, TalkStarted, TalkStarting,
    TalkUnsent, TalkVoiceSent, bounded_status,
};
pub(crate) use teams::Created;
pub(crate) use teams::TeamsPrivately;
pub(crate) use teams::default_settings;
#[cfg(test)]
pub(crate) use teams::row_scans;
pub use teams::{
    ChatMembers, PICTURE_BYTES_MAX, PICTURES_MAX, PRESENCE_MAX, ShownReaction, TEAMS_ATTACH_AGAIN, TEAMS_FILES_KEPT, TEAMS_FILES_STAY,
    TEAMS_HITS_MAX, TEAMS_LEAVE_MISSING, TEAMS_LEAVE_NEEDS, TEAMS_LEFT, TEAMS_LOCAL_REFUSALS, TEAMS_MAY_BE_IN_TEAMS, TEAMS_MEETING_ASKS_MAX,
    TEAMS_NEEDS_NETWORK, TEAMS_NO_CALL, TEAMS_NOTHING_LEFT, TEAMS_PEOPLE_KEPT, TEAMS_RANGES_MAX, TEAMS_STRANGER, TEAMS_TOO_LONG, TEAMS_TOO_MANY,
    TEAMS_TOO_MANY_DOWNLOADS, TEAMS_TOO_MANY_FILES, TeamsAuto, TeamsAutoAsk, TeamsCreating, TeamsCreation, TeamsFileState, TeamsFound,
    TeamsMeetingAsk, TeamsMeetingPath, TeamsMeetingsState, TeamsOpen, TeamsOutsider, TeamsOutsiders, TeamsPage, TeamsPeople, TeamsSaved,
    TeamsSettling, TeamsState, teams_could_run, teams_open,
};
pub(crate) use webex::WantedFile as WebexWantedFile;
pub use webex::{
    NewSend as WebexNewSend, WEBEX_MAY_BE_THERE, WEBEX_MODERATORS, WEBEX_NEEDS_NETWORK, WEBEX_TEN_EDITS, WEBEX_TOO_LONG, WebexChats, WebexFound,
    WebexStarting,
};
