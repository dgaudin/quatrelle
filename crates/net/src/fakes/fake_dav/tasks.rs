// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The in-memory server's lists of tasks (collections that take `VTODO`): listed, read, made
//! (`MKCALENDAR`), renamed and deleted, with the answers a server gives when it's cut midway or
//! wrong.

use super::*;

/// A list of tasks, alone in its collection.
pub const LIST: &str = "/dav/cal/chores/";

/// A collection besides the first calendar.
#[derive(Clone, Debug, Default)]
pub struct TaskCollection {
    pub name: String,
    /// The kinds of items it says it takes (none: it doesn't say).
    pub comps: Vec<&'static str>,
    pub color: &'static str,
    pub read_only: bool,
}

/// What the server answers wrongly about its tasks.
#[derive(Clone, Debug, Default)]
pub struct Odd {
    /// The listing of this collection stops midway, the answer's length right.
    pub cut: Option<String>,
    /// This collection's listing doesn't name the collection itself, nor any item.
    pub empty: Option<String>,
    /// Items named without their version, and items left out of what's read (by path).
    pub untagged: Vec<String>,
    pub unread: Vec<String>,
    /// Items read are given under their address written another way (`%2e` for its dot).
    pub encoded: bool,
    /// Collections the home doesn't name, there all the same.
    pub hidden: Vec<String>,
    /// The next deletion of an item fails (503).
    pub refuse_delete: bool,
    /// An item changed since it was read isn't deleted: the next deletion answers 412.
    pub stale_deletes: bool,
    /// The next change to the collections is done and its answer lost.
    pub cut_after_change: bool,
}

/// An answer: its status line, headers and body.
type Answer = (String, Vec<(&'static str, String)>, String);

fn answer(status: &str, body: String) -> Option<Answer> {
    Some((status.to_string(), Vec::new(), body))
}

impl Data {
    /// A list of tasks at `path`.
    pub fn list(&mut self, path: &str, name: &str) {
        self.ctag += 1;
        self.task_lists.insert(path.into(), TaskCollection { name: name.into(), comps: vec!["VTODO"], ..Default::default() });
    }

    /// A collection's kinds, as its listing says them.
    pub(super) fn comps_of(comps: &[&str]) -> String {
        let each: String = comps.iter().map(|c| format!("<c:comp name=\"{c}\"/>")).collect();
        if each.is_empty() { each } else { format!("<c:supported-calendar-component-set>{each}</c:supported-calendar-component-set>") }
    }

    fn collection(&self, path: &str, c: &TaskCollection) -> String {
        let write = if c.read_only { "<d:privilege><d:read/></d:privilege>" } else { "<d:privilege><d:write/></d:privilege>" };
        let color = if c.color.is_empty() {
            String::new()
        } else {
            format!("<a:calendar-color xmlns:a=\"http://apple.com/ns/ical/\">{}</a:calendar-color>", c.color)
        };
        response(
            path,
            &format!(
                "<d:resourcetype><d:collection/><c:calendar/></d:resourcetype><d:displayname>{}</d:displayname><cs:getctag>{}</cs:getctag>{}{color}<d:current-user-privilege-set>{write}</d:current-user-privilege-set>",
                esc(&c.name),
                self.ctag,
                Self::comps_of(&c.comps)
            ),
        )
    }

    /// The lists of tasks the calendars' home names.
    pub(super) fn listed_tasks(&self) -> Vec<String> {
        self.task_lists.iter().filter(|(p, _)| !self.odd.hidden.contains(p)).map(|(p, c)| self.collection(p, c)).collect()
    }

    /// The answer to a request about tasks; none: the server's other answers have it.
    pub(super) fn tasks_answer(&mut self, method: &str, path: &str, body: &str) -> Option<Answer> {
        let own = self.task_lists.get(path).cloned();
        match method {
            "GET" => {
                let Some((etag, data)) = self.items.get(path) else { return answer("404 Not Found", String::new()) };
                return Some(("200 OK".into(), vec![("ETag", etag.clone())], data.clone()));
            }
            "DELETE" if self.odd.refuse_delete && self.items.contains_key(path) => {
                self.odd.refuse_delete = false;
                return answer("503 Service Unavailable", String::new());
            }
            "DELETE" if self.odd.stale_deletes && self.items.contains_key(path) => {
                self.odd.stale_deletes = false;
                return answer("412 Precondition Failed", String::new());
            }
            "MKCALENDAR" => {
                if own.is_some() {
                    return answer("405 Method Not Allowed", String::new());
                }
                let comps = if body.contains("VTODO") && !body.contains("VEVENT") { vec!["VTODO"] } else { vec!["VEVENT", "VTODO"] };
                self.task_lists.insert(path.into(), TaskCollection { name: displayname(body), comps, ..Default::default() });
                return self.changed("201 Created", String::new());
            }
            "PROPPATCH" if own.is_some() => {
                let name = displayname(body);
                self.task_lists.entry(path.into()).and_modify(|c| c.name = name);
                return self.changed("207 Multi-Status", multistatus(&[response(path, "<d:displayname/>")]));
            }
            "DELETE" if own.is_some() => {
                self.task_lists.remove(path);
                self.items.retain(|h, _| !h.starts_with(path));
                return self.changed("204 No Content", String::new());
            }
            _ => {}
        }
        if method == "PROPFIND" && own.is_none() && path != CAL {
            // One deleted, asked for itself.
            let calendar = path.starts_with("/dav/cal/") && path != "/dav/cal/" && !(path == HOME && self.home);
            return if calendar { answer("404 Not Found", String::new()) } else { None };
        }
        match method {
            "PROPFIND" if own.is_some() && !body.contains("getetag") => {
                let c = own.unwrap_or_default();
                answer("207 Multi-Status", multistatus(&[self.collection(path, &c)]))
            }
            "PROPFIND" if body.contains("getetag") && (own.is_some() || self.odd_at(path)) => {
                if self.odd.empty.as_deref() == Some(path) {
                    return answer("207 Multi-Status", multistatus(&[]));
                }
                let mut rs = vec![response(path, "<d:resourcetype><d:collection/><c:calendar/></d:resourcetype>")];
                for (href, (etag, _)) in self.items.iter().filter(|(h, _)| h.starts_with(path)) {
                    let tag = if self.odd.untagged.contains(href) { String::new() } else { format!("<d:getetag>{}</d:getetag>", esc(etag)) };
                    rs.push(response(href, &format!("{tag}<d:resourcetype/>")));
                }
                let mut all = multistatus(&rs);
                if self.odd.cut.as_deref() == Some(path) {
                    all.truncate(all.find("</d:response>").unwrap_or(0) + "</d:response>".len());
                }
                answer("207 Multi-Status", all)
            }
            "REPORT" if own.is_some() || (path == CAL && (self.odd.encoded || !self.odd.unread.is_empty())) => {
                let mut rs = Vec::new();
                for href in body.split("<d:href>").skip(1).filter_map(|x| x.split("</d:href>").next()) {
                    if let Some((etag, data)) = self.items.get(href).filter(|_| !self.odd.unread.iter().any(|u| u == href)) {
                        let named = if self.odd.encoded { href.replace(".ics", "%2eics") } else { href.to_string() };
                        rs.push(response(&named, &format!("<d:getetag>{}</d:getetag><c:calendar-data>{}</c:calendar-data>", esc(etag), esc(data))));
                    }
                }
                answer("207 Multi-Status", multistatus(&rs))
            }
            _ => None,
        }
    }

    fn odd_at(&self, path: &str) -> bool {
        self.odd.cut.as_deref() == Some(path) || self.odd.empty.as_deref() == Some(path) || self.odd.untagged.iter().any(|u| u.starts_with(path))
    }

    fn changed(&mut self, status: &str, body: String) -> Option<Answer> {
        self.ctag += 1;
        // Done, and never said: an answer no one can read.
        if std::mem::take(&mut self.odd.cut_after_change) {
            return answer("", String::new());
        }
        answer(status, body)
    }
}

#[cfg(test)]
mod tests;
