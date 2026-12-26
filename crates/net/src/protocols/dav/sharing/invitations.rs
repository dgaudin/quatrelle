// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Calendars shared with the account's owner on a server that waits for their answer
//! (`caldav-sharing.txt` §4 and §5.4, calendarserver.org): the invitations its notification
//! collection holds, read when the person asks, and their answer posted to their calendars' home.
//!
//! An invitation is text a stranger had the server write: read whole or not at all, its id and
//! its calendar's address kept as they are within a length or the invitation isn't listed; that
//! address is only given back to the server, never fetched. The notifications are read where the
//! account's own server is, [`MAX_SHARE_INVITATIONS`] at most.

use quatrelle_model::job::{MAX_SHARE_INVITATIONS, ShareInvitation, ShareInvitations};
use quatrelle_model::mailto::percent_decode;

use super::*;

/// The longest id of an invitation, and address of its calendar (bytes).
const ID_BYTES: usize = 1024;

/// The most notifications looked at in the collection's listing.
const LISTED_MAX: usize = 1000;

/// What became of an invitation, as its notification says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvitationState {
    Waiting,
    Accepted,
    Declined,
    /// Taken back by who sent it.
    Gone,
}

/// The invitations read, and how each stands: its id, that, and its notification's address.
#[derive(Clone, Debug, Default)]
pub struct Invitations {
    pub said: ShareInvitations,
    pub states: Vec<(String, InvitationState, String)>,
}

impl Invitations {
    pub fn state(&self, uid: &str) -> Option<InvitationState> {
        self.states.iter().find(|(id, ..)| id == uid).map(|(_, s, _)| *s)
    }

    /// Where the notification of the invitation `uid` is.
    pub fn notification(&self, uid: &str) -> Option<&str> {
        self.states.iter().find(|(id, ..)| id == uid).map(|(.., at)| at.as_str())
    }
}

/// The invitation a notification holds: `None` when it's of another kind, or can't be read whole.
pub fn invitation_in(xml: &str) -> Option<(ShareInvitation, InvitationState)> {
    // Cut midway: its root isn't closed.
    let end = xml.rfind("</").and_then(|at| xml.get(at + 2..)).and_then(|t| t.split_once('>')).map(|(name, _)| name.trim());
    if end.and_then(|n| n.rsplit(':').next()) != Some("notification") {
        return None;
    }
    let doc = crate::ews::parse(xml);
    let n = doc.child("notification")?.child("invite-notification")?;
    let state = if n.child("invite-deleted").is_some() {
        InvitationState::Gone
    } else if n.child("invite-accepted").is_some() {
        InvitationState::Accepted
    } else if n.child("invite-declined").is_some() {
        InvitationState::Declined
    } else {
        n.child("invite-noresponse").map(|_| InvitationState::Waiting)?
    };
    let organizer = n.child("organizer");
    let from = organizer.and_then(|o| o.text_of("common-name")).map(str::to_string).or_else(|| {
        let o = organizer?;
        let parts: Vec<&str> = ["first-name", "last-name"].iter().filter_map(|p| o.text_of(p)).collect();
        Some(parts.join(" "))
    });
    let by = organizer.and_then(|o| o.text_of("href")).unwrap_or("");
    let invitation = ShareInvitation {
        uid: exact(n.text_of("uid")?, ID_BYTES)?,
        host: exact(n.child("hosturl").map(href_of)?, ID_BYTES)?,
        to: exact(n.text_of("href")?, ID_BYTES)?,
        from: shown_name(&from.unwrap_or_default()),
        // Who it's from is what the answer is given on: one that can't be shown isn't listed.
        address: exact(mailto(by).unwrap_or(by), PERMISSION_EXTERNAL_BYTES)?,
        calendar: shown_name(n.text_of("summary").unwrap_or("")),
        write: n.child("access").is_some_and(|a| a.child("read-write").is_some()),
    };
    Some((invitation, state))
}

/// The invitations among a notification collection's listing (`notificationtype`), and those
/// whose kind isn't said; the second is whether there were more than are looked at.
pub fn notifications_in(xml: &str) -> Result<(Vec<String>, bool)> {
    if !whole(xml) {
        return Err(NetError::Protocol("the server's answer was cut midway".into()));
    }
    let doc = crate::ews::parse(xml);
    let mut out = Vec::new();
    let listed = doc.child("multistatus").into_iter().flat_map(|m| m.children("response"));
    for r in listed.take(LISTED_MAX) {
        let props: Vec<&El> = r.children("propstat").filter_map(|p| p.child("prop")).collect();
        let collection = props.iter().filter_map(|p| p.child("resourcetype")).any(|t| t.child("collection").is_some());
        let kind = props.iter().find_map(|p| p.child("notificationtype")).and_then(|k| k.kids.first());
        let Some(href) = r.text_of("href").and_then(|h| exact(h, ID_BYTES)) else { continue };
        if collection || kind.is_some_and(|k| k.name != "invite-notification") {
            continue;
        }
        if out.len() >= MAX_SHARE_INVITATIONS {
            return Ok((out, true));
        }
        out.push(href);
    }
    Ok((out, false))
}

/// The name a calendar accepted is given among the person's own: the one it was sent with, which
/// is a stranger's choice, and the address it's from; numbered when one of `own` has it already.
pub fn accepted_name(to: &ShareInvitation, own: &[String]) -> String {
    let named = if to.calendar.is_empty() { to.address.clone() } else { format!("{} ({})", to.calendar, to.address) };
    let taken: std::collections::HashSet<String> = own.iter().map(|o| plain_name(o).to_lowercase()).collect();
    // One more number than there are names: one of them is free.
    let mut all = std::iter::once(named.clone()).chain((2..=taken.len().saturating_add(1)).map(|n| format!("{named} {n}")));
    all.find(|n| !taken.contains(&n.to_lowercase())).unwrap_or(named)
}

/// The body of an answer to `to` (§5.4.1): accepted under a name ([`accepted_name`]), or declined.
pub fn reply_xml(to: &ShareInvitation, accepted: Option<&str>) -> String {
    let said = if accepted.is_some() { "<cs:invite-accepted/>" } else { "<cs:invite-declined/>" };
    let name = accepted.map(|n| format!("<cs:summary>{}</cs:summary>", xml_escape(n))).unwrap_or_default();
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><cs:invite-reply xmlns:d=\"{DAV}\" xmlns:cs=\"{CS}\"><d:href>{}</d:href>{said}\
         <cs:hosturl><d:href>{}</d:href></cs:hosturl><cs:in-reply-to>{}</cs:in-reply-to>{name}</cs:invite-reply>",
        xml_escape(&to.to),
        xml_escape(&to.host),
        xml_escape(&to.uid)
    )
}

/// Whether `url` is right in `collection`, on the same server: one name more, that no server
/// reads as a way out of it. What's deleted once answered is one of these alone.
fn right_in(collection: &str, url: &str) -> bool {
    let (Ok(collection), Ok(url)) = (Url::parse(collection), Url::parse(url)) else { return false };
    let names = |path: &str| path.split('/').map(percent_decode).collect::<Vec<_>>();
    let (base, all) = (names(collection.path.trim_end_matches('/')), names(&url.path));
    let Some((last, before)) = all.split_last() else { return false };
    collection.origin() == url.origin()
        && before == base.as_slice()
        && !matches!(last.as_str(), "" | "." | "..")
        && !last.contains(['/', '\\', '?'])
        && !last.chars().any(char::is_control)
}

impl Dav {
    /// The invitations the server holds for the owner of the calendars at `home`.
    pub fn invitations(&self, home: &str) -> Result<Invitations> {
        let (items, at) = self.propfind(home, "0", "<d:current-user-principal/>")?;
        let me = items.iter().find_map(|i| i.hrefs.get("current-user-principal").and_then(|h| h.first())).cloned();
        let me = self.absolute(&at, &me.ok_or_else(|| NetError::No("the server doesn't say whose calendars these are".into()))?)?;
        let (items, at) = self.propfind(&me, "0", "<cs:notification-URL/>")?;
        let url = items.iter().flat_map(|i| &i.hrefs).filter(|(k, _)| k.eq_ignore_ascii_case("notification-url")).find_map(|(_, h)| h.first());
        let Some(url) = url.filter(|u| !u.is_empty()) else {
            return Ok(Invitations { said: ShareInvitations { by_itself: true, ..Default::default() }, ..Default::default() });
        };
        let url = self.absolute(&at, url)?;
        let own = Url::parse(&at)?.origin();
        let on_it = |u: &str| Url::parse(u).is_ok_and(|u| u.origin() == own);
        if !on_it(&url) {
            return Err(NetError::Protocol("the server keeps its invitations somewhere else".into()));
        }
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><d:propfind xmlns:d=\"{DAV}\" xmlns:cs=\"{CS}\"><d:prop><d:resourcetype/><cs:notificationtype/></d:prop></d:propfind>"
        );
        let (resp, at) = self.answered("PROPFIND", &url, Some("1"), &body, &[])?;
        if resp.status != 207 {
            return Err(NetError::No(format!("the server didn't list its invitations (HTTP {})", resp.status)));
        }
        if !on_it(&at) {
            return Err(NetError::Protocol("the server keeps its invitations somewhere else".into()));
        }
        let (hrefs, more) = notifications_in(&String::from_utf8_lossy(&resp.body))?;
        let mut out = Invitations { said: ShareInvitations { more, ..Default::default() }, ..Default::default() };
        for href in hrefs {
            let Some(url) = self.absolute(&at, &href).ok().filter(|u| right_in(&at, u)) else {
                out.said.unread += 1;
                continue;
            };
            let (resp, _) = self.answered("GET", &url, None, "", &[])?;
            // Answered elsewhere since it was listed.
            if matches!(resp.status, 404 | 410) {
                continue;
            }
            let read = (resp.status == 200).then(|| invitation_in(&String::from_utf8_lossy(&resp.body))).flatten();
            let Some((invitation, state)) = read else {
                out.said.unread += 1;
                continue;
            };
            if out.state(&invitation.uid).is_some() {
                continue;
            }
            out.states.push((invitation.uid.clone(), state, url));
            if state == InvitationState::Waiting {
                out.said.waiting.push(invitation);
            }
        }
        Ok(out)
    }

    /// Accept `to` (`own`: the names of the person's calendars, which it doesn't take) or decline
    /// it, in one request sent once to the calendars' home.
    pub fn answer_invitation(&self, home: &str, to: &ShareInvitation, accept: bool, own: &[String]) -> Result<()> {
        let name = accept.then(|| accepted_name(to, own));
        let (resp, _) = self.answered("POST", home, None, &reply_xml(to, name.as_deref()), &[])?;
        match resp.status {
            200..=299 => Ok(()),
            403 => Err(NetError::No(format!("the server refused ({})", forbidden(&resp.body)))),
            s => Err(NetError::No(format!("the server didn't take the answer (HTTP {s})"))),
        }
    }

    /// Take away the notification at `url`, once its invitation is answered (§4: a client does
    /// when it has dealt with it).
    pub fn forget_notification(&self, url: &str) -> Result<()> {
        let (resp, _) = self.answered("DELETE", url, None, "", &[])?;
        match resp.status {
            200..=299 | 404 | 410 => Ok(()),
            s => Err(NetError::No(format!("the server answered HTTP {s}"))),
        }
    }
}

#[cfg(test)]
mod tests;
