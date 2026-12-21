// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The user's work time on a CalDAV server that schedules (RFC 7953 §7): the
//! `calendar-availability` property of their scheduling inbox (RFC 6638 §2.2), a `VAVAILABILITY`
//! its free/busy answers follow (Nextcloud, Stalwart). SOGo refuses the property; Radicale has no
//! inbox.
//!
//! Every request here goes to the origin the account's calendars are at (their home), following
//! no redirect: an inbox or a principal the server names on another server, even one the account
//! trusts, is `Untrusted` and has nothing sent to it, so the password goes nowhere else. Only
//! over https, but on this computer itself. Answers are read up to [`ANSWER_MAX`]: the value
//! itself is at most [`ical::AVAILABILITY_MAX`].
//!
//! What's there is read before anything is written, and written over under the `UID` it had.
//! One Quatrelle can't hold as a work week (a holiday beside it) is never written over: why is
//! said instead. Quatrelle's is written only while the server's is still as the engine saw it
//! (`seen`, compared with [`WorkHours::same`], so the one read on 31 December is the one read on
//! 1 January). A server that refused to keep one (403, 405) isn't asked to again.
//!
//! The read and the write are two requests: a change made on the server between them (in its own
//! settings) is written over. A `PROPPATCH` takes no condition on a property (an `If-Match` would
//! be on the inbox, not on what it keeps): the moment is a fraction of a second, a change made by
//! hand rarely falls in it, and what's kept is read again after the write.

use quatrelle_model::ical;
use quatrelle_model::pim::work_hours::WorkHours;

use super::*;

/// The `UID` Quatrelle's work time is written with, where the server's had none.
const UID: &str = "quatrelle-work-time";
/// The largest answer read here: a work time escaped in XML, with room to spare.
const ANSWER_MAX: usize = 1 << 20;
/// Why a calendar server's work time isn't read or set: it keeps none.
pub const KEEPS_NONE: &str = "this account's server keeps no work time";

impl Dav {
    /// A request to `url`, which must be on `home`'s origin and a site the account trusts,
    /// following no redirect.
    fn own(&self, home: &str, method: &str, url: &str, depth: Option<&str>, body: &str) -> Result<Response> {
        let (home_url, to) = (Url::parse(home)?, Url::parse(url)?);
        self.reachable(&to)?;
        if to.origin() != home_url.origin() {
            return Err(NetError::Untrusted { site: safe_host(&to).map(|h| site(&h)).unwrap_or_default() });
        }
        if !to.https && !on_this_computer(&to.host) {
            return Err(NetError::No("the calendar server isn't on https: Quatrelle won't send the password for its work time".into()));
        }
        let mut req = Request {
            method: method.into(),
            url: format!("{}{}", to.origin(), to.path),
            headers: vec![("Content-Type".into(), "application/xml; charset=utf-8".to_string().into())],
            body: body.as_bytes().to_vec().into(),
            max: ANSWER_MAX,
            ..Default::default()
        };
        if let Some(d) = depth {
            req = req.header("Depth", d);
        }
        let resp = self.send(req, &to)?;
        if resp.status == 401 {
            return Err(NetError::Auth("the calendar server refused the user name or password".into()));
        }
        if (300..400).contains(&resp.status) {
            return Err(NetError::No(format!("the calendar server sent the work time elsewhere (HTTP {})", resp.status)));
        }
        Ok(resp)
    }

    /// A one-level `PROPFIND` of `props` on `url` (on `home`'s origin): what it found.
    fn own_props(&self, home: &str, url: &str, props: &str) -> Result<Vec<Item>> {
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><d:propfind xmlns:d=\"{DAV}\" xmlns:c=\"{CALDAV}\"><d:prop>{props}</d:prop></d:propfind>"
        );
        let resp = self.own(home, "PROPFIND", url, Some("0"), &body)?;
        if resp.status != 207 {
            return Err(failed(format!("PROPFIND answered HTTP {}", resp.status), resp.status));
        }
        Ok(multistatus(&String::from_utf8_lossy(&resp.body)))
    }

    /// The address property `name` names, made absolute and kept on `home`'s origin.
    fn own_href(&self, home: &str, url: &str, prop: &str, name: &str) -> Result<Option<String>> {
        let items = self.own_props(home, url, prop)?;
        let Some(href) = items.iter().find_map(|i| i.hrefs.get(name).and_then(|h| h.first())) else { return Ok(None) };
        let at = self.absolute(url, href)?;
        let to = Url::parse(&at)?;
        if to.origin() != Url::parse(home)?.origin() {
            return Err(NetError::Untrusted { site: safe_host(&to).map(|h| site(&h)).unwrap_or_default() });
        }
        Ok(Some(at))
    }

    /// The user's scheduling inbox, from where their calendars are (`home`): their principal's
    /// `schedule-inbox-URL`, both on the home's origin; `None` when the server names none.
    pub fn inbox(&self, home: &str) -> Result<Option<String>> {
        let Some(principal) = self.own_href(home, home, "<d:current-user-principal/>", "current-user-principal")? else { return Ok(None) };
        self.own_href(home, &principal, "<c:schedule-inbox-URL/>", "schedule-inbox-url")
    }

    /// The work time the `inbox` keeps, with its availability's `UID`: `None` when it keeps
    /// none; an error for one Quatrelle can't hold as a work week, to be left as it is.
    pub fn work_time(&self, home: &str, inbox: &str, now: i64) -> Result<Option<(WorkHours, Option<String>)>> {
        kept_in(&self.own_props(home, inbox, "<c:calendar-availability/>")?, now)
    }

    /// Set the work time the `inbox` keeps to `work`, over whatever it keeps, under the `uid` it
    /// had: the status of a server that wouldn't (`Err` inside: SOGo's 403).
    pub fn set_work_time(&self, home: &str, inbox: &str, work: &WorkHours, uid: Option<&str>, now: i64) -> Result<std::result::Result<(), u16>> {
        let value = ical::write_availability(work, uid.unwrap_or(UID), now);
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><d:propertyupdate xmlns:d=\"{DAV}\" xmlns:c=\"{CALDAV}\"><d:set><d:prop><c:calendar-availability>{}</c:calendar-availability></d:prop></d:set></d:propertyupdate>",
            in_xml(&value)
        );
        let resp = self.own(home, "PROPPATCH", inbox, None, &body)?;
        Ok(match resp.status {
            // A multistatus says how the property went (RFC 4918 §9.2.1).
            207 => proppatch_status(&String::from_utf8_lossy(&resp.body)),
            200 | 204 => Ok(()),
            s => Err(s),
        })
    }

    /// The work time the calendar server keeps, first set to `set` when given and the server's
    /// is still as `seen` (`None`: it had none): what it keeps (read again once written), and
    /// whether it was written. Never written over one Quatrelle can't hold (why is the error),
    /// nor once the server refused to keep one (`refused`, set by a 403 or a 405).
    pub fn keep_work_time(
        &self,
        home: &str,
        set: Option<&WorkHours>,
        seen: Option<&WorkHours>,
        refused: &mut bool,
        now: i64,
    ) -> Result<(Option<WorkHours>, bool)> {
        let Some(inbox) = self.inbox(home)? else { return Err(NetError::No(KEEPS_NONE.into())) };
        let (there, uid) = self.work_time(home, &inbox, now)?.unzip();
        // Changed there since it was read: what's there now, not written over.
        let Some(work) = set.filter(|_| match (&there, seen) {
            (None, None) => true,
            (Some(a), Some(b)) => a.same(b),
            _ => false,
        }) else {
            return Ok((there, false));
        };
        if *refused {
            return Err(NetError::No(KEEPS_NONE.into()));
        }
        match self.set_work_time(home, &inbox, work, uid.flatten().as_deref(), now)? {
            Ok(()) => Ok((self.work_time(home, &inbox, now)?.map(|(w, _)| w), true)),
            // SOGo says it schedules, then refuses the property: not asked again.
            Err(status @ (403 | 405)) => {
                *refused = true;
                Err(NetError::No(format!("the calendar server doesn't keep a work time (HTTP {status})")))
            }
            // A server error, or one too busy, may pass: tried again with the next sync. Anything
            // else (a conflict, a multistatus that says nothing) is said, and tried again only
            // when asked again.
            Err(status) => Err(failed(format!("the calendar server didn't keep the work time (HTTP {status})"), status)),
        }
    }
}

/// A status that isn't what was asked for: one that may pass (a server error, a timeout, too many
/// requests) as an answer to try again later; any other, a refusal.
fn failed(why: String, status: u16) -> NetError {
    if status >= 500 || matches!(status, 408 | 429) { NetError::Later(why) } else { NetError::No(why) }
}

/// The work time a `PROPFIND`'s answer gives, with its `UID` (CDATA and escaped text read alike).
fn kept_in(items: &[Item], now: i64) -> Result<Option<(WorkHours, Option<String>)>> {
    let Some(value) = items.iter().find_map(|i| i.props.get("calendar-availability")).filter(|v| !v.trim().is_empty()) else {
        return Ok(None);
    };
    let work = ical::read_availability(value, now).map_err(NetError::No)?;
    Ok(work.map(|w| (w, ical::availability_uid(value))))
}

/// A value as XML text: its line ends kept whole (a bare carriage return would be read as a line
/// feed, RFC 4918 leaving it to XML).
fn in_xml(value: &str) -> String {
    xml_escape(value).replace('\r', "&#13;")
}

/// Whether a host is this computer itself (plain http to it goes nowhere else).
fn on_this_computer(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// How a `PROPPATCH`'s multistatus says it went: done when every status it gives (each
/// propstat's, or a response's own) is 2xx and it gives one; else the first that isn't (403,
/// 409, 424…), a refusal (403, 405) first, or 207 when it gives none. Public for the fuzz target,
/// which feeds it hostile answers.
#[doc(hidden)]
pub fn proppatch_status(xml: &str) -> std::result::Result<(), u16> {
    let doc = crate::ews::parse(xml);
    let mut responses = Vec::new();
    doc.all("response", &mut responses);
    let code = |s: &crate::ews::El| s.text.split_whitespace().nth(1).and_then(|c| c.parse::<u16>().ok()).unwrap_or(0);
    let mut codes = Vec::new();
    for r in responses {
        let stats: Vec<&crate::ews::El> = r.children("propstat").collect();
        if stats.is_empty() {
            codes.extend(r.child("status").map(code));
        }
        codes.extend(stats.iter().filter_map(|p| p.child("status")).map(code));
    }
    // A refusal (forbidden, not allowed) before a failure that only follows from it (424).
    let refused = codes.iter().find(|c| matches!(c, 403 | 405));
    match refused.or_else(|| codes.iter().find(|c| !(200..300).contains(*c))) {
        Some(c) => Err(*c),
        None if codes.is_empty() => Err(207),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests;
