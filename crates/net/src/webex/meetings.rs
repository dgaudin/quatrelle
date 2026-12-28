// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Webex's scheduled meetings: a meeting made for an appointment, changed with it and deleted with
//! it, and who is signed in.
//!
//! The sign-in is shared with the chat ([`super::access`]). The password an answer carries goes into a
//! [`Secret`], and is never logged.
//!
//! Answers are hostile input: they are capped, what is kept of them is cleaned, and a meeting
//! with no usable id or link is refused, not half kept.

use std::sync::Arc;

use quatrelle_model::addr::trust::OwnHosts;
use quatrelle_model::ical::valid_webex_id;
use quatrelle_model::job::Secret;
use quatrelle_model::pim::teams::one_line;
use quatrelle_model::pim::webex::{WebexMe, webex_id_ok};
use quatrelle_model::{WebexError, WebexFields, WebexMeeting};
use serde_json::{Value, json};

use super::access::{Access, Shared, SharedAccess};
use super::{API, signed};
use crate::NetError;
use crate::ews_pim::utc;
use crate::http::{self, Request, Response, pct};
use crate::worker::Credentials;

/// The longest answer read.
const MAX_ANSWER: usize = 1 << 20;
/// The most kept of a text in an answer.
const MAX_TEXT: usize = 300;
/// The longest meeting link taken.
const MAX_LINK: usize = 2048;

/// `t` on the clock of `zone`, with the offset it has then (`2026-12-29T00:00:00+01:00`): Webex
/// refuses a time whose offset isn't its `timezone`'s, the same instant in UTC too.
fn in_zone(t: i64, zone: &str) -> String {
    let offset = quatrelle_model::zone::Zone::named(zone).map_or(0, |z| z.offset_at(t));
    if offset == 0 {
        return utc(t);
    }
    let (clock, minutes) = (utc(t.saturating_add(offset)), offset.abs() / 60);
    format!("{}{}{:02}:{:02}", clock.trim_end_matches('Z'), if offset < 0 { '-' } else { '+' }, minutes / 60, minutes % 60)
}

/// A client of Webex's meetings.
pub struct Webex {
    pub(crate) api: String,
    sign_in: Shared,
}

impl Webex {
    /// A client with a sign-in of its own, the one kept in `creds` for the integration `client_id`.
    pub fn new(client_id: &str, creds: Arc<dyn Credentials>) -> Webex {
        Webex::sharing(Access::shared(client_id, creds))
    }

    /// A client whose sign-in others share.
    pub fn sharing(access: SharedAccess) -> Webex {
        Webex { api: API.into(), sign_in: Shared::new(access) }
    }

    /// Make a meeting on `site` for an appointment. `quiet`: Webex mails no one.
    pub fn create(&mut self, site: &str, fields: &WebexFields, quiet: bool) -> Result<WebexMeeting, WebexError> {
        let mut body = json!({
            "title": fields.title,
            "start": in_zone(fields.start, &fields.timezone),
            "end": in_zone(fields.end, &fields.timezone),
            "timezone": fields.timezone,
            "siteUrl": site,
            "sendEmail": !quiet,
        });
        if let Some(rule) = &fields.recurrence {
            body["recurrence"] = json!(rule);
        }
        let req = Request::post(&format!("{}/meetings", self.api), "application/json", body.to_string().into_bytes(), MAX_ANSWER);
        self.meeting(&req)
    }

    /// Send a meeting what changed between `before` and `after` (`PATCH`: the rest, its number
    /// and password among it, stays as it is).
    pub fn update(&mut self, id: &str, before: &WebexFields, after: &WebexFields, quiet: bool) -> Result<WebexMeeting, WebexError> {
        let mut body = json!({"sendEmail": !quiet});
        if after.title != before.title {
            body["title"] = json!(after.title);
        }
        if (after.start, after.end, &after.timezone) != (before.start, before.end, &before.timezone) {
            body["start"] = json!(in_zone(after.start, &after.timezone));
            body["end"] = json!(in_zone(after.end, &after.timezone));
            body["timezone"] = json!(after.timezone);
        }
        if after.recurrence != before.recurrence {
            body["recurrence"] = json!(after.recurrence);
        }
        let mut req = Request::post(&self.meeting_url(id), "application/json", body.to_string().into_bytes(), MAX_ANSWER);
        req.method = "PATCH".into();
        self.meeting(&req)
    }

    /// Delete a meeting; one already gone is deleted.
    pub fn delete(&mut self, id: &str, quiet: bool) -> Result<(), WebexError> {
        let query = if quiet { "?sendEmail=false" } else { "" };
        let mut req = Request::get(&format!("{}{query}", self.meeting_url(id)), MAX_ANSWER);
        req.method = "DELETE".into();
        let r = self.call(&req)?;
        if r.ok() || r.status == 404 { Ok(()) } else { Err(refusal(&r)) }
    }

    /// The address of whoever is signed in; any failure is none.
    pub fn me(&mut self) -> Option<String> {
        Some(self.who()?.address).filter(|address| !address.is_empty())
    }

    /// Who is signed in, as far as Webex says it: an id or an organisation that can't be one is
    /// empty. Any failure is none.
    pub fn who(&mut self) -> Option<WebexMe> {
        let r = self.call(&Request::get(&format!("{}/people/me", self.api), MAX_ANSWER)).ok()?;
        if !r.ok() {
            return None;
        }
        let v: Value = serde_json::from_slice(&r.body).ok()?;
        let text = |at: &str| v.pointer(at).and_then(Value::as_str).unwrap_or_default();
        let id = |at: &str| Some(text(at)).filter(|id| webex_id_ok(id)).unwrap_or_default().to_string();
        Some(WebexMe { id: id("/id"), name: one_line(text("/displayName")), address: clean(text("/emails/0")), org: id("/orgId") })
    }

    /// The number of the sign-in the last request went with: the one [`Webex::who`] says whose it is.
    pub(crate) fn sign_in(&self) -> u64 {
        self.sign_in.sign_in()
    }

    fn meeting_url(&self, id: &str) -> String {
        format!("{}/meetings/{}", self.api, pct(id))
    }

    /// Send `req` and read the meeting it answers with.
    fn meeting(&mut self, req: &Request) -> Result<WebexMeeting, WebexError> {
        let r = self.call(req)?;
        if !r.ok() {
            return Err(refusal(&r));
        }
        meeting(&r.body)
    }

    /// Send `req` with the access token ([`signed`]).
    fn call(&mut self, req: &Request) -> Result<Response, WebexError> {
        // Webex is alone on its site: a redirect within it keeps the token.
        let own = OwnHosts::on_site(&self.api);
        signed(&mut self.sign_in, |bearer| http::send(&req.clone().header("Authorization", bearer).trusting(own.clone())).map_err(failed))
    }
}

fn failed(e: NetError) -> WebexError {
    WebexError::Failed(e.to_string())
}

/// Why Webex said no: 403 on its own, else its words on one line, or the status alone.
fn refusal(r: &Response) -> WebexError {
    if r.status == 403 {
        return WebexError::Forbidden;
    }
    let v: Value = serde_json::from_slice(&r.body).unwrap_or_default();
    let said = [v.pointer("/errors/0/description"), v.get("message")]
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|words| clean(&words.split_whitespace().collect::<Vec<_>>().join(" ")))
        .find(|words| !words.is_empty());
    WebexError::Refused { status: r.status, message: said.unwrap_or_else(|| r.status.to_string()) }
}

/// The meeting in an answer.
fn meeting(body: &[u8]) -> Result<WebexMeeting, WebexError> {
    let v: Value = serde_json::from_slice(body).unwrap_or_default();
    let text = |name: &str| v.get(name).and_then(Value::as_str).unwrap_or_default();
    let (id, web_link) = (text("id"), text("webLink"));
    if !valid_webex_id(id) {
        return Err(WebexError::Failed("Webex's answer has no usable meeting id".into()));
    }
    if !usable_link(web_link) {
        return Err(WebexError::Failed("Webex's answer has no usable meeting link".into()));
    }
    Ok(WebexMeeting {
        id: id.into(),
        web_link: web_link.into(),
        meeting_number: clean(text("meetingNumber")),
        password: Secret::from(clean(text("password"))),
        sip_address: clean(text("sipAddress")),
    })
}

/// Whether a link from an answer may go into an invitation.
fn usable_link(link: &str) -> bool {
    link.starts_with("https://") && link.chars().count() <= MAX_LINK && !link.chars().any(char::is_control)
}

/// The meeting an answer carries, read as hostile JSON: a usable id and link, texts cleaned and
/// bounded. For the fuzz target.
#[doc(hidden)]
pub fn meeting_of(body: &[u8]) -> Result<WebexMeeting, WebexError> {
    meeting(body)
}

/// Why Webex refused a request, read from its status and answer, as hostile JSON. For the fuzz
/// target.
#[doc(hidden)]
pub fn refusal_of(status: u16, body: &[u8]) -> WebexError {
    refusal(&Response { status, headers: Vec::new(), body: body.to_vec(), head_at: None, url: None })
}

/// A text from an answer, with no control character, trimmed and at most [`MAX_TEXT`] long.
fn clean(text: &str) -> String {
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    // Trimmed again once cut: the cut can fall just after a space.
    let cut: String = text.trim().chars().take(MAX_TEXT).collect();
    cut.trim_end().to_string()
}

#[cfg(test)]
mod tests;
