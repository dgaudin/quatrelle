// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: the calendars shared with its owner that its CalDAV server holds until
//! they answer. An answer goes once, to an invitation the server still holds as it was shown;
//! read again after, so an answer that got lost is settled by what the server says.

use quatrelle_model::job::{INVITATION_CHANGED, ShareAnswer, ShareInvitations};

use super::*;
use crate::dav::{InvitationState, Invitations};

/// `answer` given to what `read` says is held, then read again.
fn answered(
    read: impl Fn() -> Result<Invitations>,
    write: impl Fn(&ShareAnswer) -> Result<()>,
    forget: impl Fn(&str) -> Result<()>,
    answer: Option<ShareAnswer>,
) -> (Option<ShareInvitations>, bool, Option<NetError>) {
    let now = match read() {
        Ok(now) => now,
        Err(e) => return (None, false, Some(e)),
    };
    let Some(answer) = answer else { return (Some(now.said), false, None) };
    if !now.said.waiting.contains(&answer.to) {
        return (Some(now.said), false, Some(NetError::Refused(INVITATION_CHANGED.into())));
    }
    match write(&answer) {
        Ok(()) => {
            // Its notification stays as it was sent on some servers: dealt with, it goes.
            if let Some(at) = now.notification(&answer.to.uid)
                && let Err(e) = forget(at)
            {
                log::info!("an answered invitation's notification stays: {e}");
            }
            match read() {
                Ok(mut after) => {
                    after.said.waiting.retain(|i| i.uid != answer.to.uid);
                    (Some(after.said), true, None)
                }
                Err(e) => (None, true, Some(e)),
            }
        }
        Err(why) => match read() {
            Ok(after) => {
                let wanted = if answer.accept { InvitationState::Accepted } else { InvitationState::Declined };
                let done = after.state(&answer.to.uid) == Some(wanted);
                (Some(after.said), done, (!done).then_some(why))
            }
            Err(_) => (None, false, Some(why)),
        },
    }
}

impl Worker {
    pub(in crate::worker) fn share_invitations(&mut self, ask: u64, answer: Option<ShareAnswer>) {
        let pim = self.load_pim();
        let home = pim.caldav_home.clone().filter(|h| !h.is_empty() && self.acc.ews.is_none() && self.acc.graph.is_none());
        let session = home.ok_or_else(|| NetError::No("this account's calendars aren't on a CalDAV server".into()));
        let (read, done, error) = match session.and_then(|home| Ok((self.dav_signed_in(&pim)?, home))) {
            Ok((dav, home)) => {
                let own: Vec<String> = pim.calendars.iter().map(|c| c.name.clone()).collect();
                answered(|| dav.invitations(&home), |a| dav.answer_invitation(&home, &a.to, a.accept, &own), |at| dav.forget_notification(at), answer)
            }
            Err(e) => (None, false, Some(e)),
        };
        log::info!("{}: calendars shared with it: {} waiting", self.acc.id, read.as_ref().map_or(0, |r| r.waiting.len()));
        self.sink.emit(Event::ShareInvitations { account: self.id(), ask, read, done, error: error.map(|e| e.to_string()) });
    }
}

#[cfg(test)]
mod tests;
