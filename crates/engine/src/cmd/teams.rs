// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: Teams (File › Options › Teams, the Conversations module, and the appointment's
//! Teams meeting; what is done with people of other organisations is in `teams/outside.rs`). The engine only asks: the Teams worker talks to Graph and keeps the copy, and
//! what it reports is applied by [`Session::teams_apply`]. Every param is checked before anything
//! changes.

use std::collections::HashSet;
use std::ops::Range;

use quatrelle_model::Job;
use quatrelle_model::addr::trust::url_host;
use quatrelle_model::ical::CalEvent;
use quatrelle_model::pim::teams::{self, LOCAL_MAX, MAX_ID, MAX_MENTIONS, PARTS_MAX, PATH_MAX, PRESENCE_IDS, Part, Picture, Status};
use quatrelle_model::{valid_oauth_client_id, valid_oauth_tenant};

use super::pim::event_from;
use super::*;
use crate::mime::Typed;
use crate::sample::SAMPLE_NO_SERVER;
use crate::session::pim::{Created, check_event};
use crate::{Module, TEAMS_MEETING_ASKS_MAX, TEAMS_RANGES_MAX, TEAMS_TOO_MANY_FILES, TeamsMeetingAsk, TeamsMeetingPath, TeamsPage};

const OPTIONS: &str = "File › Options › Teams";
const MODULE: &str = "Conversations";
/// The longest search of the conversations, in characters.
const QUERY_CHARS: usize = 200;
/// The longest address of a picture from elsewhere.
const PICTURE_URL_MAX: usize = 2048;

mod chats;
mod local;
mod outside;

pub(crate) use outside::{access, addresses, meeting_named};

pub(super) fn commands() -> Vec<CommandSpec> {
    let mut all = vec![
        CommandSpec::new("teams.settings", "Teams settings", OPTIONS, settings).params(
            r#"{"on"?: bool (use Teams in Quatrelle), "clientId"?: string (the application (client) ID; "" for none), "tenant"?: string (the directory (tenant) ID or domain; "" for none), "notify"?: bool, "notifyOnlyDirect"?: bool, "showUnreadable"?: bool (list the conversations whose messages Teams refuses), "filesOutside"?: bool (files may be sent to people outside the organization)}"#,
        )
        // The app Teams signs in to, and whose directory; and whether files may leave the organization.
        .asks_when(|_, v| ["clientId", "tenant", "filesOutside"].iter().any(|k| v.get(k).is_some())),
        CommandSpec::new("teams.signIn", "Sign in to Teams", OPTIONS, sign_in)
            .params(r#"{"meetings"?: bool (ask for the permission to make Teams meetings too; asked anyway once it was given), "leave"?: bool (the same for the permission to leave a conversation)} (opens the browser to sign in)"#)
            .when(on).asks(),
        CommandSpec::new("teams.reopenSignIn", "Reopen the sign-in page", OPTIONS, reopen_sign_in)
            .params("() (while signing in: Microsoft's page opened again)")
            .when(has_sign_in_page).asks(),
        CommandSpec::new("teams.signOut", "Sign out of Teams", OPTIONS, sign_out)
            .params(r#"{"deleteCopy"?: bool (delete the local copy of the conversations too)}"#)
            .when(signed_in)
            // What only this computer has goes with the copy: favorites, reminders, who was accepted.
            .asks_when(|_, v| p::bool(v, "deleteCopy") == Some(true)),
        CommandSpec::new("teams.deleteSetAside", "Delete the copy set aside", OPTIONS, delete_set_aside).params("()").when(has_set_aside),
        CommandSpec::new("teams.open", "Open a conversation", MODULE, open)
            .params(r#"{"chat": string (a listed conversation's id) | null (none), "message"?: string (one of its messages to open it at: a search's hit)}"#)
            .when(ready),
        CommandSpec::new("teams.older", "Older messages", MODULE, older).params(r#"{"chat": string (the open conversation)}"#).when(ready),
        CommandSpec::new("teams.search", "Search conversations", MODULE, search)
            .params(r#"{"query": string (at most 200 characters; "" shows the list again)}"#)
            .when(ready),
        CommandSpec::new("teams.visible", "People shown", MODULE, visible).params(r#"{"users": [string] (at most 650 user ids)}"#).when(ready),
        CommandSpec::new("teams.picture", "Show a picture", MODULE, picture)
            .params(r#"{"kind": "hosted", "chat": string, "message": string, "hosted": string} | {"kind": "file", "chat": string (the open conversation's id), "message": string, "attachment": string (an image shared from the organization's own OneDrive or SharePoint)} | {"kind": "photo", "user": string} | {"kind": "outside", "url": string (https)}"#)
            .when(ready)
            // An address of the agent's choosing, asked for at once: what it read could go in it.
            .asks_when(|_, v| p::str(v, "kind").is_none_or(|k| k != "hosted" && k != "file" && k != "photo")),
        CommandSpec::new("teams.send", "Send a message", MODULE, send)
            .params(r#"{"chat": string (a listed conversation's id), "text": string ("" with files or pictures), "bold"?: [[from, to]] (byte ranges of the text, at most 1,000), "italic"?: [[from, to]] (the same), "mentions"?: [[from, to, "user id"]] (at most 50 byte ranges of the text, each a name on one line, apart: the open conversation's members of the organisation), "files"?: [string] (the full paths of files to send with it), "pictures"?: [string] (the full paths of pictures pasted, PNG or JPEG; at most 10 files and pictures together)}"#)
            .when(ready).asks(),
        CommandSpec::new("teams.people", "Search the directory", MODULE, people)
            .params(r#"{"query": string (a name or an address, at most 254 characters; "" forgets the people found)} (the people of the directory, those of other organizations met in a conversation, and the address itself when it is a whole one of another organization: nothing is said to anyone)"#)
            .when(ready),
        CommandSpec::new("teams.create", "Start a conversation", MODULE, create)
            .params(r#"{"people": [string] (1 to 20 user ids teams.people gave, once each, or the addresses it gave for people without one; someone of another organization is sent a request), "topic"?: string (a group's name), "text": string, "bold"?: [[from, to]], "italic"?: [[from, to]], "files"?: [string], "pictures"?: [string] (as teams.send's, no mentions)} (a one-to-one chat there already is opened and the message sent to it; else the conversation is created online and the message sent once it exists; when it turns out to be one they began and the user hasn't accepted, it is opened and nothing is sent; an agent is answered once that is known)"#)
            .when(ready).asks(),
        CommandSpec::new("teams.call", "Call", MODULE, call)
            .params(r#"{"video"?: bool} (the open one-to-one or group conversation's other members, in Teams: its link handed to the window)"#)
            .when(ready).asks(),
        CommandSpec::new("teams.edit", "Edit a message", MODULE, edit)
            .params(r#"{"chat": string (the open conversation), "message": string (one's own message in it), "text": string, "bold"?: [[from, to]], "italic"?: [[from, to]] (as teams.send's), "mentions"?: [[from, to, "user id"]] (as teams.send's, or people the message mentions already)}"#)
            .when(ready).asks(),
        CommandSpec::new("teams.delete", "Delete a message", MODULE, delete)
            .params(r#"{"chat": string (the open conversation), "message": string (one's own message in it)}"#)
            .when(ready).asks(),
        CommandSpec::new("teams.react", "React to a message", MODULE, react)
            .params(r#"{"chat": string (the open conversation), "message": string (one of its messages), "emoji": string (a quick reaction, or one the message shows: set, or taken back when it's the user's)}"#)
            .when(ready).asks(),
        CommandSpec::new("teams.retry", "Send again", MODULE, retry)
            .params(r#"{"seq": number (a message of the open conversation that wasn't sent), "local"?: string (its local id, for one numbered 0)}"#)
            .when(ready).asks(),
        CommandSpec::new("teams.discard", "Delete a message going out", MODULE, discard)
            .params(r#"{"seq": number (a message going out in the open conversation), "local"?: string (its local id, for one numbered 0)}"#)
            .when(ready).asks(),
        CommandSpec::new("teams.openFile", "Open a shared file", MODULE, open_file)
            .params(r#"{"chat": string (the open conversation), "message": string (one of its messages), "attachment": string (the id of a file it carries)} (downloaded once, then handed to the window to open)"#)
            .when(ready).asks(),
        CommandSpec::new("teams.fileGone", "A saved file removed", MODULE, file_gone)
            .params(r#"{"path": string (a file of the open conversation the window was handed, no longer there)} (forgotten, so that the next Open downloads it again; asked again at once when an Open handed it)"#)
            .when(ready),
        CommandSpec::new("teams.openInTeams", "Open in Teams", MODULE, open_in_teams)
            .params(r#"{"chat"?: string (a listed conversation's id; without it, the open one)} → {"url": string} (the conversation in Teams, in the meetings browser's window, when its link is one of Teams' own chat links)"#)
            .when(ready).asks(),
        CommandSpec::new("event.teamsMeeting", "Teams meeting", "Appointment › Meeting", meeting)
            .params(r#"{"add": {"summary": string, "start": "YYYY-MM-DD[THH:MM]", "end"?: …, "allDay"?: bool, "account": string, "calendar": string} → {"ask": number}, answered later: see teams_meeting_take_answer; or, in a Microsoft 365 mailbox's calendar, {"path": "mailbox"} at once, nothing asked of Teams, signed in or not, nor its permission: the appointment saved with "teamsOnline": true is made a Teams meeting by Exchange Online} | {"remove": {"id": string (a meeting made in this session and never saved)} | {"ask": number (its window closed before the answer was taken)}} | {"access": {"meeting": string (its id) | "joinUrl": string (the link that joins it, for one Exchange Online made), "lobby"?: "onlyMe" | "organization" | "trusted" | "everyone" (who comes in without waiting), "presenters"?: "onlyMe" | "organization" | "everyone"}} → {"ask": number} (neither given: read, nothing changed); "add" takes the same "access": {"lobby"?, "presenters"?} (none: what the organization decides)"#)
            // A meeting made at Microsoft, with the appointment's title and times; what a window
            // leaves is taken away unasked.
            .asks_when(|_, v| v.get("add").is_some() || v.get("remove").is_none()),
        CommandSpec::new("teams.next", "Next conversation", MODULE, |s, _| step(s, true)).key("Alt+Down").when(in_module),
        CommandSpec::new("teams.previous", "Previous conversation", MODULE, |s, _| step(s, false)).key("Alt+Up").when(in_module),
    ];
    all.extend(chats::commands());
    all.extend(local::commands());
    all.extend(outside::commands());
    all
}

fn on(s: &Session) -> Option<&'static str> {
    if s.prefs.teams.on { None } else { Some("switch Teams on in File › Options › Teams first") }
}

/// Signed in, Teams on or off (the sign-in can always be forgotten).
fn signed_in(s: &Session) -> Option<&'static str> {
    if s.prefs.teams.signed_in { None } else { Some("not signed in to Teams") }
}

fn ready(s: &Session) -> Option<&'static str> {
    on(s).or_else(|| signed_in(s))
}

fn in_module(s: &Session) -> Option<&'static str> {
    ready(s).or(if s.module == Module::Conversations { None } else { Some("open Conversations first") })
}

fn has_set_aside(s: &Session) -> Option<&'static str> {
    if s.teams.set_aside.is_some() { None } else { Some("no copy was set aside") }
}

/// Signing in, Microsoft's page known.
fn has_sign_in_page(s: &Session) -> Option<&'static str> {
    on(s).or(if s.teams.status == Status::SigningIn && s.teams.sign_in_page.is_some() { None } else { Some("no sign-in page is waiting") })
}

/// An id from the params: given, a string, 1 to [`MAX_ID`] bytes.
fn id_param<'a>(v: &'a Value, k: &str) -> Result<&'a str, CmdError> {
    p::str(v, k)
        .filter(|x| !x.is_empty() && x.len() <= MAX_ID)
        .ok_or_else(|| CmdError::Params(format!("`{k}` (an id, at most {MAX_ID} bytes) is required")))
}

/// One of the two ids from the params: absent, "" (none), or one `valid` takes.
fn setting_id(v: &Value, k: &str, valid: fn(&str) -> bool, what: &str) -> Result<Option<String>, CmdError> {
    match p::str(v, k).map(str::trim) {
        Some(x) if !x.is_empty() && !valid(x) => Err(CmdError::Params(format!("`{k}` isn't {what}"))),
        x => Ok(x.map(str::to_string)),
    }
}

fn settings(s: &mut Session, v: &Value) -> CmdResult {
    // Everything read before anything changes: a refused one changes nothing.
    let client_id = setting_id(v, "clientId", valid_oauth_client_id, "an application (client) ID")?;
    let tenant = setting_id(v, "tenant", valid_oauth_tenant, "a directory (tenant) ID or domain")?;
    let (notify, only_direct) = (p::bool(v, "notify"), p::bool(v, "notifyOnlyDirect"));
    if notify.is_some() || only_direct.is_some() {
        s.prefs.talk_notify_apart();
    }
    if only_direct.is_some() {
        s.prefs.notifying.teams_none = false;
    }
    if let Some(x) = p::bool(v, "filesOutside") {
        s.teams_files_outside(x);
    }
    let t = &mut s.prefs.teams;
    if let Some(x) = client_id {
        t.client_id = x;
    }
    if let Some(x) = tenant {
        t.tenant = x;
    }
    if let Some(x) = notify {
        t.notify = x;
    }
    if let Some(x) = only_direct {
        t.notify_only_direct = x;
    }
    if let Some(x) = p::bool(v, "showUnreadable") {
        t.show_unreadable = x;
    }
    match p::bool(v, "on") {
        Some(true) if !s.prefs.teams.on => {
            s.prefs.teams.on = true;
            s.teams_start();
        }
        Some(false) if s.prefs.teams.on => s.teams_off(),
        _ => s.teams_fallback(),
    }
    let t = &s.prefs.teams;
    Ok(
        json!({"on": t.on, "clientId": t.client_id, "tenant": t.tenant, "notify": t.notify, "notifyOnlyDirect": t.notify_only_direct, "showUnreadable": t.show_unreadable, "filesOutside": t.files_outside, "signedIn": t.signed_in, "meetings": t.meetings, "leave": t.leave}),
    )
}

/// The sign-in asks for the meetings' permission, and the one to leave a conversation, when it's
/// asked for (Authorize), and when the settings say it was given: a plain sign-in keeps them.
fn sign_in(s: &mut Session, v: &Value) -> CmdResult {
    let asked = p::bool(v, "meetings").unwrap_or(false);
    let asked_leave = p::bool(v, "leave").unwrap_or(false);
    let t = &s.prefs.teams;
    if t.client_id.is_empty() || t.tenant.is_empty() {
        return Err(CmdError::Disabled("set the application (client) ID and the directory (tenant) ID in File › Options › Teams first".into()));
    }
    if s.teams.status == Status::SigningIn {
        return Err(CmdError::Disabled("already signing in to Teams".into()));
    }
    let job =
        teams::Job::SignIn { client_id: t.client_id.clone(), tenant: t.tenant.clone(), meetings: asked || t.meetings, leave: asked_leave || t.leave };
    s.teams.status = Status::SigningIn;
    s.push_job(Job::Teams { job });
    Ok(json!({}))
}

/// Microsoft's page to sign in on, opened again (the browser window closed, or behind another).
fn reopen_sign_in(s: &mut Session, _: &Value) -> CmdResult {
    let page = s.teams.sign_in_page.clone().filter(|_| s.teams.status == Status::SigningIn);
    let page = page.ok_or_else(|| CmdError::Disabled("no sign-in page is waiting".into()))?;
    s.teams.open_page(TeamsPage::SignIn(page));
    Ok(json!({}))
}

fn sign_out(s: &mut Session, v: &Value) -> CmdResult {
    let delete_copy = p::bool(v, "deleteCopy").unwrap_or(false);
    s.teams_signed_out();
    s.push_job(Job::Teams { job: teams::Job::SignOut { delete_copy } });
    Ok(json!({"deleteCopy": delete_copy}))
}

fn delete_set_aside(s: &mut Session, _: &Value) -> CmdResult {
    let path = s.teams.set_aside.take().ok_or_else(|| CmdError::Disabled("no copy was set aside".into()))?;
    s.push_job(Job::Teams { job: teams::Job::DeleteSetAside { path } });
    Ok(json!({}))
}

/// A conversation opened (none: the list only); at one of its messages, a search's hit, when
/// `message` is given (an id, as the chat's).
fn open(s: &mut Session, v: &Value) -> CmdResult {
    let chat = match v.get("chat") {
        Some(Value::Null) => None,
        Some(Value::String(c)) if s.teams.has_chat(c) => Some(c.clone()),
        Some(Value::String(_)) => return Err(CmdError::Params("that conversation isn't listed".into())),
        _ => return Err(CmdError::Params("`chat` (a conversation's id, or null) is required".into())),
    };
    let message = match v.get("message") {
        None | Some(Value::Null) => None,
        Some(_) if chat.is_none() => return Err(CmdError::Params("`message` is a message of the conversation opened".into())),
        Some(_) => Some(id_param(v, "message")?.to_string()),
    };
    s.teams_show_at(chat.clone(), message.clone());
    Ok(json!({"chat": chat, "message": message}))
}

fn older(s: &mut Session, v: &Value) -> CmdResult {
    let chat = id_param(v, "chat")?;
    if s.teams.open.as_deref() != Some(chat) {
        return Err(CmdError::Params("`chat` isn't the open conversation".into()));
    }
    let chat = chat.to_string();
    let Some(before) = s.teams.older_page() else { return Ok(json!({"asked": false})) };
    s.push_job(Job::Teams { job: teams::Job::Page { chat, before } });
    Ok(json!({"asked": true}))
}

fn search(s: &mut Session, v: &Value) -> CmdResult {
    let query = p::req_str(v, "query")?.trim();
    if query.chars().count() > QUERY_CHARS {
        return Err(CmdError::Params(format!("a search is at most {QUERY_CHARS} characters")));
    }
    if query.is_empty() {
        s.teams.search(None);
        return Ok(json!({"asked": false}));
    }
    let query = query.to_string();
    s.teams.search(Some(query.clone()));
    s.push_job(Job::Teams { job: teams::Job::Search { query } });
    Ok(json!({"asked": true}))
}

fn visible(s: &mut Session, v: &Value) -> CmdResult {
    let Some(given) = v.get("users").and_then(Value::as_array) else {
        return Err(CmdError::Params("`users` (a list of user ids) is required".into()));
    };
    if given.len() > PRESENCE_IDS {
        return Err(CmdError::Params(format!("at most {PRESENCE_IDS} users at once")));
    }
    let mut users = Vec::new();
    let mut set = HashSet::new();
    for u in given {
        let u = u.as_str().filter(|u| !u.is_empty() && u.len() <= MAX_ID).ok_or_else(|| CmdError::Params("`users` are user ids".into()))?;
        if set.insert(u.to_string()) {
            users.push(u.to_string());
        }
    }
    if !s.teams.now_visible(set) {
        return Ok(json!({"asked": false}));
    }
    s.push_job(Job::Teams { job: teams::Job::Visible { users } });
    Ok(json!({"asked": true}))
}

/// A style's byte ranges of `text` from the params (`[[from, to]]`, absent or null for none): each
/// on the text's characters, at most [`TEAMS_RANGES_MAX`].
fn ranges(v: &Value, k: &str, text: &str) -> Result<Vec<Range<usize>>, CmdError> {
    let bad = || CmdError::Params(format!("`{k}` is at most {TEAMS_RANGES_MAX} byte ranges [from, to] of the text, on its characters"));
    let given = match v.get(k) {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(given)) if given.len() <= TEAMS_RANGES_MAX => given,
        Some(_) => return Err(bad()),
    };
    given.iter().map(|r| range(r, text).ok_or_else(bad)).collect()
}

/// `[from, to]`: a range of `text`'s bytes, from one character's start to another's.
fn range(r: &Value, text: &str) -> Option<Range<usize>> {
    let [from, to] = r.as_array()?.as_slice() else { return None };
    bounds(from, to, text)
}

fn bounds(from: &Value, to: &Value, text: &str) -> Option<Range<usize>> {
    let at = |x: &Value| x.as_u64().and_then(|n| usize::try_from(n).ok());
    let (from, to) = (at(from)?, at(to)?);
    (from <= to && text.is_char_boundary(from) && text.is_char_boundary(to)).then_some(from..to)
}

/// The people @mentioned in `text` from the params (`[[from, to, "user id"]]`, absent or null for
/// none): each a byte range on the text's characters, as a style's, and a user id; at most
/// [`MAX_MENTIONS`]. Whether each is a name on one line, apart from the others, and someone who
/// may be mentioned is the session's to say.
fn mentions(v: &Value, text: &str) -> Result<Vec<(Range<usize>, String)>, CmdError> {
    let bad =
        || CmdError::Params(format!("`mentions` is at most {MAX_MENTIONS} [from, to, \"user id\"]: byte ranges of the text, on its characters"));
    let given = match v.get("mentions") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(given)) if given.len() <= MAX_MENTIONS => given,
        Some(_) => return Err(bad()),
    };
    given.iter().map(|m| mention(m, text).ok_or_else(bad)).collect()
}

fn mention(m: &Value, text: &str) -> Option<(Range<usize>, String)> {
    let [from, to, user] = m.as_array()?.as_slice() else { return None };
    let user = user.as_str().filter(|u| !u.is_empty() && u.len() <= MAX_ID)?;
    Some((bounds(from, to, text)?, user.to_string()))
}

/// What the box holds, from the params: `text`, its `bold` and `italic` ranges and its `mentions`.
pub(crate) fn typed(v: &Value) -> Result<Typed, CmdError> {
    let text = p::req_str(v, "text")?;
    let (bold, italic, mentions) = (ranges(v, "bold", text)?, ranges(v, "italic", text)?, mentions(v, text)?);
    Ok(Typed { text: text.to_string(), bold, italic, mentions })
}

/// The files and pictures from the params (`"files"`, then `"pictures"`: lists of paths, absent or
/// null for none), at most [`PARTS_MAX`] together; whether each path can be one is the session's
/// to say.
pub(crate) fn parts(v: &Value) -> Result<Vec<Part>, CmdError> {
    let list = |k: &str| match v.get(k) {
        None | Some(Value::Null) => Ok(&[][..]),
        Some(Value::Array(given)) => Ok(given.as_slice()),
        Some(_) => Err(CmdError::Params(format!("`{k}` is a list of full paths"))),
    };
    let (files, pictures) = (list("files")?, list("pictures")?);
    if files.len().saturating_add(pictures.len()) > PARTS_MAX {
        return Err(CmdError::Params(TEAMS_TOO_MANY_FILES.into()));
    }
    let path = |p: &Value| p.as_str().map(str::to_string).ok_or_else(|| CmdError::Params("files and pictures are given by their full paths".into()));
    let files = files.iter().map(|f| path(f).map(|path| Part::File { path }));
    let pictures = pictures.iter().map(|p| path(p).map(|path| Part::Picture { path }));
    files.chain(pictures).collect()
}

fn send(s: &mut Session, v: &Value) -> CmdResult {
    let chat = id_param(v, "chat")?;
    let local = s.teams_send(chat, &typed(v)?, parts(v)?)?;
    Ok(json!({"local": local}))
}

/// The directory searched for people.
fn people(s: &mut Session, v: &Value) -> CmdResult {
    let asked = s.teams_people(p::req_str(v, "query")?)?;
    Ok(json!({"asked": asked}))
}

/// A conversation started with people the directory gave, and its first message.
fn create(s: &mut Session, v: &Value) -> CmdResult {
    let given = v.get("people").and_then(Value::as_array).ok_or_else(|| CmdError::Params("`people` (a list of user ids) is required".into()))?;
    if given.len() > teams::NEW_CHAT_PEOPLE {
        return Err(CmdError::Params(format!("a conversation is with at most {} people", teams::NEW_CHAT_PEOPLE)));
    }
    let people = given
        .iter()
        .map(|u| u.as_str().filter(|u| !u.is_empty() && u.len() <= MAX_ID).map(str::to_string))
        .collect::<Option<Vec<String>>>()
        .ok_or_else(|| CmdError::Params("`people` are user ids".into()))?;
    let topic = match v.get("topic") {
        None | Some(Value::Null) => None,
        Some(Value::String(t)) => Some(t.as_str()),
        Some(_) => return Err(CmdError::Params("`topic` is a string".into())),
    };
    Ok(match s.teams_create(&people, topic, &typed(v)?, parts(v)?)? {
        Created::Chat { chat, local } => json!({"chat": chat, "local": local}),
        Created::Creating { local } => json!({"creating": local}),
    })
}

/// The open conversation called: its link handed to the window.
fn call(s: &mut Session, v: &Value) -> CmdResult {
    let url = s.teams_call(p::bool(v, "video").unwrap_or(false))?;
    Ok(json!({"url": url}))
}

/// A file someone shared in the open conversation opened: asked of the worker once.
fn open_file(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, message, attachment) = (id_param(v, "chat")?, id_param(v, "message")?, id_param(v, "attachment")?);
    let asked = s.teams_open_file(chat, message, attachment)?;
    Ok(json!({"asked": asked}))
}

fn file_gone(s: &mut Session, v: &Value) -> CmdResult {
    let path = p::str(v, "path")
        .filter(|x| !x.is_empty() && x.len() <= PATH_MAX && !x.chars().any(char::is_control))
        .ok_or_else(|| CmdError::Params(format!("`path` (a file's full path, at most {PATH_MAX} bytes, without a control character) is required")))?;
    let asked = s.teams_file_gone(path)?;
    Ok(json!({"asked": asked}))
}

fn edit(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, message) = (id_param(v, "chat")?, id_param(v, "message")?);
    let local = s.teams_edit(chat, message, &typed(v)?)?;
    Ok(json!({"local": local}))
}

fn delete(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, message) = (id_param(v, "chat")?, id_param(v, "message")?);
    let local = s.teams_delete(chat, message)?;
    Ok(json!({"local": local}))
}

fn react(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, message, emoji) = (id_param(v, "chat")?, id_param(v, "message")?, p::req_str(v, "emoji")?);
    let (local, on) = s.teams_react(chat, message, emoji)?;
    Ok(json!({"local": local, "on": on}))
}

/// A message going out from the params: its number in the outbox, and its local id, which names
/// one the worker doesn't number (0).
pub(crate) fn outgoing_param(v: &Value) -> Result<(u64, Option<&str>), CmdError> {
    let seq = v
        .get("seq")
        .and_then(Value::as_u64)
        .ok_or_else(|| CmdError::Params("`seq` (a message's number; 0 with its `local` id) is required".into()))?;
    let local = match v.get("local") {
        None | Some(Value::Null) => None,
        Some(Value::String(l)) if !l.is_empty() && l.len() <= LOCAL_MAX => Some(l.as_str()),
        Some(_) => return Err(CmdError::Params(format!("`local` is a message's local id, at most {LOCAL_MAX} bytes"))),
    };
    Ok((seq, local))
}

fn retry(s: &mut Session, v: &Value) -> CmdResult {
    let (seq, local) = outgoing_param(v)?;
    let local = s.teams_retry(seq, local)?;
    Ok(json!({"local": local}))
}

fn discard(s: &mut Session, v: &Value) -> CmdResult {
    let (seq, local) = outgoing_param(v)?;
    s.teams_discard(seq, local)?;
    Ok(json!({}))
}

/// A conversation in Teams (the one named, or the open one): its link, only when it's a Teams chat
/// link, for the window to open in the meetings browser's window.
fn open_in_teams(s: &mut Session, v: &Value) -> CmdResult {
    let url = chats::link_of(s, v)?;
    s.teams.open_page(TeamsPage::Chat(url.clone()));
    Ok(json!({"url": url}))
}

/// Whether a picture from elsewhere may be asked for: `https`, a host, nothing two readers of an
/// address could take differently (no space, control or backslash), not too long.
fn outside_url(url: &str) -> bool {
    url.len() <= PICTURE_URL_MAX
        && url.get(..8).is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
        && !url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\')
        && url_host(url).is_some_and(|h| !h.is_empty())
}

fn picture(s: &mut Session, v: &Value) -> CmdResult {
    let picture = match p::req_str(v, "kind")? {
        "hosted" => Picture::Hosted {
            chat: id_param(v, "chat")?.to_string(),
            message: id_param(v, "message")?.to_string(),
            hosted: id_param(v, "hosted")?.to_string(),
        },
        "file" => s.teams_file_image(id_param(v, "chat")?, id_param(v, "message")?, id_param(v, "attachment")?)?,
        "photo" => Picture::Photo { user: id_param(v, "user")?.to_string() },
        "outside" => match p::str(v, "url") {
            // A stranger's picture: fetching it would tell them that somebody looked.
            _ if s.teams.open.as_deref().is_some_and(|chat| s.teams.past_the_barrier(chat).is_err()) => {
                return Err(CmdError::Disabled(crate::TEAMS_STRANGER.into()));
            }
            Some(url) if outside_url(url) => Picture::Outside { url: url.to_string() },
            _ => return Err(CmdError::Params("`url` (an https address) is required".into())),
        },
        other => return Err(CmdError::Params(format!("no picture of kind `{other}`"))),
    };
    if !s.teams.ask_picture(&picture) {
        return Ok(json!({"asked": false}));
    }
    let chat = s.teams.open.clone().filter(|_| matches!(picture, Picture::Outside { .. }));
    s.push_job(Job::Teams { job: teams::Job::Picture { picture, chat } });
    Ok(json!({"asked": true}))
}

/// A Teams meeting for an appointment: asked of Teams (`add`), left by its window (`remove`), or who
/// comes in to it and who presents (`access`). Everything is checked before anything is asked.
fn meeting(s: &mut Session, v: &Value) -> CmdResult {
    match (v.get("add"), v.get("remove"), v.get("access")) {
        // Made, or changed, by a server the sample hasn't.
        (Some(_), None, None) | (None, None, Some(_)) if s.sample_teams() => Err(CmdError::Disabled(SAMPLE_NO_SERVER.into())),
        (Some(add), None, None) => meeting_add(s, add),
        (None, Some(remove), None) => meeting_remove(s, remove),
        (None, None, Some(access)) => outside::meeting_access(s, access),
        _ => Err(CmdError::Params("one of `add`, `remove` and `access` is required".into())),
    }
}

/// A meeting asked of Teams with the appointment's title and times, in a calendar of the user's
/// own ([`Session::teams_meeting_path`]). A Microsoft 365 mailbox's makes its own: nothing is
/// asked, and neither Teams' sign-in nor its permission is needed (D15); the window marks the
/// appointment.
fn meeting_add(s: &mut Session, v: &Value) -> CmdResult {
    // A start that is one: a date, or Unix seconds (`null` is none).
    let start = p::str(v, "start").is_some() || v.get("start").and_then(Value::as_i64).is_some();
    if p::str(v, "summary").is_none_or(|t| t.trim().is_empty()) || !start {
        return Err(CmdError::Params("a Teams meeting needs a title and a start".into()));
    }
    let given = |k: &str| p::str(v, k).filter(|x| !x.is_empty()).ok_or_else(|| CmdError::Params(format!("`{k}` (the appointment's) is required")));
    let (account, calendar) = (given("account")?, given("calendar")?);
    // The times an appointment may have, as its save checks them.
    let e = event_from(s, v, CalEvent::default())?;
    check_event(&e)?;
    let access = outside::access(v.get("access").unwrap_or(&Value::Null))?;
    let fields = s.teams_meeting_fields(&e, access)?;
    match s.teams_meeting_path(account, calendar) {
        TeamsMeetingPath::Standalone => {}
        // Exchange Online makes it later: a choice couldn't go with it, and isn't let go unsaid.
        TeamsMeetingPath::Mailbox if !access.is_unset() => {
            return Err(CmdError::Disabled("who comes in to a Microsoft 365 calendar's meeting is chosen once it is saved".into()));
        }
        TeamsMeetingPath::Mailbox => return Ok(json!({"path": "mailbox"})),
        TeamsMeetingPath::Unavailable => return Err(CmdError::Disabled("a Teams meeting is added only in a calendar of your own".into())),
    }
    s.teams_meetings_usable().map_err(|e| CmdError::Disabled(e.to_string()))?;
    if s.teams_meetings.asks.len() >= TEAMS_MEETING_ASKS_MAX {
        return Err(CmdError::Disabled(format!("at most {TEAMS_MEETING_ASKS_MAX} Teams meetings are made at once")));
    }
    let ask = s.fresh_id();
    s.teams_meetings.asks.insert(ask, TeamsMeetingAsk { fields: fields.clone(), abandoned: false });
    s.push_job(Job::Teams { job: teams::Job::MeetingCreate { ask, fields } });
    Ok(json!({"ask": ask}))
}

/// What a window leaves: a creation still on its way, deleted when it answers (or at once when
/// its answer waits, nobody having taken it); or a meeting made here and never saved (T6: only
/// one of those, never an id taken from an event).
fn meeting_remove(s: &mut Session, v: &Value) -> CmdResult {
    if let Some(ask) = v.get("ask") {
        let ask = ask.as_u64().ok_or_else(|| CmdError::Params("`ask` is a creation's number".into()))?;
        if let Some(asked) = s.teams_meetings.asks.get_mut(&ask) {
            asked.abandoned = true;
            return Ok(json!({}));
        }
        return match s.teams_meeting_take_answer(ask) {
            Some(Ok(m)) => {
                s.teams_meeting_drop(m.id);
                Ok(json!({}))
            }
            Some(Err(_)) => Ok(json!({})),
            None => Err(CmdError::Params(format!("no Teams meeting is being made as {ask}"))),
        };
    }
    let id = p::req_str(v, "id")?;
    if !s.teams_meetings.sent.contains_key(id) {
        return Err(CmdError::Params("`id` isn't a Teams meeting made here".into()));
    }
    s.teams_meeting_drop(id.to_string());
    Ok(json!({}))
}

/// The next (or previous) listed conversation opened: the first (or last) when none is open.
fn step(s: &mut Session, forward: bool) -> CmdResult {
    let listed: Vec<&str> = s.teams.listed(s.prefs.teams.show_unreadable).map(|r| r.id.as_str()).collect();
    let at = s.teams.open.as_deref().and_then(|o| listed.iter().position(|id| *id == o));
    let to = match (at, forward) {
        (None, true) => listed.first(),
        (None, false) => listed.last(),
        (Some(i), true) => listed.get(i.saturating_add(1)),
        (Some(i), false) => i.checked_sub(1).and_then(|i| listed.get(i)),
    };
    let Some(chat) = to.map(|c| c.to_string()) else { return Ok(json!({"chat": s.teams.open})) };
    s.teams_show(Some(chat.clone()));
    Ok(json!({"chat": chat}))
}
