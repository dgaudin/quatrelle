// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The in-memory server's invitations to calendars other people share, as `caldav-sharing.txt`
//! has them (calendarserver.org): the principal's `CS:notification-URL` (§4.1.1), the messages of
//! that collection with their `CS:notificationtype` (§4.2.1), and an answer posted to the
//! calendars' home (§5.4.1). A notification's text stays as it was sent, and it goes when it's
//! deleted, as §4 leaves it to the client.

use super::*;

const NOTIFICATIONS: &str = "/dav/notifications/me/";

/// An invitation the server holds.
#[derive(Clone, Debug)]
pub struct Held {
    pub uid: String,
    pub from: String,
    pub address: String,
    pub calendar: String,
    pub write: bool,
    /// `invite-noresponse`…, as its notification says it.
    pub state: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct Invites {
    pub held: Vec<Held>,
    /// The server says an answer in the notification itself.
    pub tells: bool,
    /// The next answer is taken and the server's own lost; or refused with this status.
    pub lose_answer: bool,
    pub refuse: Option<&'static str>,
    /// The principal says no `notification-URL`.
    pub none: bool,
    /// Where it says it is, instead of its own.
    pub elsewhere: Option<String>,
    /// Where the first one's notification is listed, instead of its own place.
    pub first_at: Option<String>,
    /// Another kind of notification, and one that can't be read, among them.
    pub others: bool,
    /// The answers posted.
    pub posted: Vec<String>,
}

type Answer = (String, Vec<(&'static str, String)>, String);

fn answer(status: &str, body: String) -> Option<Answer> {
    Some((status.to_string(), Vec::new(), body))
}

fn message(h: &Held) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><cs:notification xmlns:d=\"DAV:\" xmlns:cs=\"http://calendarserver.org/ns/\"><cs:dtstamp>20261201T100000Z</cs:dtstamp>\
         <cs:invite-notification><cs:uid>{}</cs:uid><d:href>mailto:{USER}</d:href><cs:{}/><cs:access><cs:{}/></cs:access>\
         <cs:hosturl><d:href>/dav/calendars/{}/work/</d:href></cs:hosturl>\
         <cs:organizer><d:href>mailto:{}</d:href><cs:common-name>{}</cs:common-name></cs:organizer><cs:summary>{}</cs:summary></cs:invite-notification></cs:notification>",
        esc(&h.uid),
        h.state,
        if h.write { "read-write" } else { "read" },
        esc(&h.uid),
        esc(&h.address),
        esc(&h.from),
        esc(&h.calendar)
    )
}

impl Data {
    pub(super) fn invitation_answer(&mut self, method: &str, path: &str, body: &str) -> Option<Answer> {
        let name = path.strip_prefix(NOTIFICATIONS);
        match (method, name) {
            ("PROPFIND", _) if body.contains("<cs:notification-URL/>") => {
                let at = self.invites.elsewhere.clone().unwrap_or_else(|| NOTIFICATIONS.into());
                let prop =
                    if self.invites.none { String::new() } else { format!("<cs:notification-URL><d:href>{at}</d:href></cs:notification-URL>") };
                answer("207 Multi-Status", multistatus(&[response(path, &prop)]))
            }
            ("PROPFIND", Some("")) => {
                let mut all = vec![response(NOTIFICATIONS, "<d:resourcetype><d:collection/><cs:notification/></d:resourcetype>")];
                let kind = |k: &str| format!("<d:resourcetype/><cs:notificationtype><cs:{k}/></cs:notificationtype>");
                let mut moved = self.invites.first_at.clone();
                all.extend(self.invites.held.iter().map(|h| {
                    let at = moved.take().unwrap_or_else(|| format!("{NOTIFICATIONS}{}.xml", h.uid));
                    response(&at, &kind("invite-notification"))
                }));
                if self.invites.others {
                    all.push(response(&format!("{NOTIFICATIONS}reply.xml"), &kind("invite-reply")));
                    all.push(response(&format!("{NOTIFICATIONS}broken.xml"), &kind("invite-notification")));
                }
                answer("207 Multi-Status", multistatus(&all))
            }
            ("GET", _) if self.invites.first_at.as_deref() == Some(path) => match self.invites.held.first() {
                Some(h) => answer("200 OK", message(h)),
                None => answer("404 Not Found", String::new()),
            },
            ("GET", Some("broken.xml")) => answer("200 OK", "<cs:notification><cs:invite-notification>".into()),
            ("GET", Some(file)) => match self.invites.held.iter().find(|h| file == format!("{}.xml", h.uid)) {
                Some(h) => answer("200 OK", message(h)),
                None => answer("404 Not Found", String::new()),
            },
            ("DELETE", Some(file)) => {
                self.invites.held.retain(|h| file != format!("{}.xml", h.uid));
                answer("204 No Content", String::new())
            }
            ("POST", None) if body.contains("invite-reply") => {
                self.invites.posted.push(body.to_string());
                if let Some(status) = self.invites.refuse {
                    return answer(status, String::new());
                }
                let doc = crate::ews::parse(body);
                let reply = doc.child("invite-reply")?;
                let uid = reply.text_of("in-reply-to").unwrap_or_default().to_string();
                let yes = reply.child("invite-accepted").is_some();
                let Some(h) = self.invites.held.iter_mut().find(|h| h.uid == uid) else { return answer("403 Forbidden", String::new()) };
                if self.invites.tells {
                    h.state = if yes { "invite-accepted" } else { "invite-declined" };
                }
                if std::mem::take(&mut self.invites.lose_answer) {
                    return answer("", String::new());
                }
                let made =
                    "<cs:shared-as xmlns:d=\"DAV:\" xmlns:cs=\"http://calendarserver.org/ns/\"><d:href>/dav/cal/shared/</d:href></cs:shared-as>";
                answer("200 OK", if yes { made.into() } else { String::new() })
            }
            _ => None,
        }
    }
}
