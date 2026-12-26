// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The in-memory server's sharing, in either dialect: Nextcloud's `oc:share` and `oc:invite`
//! (github.com/nextcloud/calendar/wiki/Nextcloud-specific-properties), whose people are
//! principals it searches, someone it doesn't know left out without a word; CalendarServer's
//! `CS:share`, `CS:invite`, `CS:allowed-sharing-modes` and `CS:publish-url`
//! (`caldav-sharing.txt` §5.2 and §5.3), whose people are addresses that wait to accept.

use super::*;
use crate::dav::Dialect;

const ME: &str = "/dav/principals/users/me/";

/// Someone a collection is shared with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Given {
    pub href: String,
    pub name: String,
    pub write: bool,
    /// Their answer as CalendarServer lists it (`invite-noresponse`…).
    pub state: &'static str,
}

/// How the server shares.
#[derive(Clone, Debug, Default)]
pub struct Shares {
    /// None: it doesn't.
    pub dialect: Option<Dialect>,
    /// Whom each collection is shared with, by its path.
    pub with: BTreeMap<String, Vec<Given>>,
    /// The collections a public link reads, those that are someone else's, those that can't be
    /// shared.
    pub public: Vec<String>,
    pub not_mine: Vec<String>,
    pub fixed: Vec<String>,
    /// Its people and groups: path, name, address (none for a group).
    pub people: Vec<(String, String, String)>,
    /// The next share is done and its answer lost; or refused with this status.
    pub lose_answer: bool,
    pub refuse: Option<&'static str>,
    /// The listing stops midway.
    pub cut: bool,
    /// The bodies posted.
    pub posted: Vec<String>,
}

type Answer = (String, Vec<(&'static str, String)>, String);

fn answer(status: &str, body: String) -> Option<Answer> {
    Some((status.to_string(), Vec::new(), body))
}

impl Data {
    /// Nextcloud, with Ana, Bo and a group among its people.
    pub fn shares_as_nextcloud(&mut self) {
        self.shares.dialect = Some(Dialect::Nextcloud);
        self.shares.people = vec![
            (ME.into(), "Me".into(), USER.into()),
            ("/dav/principals/users/ana/".into(), "Ana Diaz".into(), "ana@studio.example".into()),
            ("/dav/principals/users/bo%40studio/".into(), "Bo".into(), String::new()),
            ("/dav/principals/groups/team/".into(), "Team".into(), String::new()),
        ];
    }

    pub(super) fn sharing_answer(&mut self, method: &str, path: &str, body: &str) -> Option<Answer> {
        let dialect = self.shares.dialect;
        match method {
            "PROPFIND" if body.contains("<s:invite/>") => {
                let asked = if body.contains("xmlns:s=\"http://owncloud.org/ns\"") { Dialect::Nextcloud } else { Dialect::CalendarServer };
                if !(path == CAL || path == BOOK || path == HOME || self.task_lists.contains_key(path)) {
                    return answer("404 Not Found", String::new());
                }
                let mine = !self.shares.not_mine.iter().any(|p| p == path);
                let owner = if mine { ME } else { "/dav/principals/users/cy/" };
                let mut props = format!(
                    "<d:resourcetype><d:collection/>{}</d:resourcetype><d:displayname>Work &amp; more</d:displayname><d:owner><d:href>{owner}</d:href></d:owner><d:current-user-principal><d:href>{ME}</d:href></d:current-user-principal>",
                    if mine || dialect != Some(Dialect::CalendarServer) { "" } else { "<cs:shared/>" }
                );
                if dialect == Some(asked) {
                    let users: String = self
                        .shares
                        .with
                        .get(path)
                        .into_iter()
                        .flatten()
                        .map(|g| {
                            format!(
                                "<s:user><d:href>{}</d:href><s:common-name>{}</s:common-name><s:{}/><s:access>{}</s:access></s:user>",
                                esc(&g.href),
                                esc(&g.name),
                                g.state,
                                if g.write { "<s:read-write/>" } else { "<s:read/>" }
                            )
                        })
                        .collect();
                    let ns = if asked == Dialect::Nextcloud { "http://owncloud.org/ns" } else { "http://calendarserver.org/ns/" };
                    props.push_str(&format!("<s:invite xmlns:s=\"{ns}\">{users}</s:invite>"));
                    if asked == Dialect::CalendarServer {
                        let can = if self.shares.fixed.iter().any(|p| p == path) { "" } else { "<cs:can-be-shared/>" };
                        props.push_str(&format!("<cs:allowed-sharing-modes>{can}</cs:allowed-sharing-modes>"));
                    }
                }
                if self.shares.public.iter().any(|p| p == path) {
                    props.push_str("<cs:publish-url><d:href>https://cloud.example/p/abc</d:href></cs:publish-url>");
                }
                let mut reply = multistatus(&[response(path, &props)]);
                if self.shares.cut {
                    reply.truncate(reply.len() / 2);
                }
                answer("207 Multi-Status", reply)
            }
            "POST" if body.contains(":share") => {
                self.shares.posted.push(body.to_string());
                if let Some(status) = self.shares.refuse {
                    return answer(status, String::new());
                }
                let ns = match dialect {
                    Some(Dialect::Nextcloud) => "http://owncloud.org/ns",
                    Some(Dialect::CalendarServer) => "http://calendarserver.org/ns/",
                    None => return answer("501 Not Implemented", String::new()),
                };
                if !body.contains(ns) {
                    return answer("501 Not Implemented", String::new());
                }
                let doc = crate::ews::parse(body);
                let share = doc.child("share")?;
                let known: Vec<String> =
                    self.shares.people.iter().map(|(p, ..)| p.replace("/dav/", "principal:").trim_end_matches('/').replace("%40", "@")).collect();
                let names: Vec<String> = self.shares.people.iter().map(|(_, n, _)| n.clone()).collect();
                let with = self.shares.with.entry(path.to_string()).or_default();
                for step in &share.kids {
                    let href = step.text_of("href").unwrap_or_default().to_string();
                    let at = with.iter().position(|g| g.href == href);
                    if step.name == "remove" {
                        if let Some(at) = at {
                            with.remove(at);
                        }
                        continue;
                    }
                    let write = step.child("read-write").is_some();
                    let (name, state) = if dialect == Some(Dialect::Nextcloud) {
                        // Nobody there by that name: left out, nothing said.
                        let Some(i) = known.iter().position(|k| *k == href) else { continue };
                        (names.get(i).cloned().unwrap_or_default(), "invite-accepted")
                    } else {
                        (String::new(), "invite-noresponse")
                    };
                    match at.and_then(|at| with.get_mut(at)) {
                        Some(g) => g.write = write,
                        None => with.push(Given { href, name, write, state }),
                    }
                }
                if std::mem::take(&mut self.shares.lose_answer) {
                    return answer("", String::new());
                }
                answer("200 OK", String::new())
            }
            "PROPFIND" if path == ME && body.contains("principal-collection-set") => {
                let sets = "<d:principal-collection-set><d:href>/dav/principals/users/</d:href><d:href>/dav/principals/groups/</d:href></d:principal-collection-set>";
                answer("207 Multi-Status", multistatus(&[response(path, sets)]))
            }
            "PROPFIND" if dialect.is_some() && body.contains("<d:prop><d:current-user-principal/></d:prop>") => {
                let me = format!("<d:current-user-principal><d:href>{ME}</d:href></d:current-user-principal>");
                answer("207 Multi-Status", multistatus(&[response(path, &me)]))
            }
            "REPORT" if dialect.is_some() && body.contains("principal-property-search") && !body.contains("<d:match>ROOM") => {
                let wanted = body.split("<d:match>").nth(1)?.split("</d:match>").next()?.to_lowercase();
                let found: Vec<String> = self
                    .shares
                    .people
                    .iter()
                    .filter(|(_, name, email)| name.to_lowercase().contains(&wanted) || email.contains(&wanted))
                    .map(|(href, name, email)| {
                        let mail = if email.is_empty() { String::new() } else { format!("<d:href>mailto:{email}</d:href>") };
                        let props = format!("<d:displayname>{}</d:displayname><c:calendar-user-address-set><d:href>{href}</d:href>{mail}</c:calendar-user-address-set>", esc(name));
                        response(href, &props)
                    })
                    .collect();
                answer("207 Multi-Status", multistatus(&found))
            }
            _ => self.invitation_answer(method, path, body),
        }
    }
}
