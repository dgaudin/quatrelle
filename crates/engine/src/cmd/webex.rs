// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: Webex: its sign-in, the scheduled meetings (File › Options › Webex and the
//! appointment window), and its spaces ([`reading`], [`writing`]). The engine only asks: the worker's
//! threads call Webex. A meeting's answer waits in [`Session::webex_take_answer`] for the window that
//! asked; what is said of the spaces is applied by [`Session::webex_apply`].

use quatrelle_model::addr::trust::url_host;
use quatrelle_model::ical::{CalEvent, valid_webex_id};
use quatrelle_model::job::Secret;
use quatrelle_model::pim::webex::webex_id_ok;
use quatrelle_model::{Job, WebexFields};

use super::pim::event_from;
use super::*;
use crate::WebexAsk;
use crate::sample::SAMPLE_NO_SERVER;

mod reading;
mod writing;

/// Where the chat's switch and its spaces are.
const OPTIONS: &str = "File › Options › Webex";
const MODULE: &str = "Webex";

pub(super) fn commands() -> Vec<CommandSpec> {
    let mut all = vec![
        CommandSpec::new("webex.settings", "Webex settings", OPTIONS, settings)
            .params(r#"{"site"?: string (the Webex site, `acme.webex.com` or its address; "" for none), "clientId"?: string (the integration's client ID; "" for none), "secret"?: string (the integration's client secret, kept in the keychain; "" forgets it)}"#)
            .when(|s| s.sample_webex().then_some(SAMPLE_NO_SERVER))
            // The integration Webex signs in to.
            .asks_when(|_, v| v.get("clientId").is_some() || v.get("secret").is_some()),
        CommandSpec::new("webex.signIn", "Sign in to Webex", OPTIONS, sign_in)
            .params("(opens the browser to sign in; with webex.chat on, for its permissions too)")
            .asks(),
        CommandSpec::new("webex.signOut", "Sign out of Webex", OPTIONS, |s, _| {
            s.prefs.webex_signed_in = false;
            s.prefs.webex_user.clear();
            s.webex.signing_in = false;
            s.webex.sign_in_error = None;
            s.webex.unacknowledged.clear();
            s.push_job(Job::WebexSignOut);
            s.webex_chat_signed_out();
            Ok(json!({}))
        })
        .params("() (the copy kept of the Webex messages goes with it, and what waits to be sent)")
        .asks(),
        CommandSpec::new("webex.createMeeting", "Webex meeting", "Appointment › Meeting", create)
            .params(r#"{"summary": string, "start": "YYYY-MM-DD[THH:MM]", "end"?: …, "allDay"?: bool, "repeat"?: "daily"|"weekly"|"monthly"|"yearly"|RRULE, "quiet"?: bool (Webex mails no one)} → {"ask": number}, answered later: see webex_take_answer"#).asks(),
        CommandSpec::new("webex.updateMeeting", "Update Webex meeting", "Appointment › Meeting", update)
            .params(r#"{"id": string, … as webex.createMeeting}"#).asks(),
        CommandSpec::new("webex.deleteMeeting", "Delete Webex meeting", "Appointment › Meeting", delete)
            .params(r#"{"id": string, "quiet"?: bool} | {"ask": number (its window closed before the answer was taken)}"#).asks(),
    ];
    all.extend(reading::commands());
    all.extend(writing::commands());
    all
}

fn ready(s: &Session) -> Option<&'static str> {
    s.webex_unavailable()
}

/// An id of Webex's from the params, required.
fn id_param<'a>(v: &'a Value, k: &str) -> Result<&'a str, CmdError> {
    p::str(v, k).filter(|x| webex_id_ok(x)).ok_or_else(|| CmdError::Params(format!("`{k}` (an id of Webex's) is required")))
}

/// The space the `chat` param names, one of the list.
fn listed(s: &Session, v: &Value) -> Result<String, CmdError> {
    let chat = id_param(v, "chat")?;
    if s.webex_chats.row(chat).is_none() {
        return Err(CmdError::Params("that conversation isn't listed".into()));
    }
    Ok(chat.to_string())
}

/// The space the `chat` param names, the open one: what is asked of a message never goes to another
/// opened since.
fn opened(s: &Session, v: &Value) -> Result<String, CmdError> {
    let chat = id_param(v, "chat")?;
    if s.webex_chats.open.as_deref() != Some(chat) {
        return Err(CmdError::Params("`chat` isn't the open conversation".into()));
    }
    Ok(chat.to_string())
}

/// A bool param, when it's there: anything else is refused, not taken as absent.
fn switch(v: &Value, k: &str) -> Result<Option<bool>, CmdError> {
    match v.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(CmdError::Params(format!("`{k}` is true or false"))),
    }
}

/// A bool param, required.
fn flag(v: &Value, k: &str) -> Result<bool, CmdError> {
    switch(v, k)?.ok_or_else(|| CmdError::Params(format!("`{k}` (true or false) is required")))
}

const SETUP: &str = "sign in to Webex in File › Options › Webex first";

fn settings(s: &mut Session, v: &Value) -> CmdResult {
    // Read everything before changing anything: a refused one changes nothing.
    let site = match p::str(v, "site").map(str::trim) {
        Some("") => Some(String::new()),
        Some(x) => {
            Some(url_host(x).filter(|h| h.contains('.')).ok_or_else(|| CmdError::Params(format!("`{x}` is not a Webex site (acme.webex.com)")))?)
        }
        None => None,
    };
    let client_id = match p::str(v, "clientId").map(str::trim) {
        Some(x) if x.len() > 200 || !x.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')) => {
            return Err(CmdError::Params("`clientId` is 1 to 200 letters, digits, `-`, `_` or `.`".into()));
        }
        x => x.map(str::to_string),
    };
    if let Some(x) = site {
        s.prefs.webex_site = x;
    }
    if let Some(x) = client_id {
        s.prefs.webex_client_id = x;
        // The chat goes on with the integration it is given.
        s.webex_reconcile();
    }
    if let Some(x) = p::str(v, "secret") {
        s.push_job(Job::SetWebexSecret { secret: Secret::from(x) });
    }
    Ok(json!({"site": s.prefs.webex_site, "clientId": s.prefs.webex_client_id}))
}

fn sign_in(s: &mut Session, _: &Value) -> CmdResult {
    if s.prefs.webex_client_id.is_empty() {
        return Err(CmdError::Disabled("set the Webex client ID in File › Options › Webex first".into()));
    }
    if s.webex.signing_in {
        return Err(CmdError::Disabled("already signing in to Webex".into()));
    }
    s.webex.signing_in = true;
    s.webex.sign_in_error = None;
    // One sign-in for the meetings and the chat; the one there is stays until it is done.
    let chat = s.prefs.webex_chat.on;
    s.push_job(Job::WebexSignIn { client_id: s.prefs.webex_client_id.clone(), chat });
    Ok(json!({}))
}

/// The meeting's fields from the params, and whether Webex mails no one.
fn fields_of(s: &Session, v: &Value) -> Result<(WebexFields, bool), CmdError> {
    if p::str(v, "summary").is_none_or(|t| t.trim().is_empty()) || v.get("start").is_none() {
        return Err(CmdError::Params("a Webex meeting needs a title and a start".into()));
    }
    let e = event_from(s, v, CalEvent::default())?;
    Ok((WebexFields::of(&e), p::bool(v, "quiet").unwrap_or(false)))
}

fn create(s: &mut Session, v: &Value) -> CmdResult {
    let (fields, quiet) = fields_of(s, v)?;
    if !s.prefs.webex_signed_in || s.prefs.webex_site.is_empty() {
        return Err(CmdError::Disabled(SETUP.into()));
    }
    let ask = s.fresh_id();
    s.webex.asks.insert(ask, WebexAsk { fields: fields.clone(), quiet, abandoned: false });
    s.push_job(Job::WebexCreate { ask, client_id: s.prefs.webex_client_id.clone(), site: s.prefs.webex_site.clone(), fields, quiet });
    Ok(json!({"ask": ask}))
}

fn meeting_id(v: &Value) -> Result<String, CmdError> {
    let id = p::req_str(v, "id")?;
    if valid_webex_id(id) { Ok(id.to_string()) } else { Err(CmdError::Params("`id` is not a Webex meeting id".into())) }
}

fn update(s: &mut Session, v: &Value) -> CmdResult {
    let id = meeting_id(v)?;
    let (after, quiet) = fields_of(s, v)?;
    if !s.prefs.webex_signed_in {
        return Err(CmdError::Disabled(SETUP.into()));
    }
    let before = s.webex.sent.insert(id.clone(), after.clone()).unwrap_or_default();
    s.webex.unacknowledged.entry(id.clone()).or_default().push_back(before.clone());
    s.push_job(Job::WebexUpdate { client_id: s.prefs.webex_client_id.clone(), id: id.clone(), before, after, quiet });
    Ok(json!({"id": id}))
}

fn delete(s: &mut Session, v: &Value) -> CmdResult {
    if let Some(ask) = p::u64(v, "ask") {
        // The window closed: a creation still on its way is deleted when it answers, and an
        // answer nobody took has a meeting that nothing will ever hold.
        if let Some(a) = s.webex.asks.get_mut(&ask) {
            a.abandoned = true;
        } else if let Some(Ok(m)) = s.webex_take_answer(ask) {
            s.webex_delete(m.id, true);
        }
        return Ok(json!({}));
    }
    let id = meeting_id(v)?;
    if !s.prefs.webex_signed_in {
        return Err(CmdError::Disabled(SETUP.into()));
    }
    s.webex.sent.remove(&id);
    s.webex.unacknowledged.remove(&id);
    s.webex_delete(id, p::bool(v, "quiet").unwrap_or(false));
    Ok(json!({}))
}
