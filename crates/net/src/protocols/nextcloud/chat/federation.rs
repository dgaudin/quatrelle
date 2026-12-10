// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The invitations to rooms of other servers: listed, accepted, declined.

use quatrelle_model::pim::talk::TalkInvitation;

use super::*;

/// The path of the invitations (API v1).
const INVITATION: &str = "apps/spreed/api/v1/federation/invitation";
/// The most invitations kept.
const MAX_INVITATIONS: usize = 100;

impl Nextcloud {
    /// The invitations waiting for an answer.
    pub fn talk_invitations(&self) -> Result<Vec<TalkInvitation>, NextcloudError> {
        let r = self.ocs("GET", INVITATION, &[], WITHIN)?;
        invitations_of(&r.body)
    }

    /// Accept (`accept`) or decline an invitation. A room accepted is in the list of rooms after.
    pub fn talk_answer(&self, id: i64, accept: bool) -> Result<(), NextcloudError> {
        if id <= 0 {
            return Err(NextcloudError::Failed("not a Talk invitation".into()));
        }
        let method = if accept { "POST" } else { "DELETE" };
        match self.ocs(method, &format!("{INVITATION}/{id}"), &[], WITHIN) {
            Err(NextcloudError::Refused { status: 404, .. }) => Err(NextcloudError::Gone),
            r => r.map(|_| ()),
        }
    }
}

/// The invitations of an answer: those still waiting (state 0), at most [`MAX_INVITATIONS`];
/// one without a plain remote token or a number is left out. A fuzz target.
pub fn invitations_of(body: &[u8]) -> Result<Vec<TalkInvitation>, NextcloudError> {
    let data = ocs_data(body)?;
    let list = data.as_array().map(|all| all.iter().filter_map(invitation_of).take(MAX_INVITATIONS).collect()).unwrap_or_default();
    Ok(list)
}

fn invitation_of(v: &Value) -> Option<TalkInvitation> {
    let id = int(v.get("id"));
    let remote_token = text(v.get("remoteToken"));
    if id <= 0 || !valid_token(remote_token) || int(v.get("state")) != 0 {
        return None;
    }
    let inviter = [text(v.get("inviterDisplayName")), text(v.get("inviterCloudId"))].into_iter().map(one_line).find(|n| !n.is_empty());
    Some(TalkInvitation {
        id,
        server: word(text(v.get("remoteServerUrl")), MAX_WORD),
        room: one_line(text(v.get("roomName"))),
        inviter: inviter.unwrap_or_default(),
        remote_token: remote_token.into(),
    })
}
