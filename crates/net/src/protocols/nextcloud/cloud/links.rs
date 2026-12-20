// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Public links to the user's files (OCS's share API, `shareType=3`): made, read again, changed and
//! taken off, and what the server lets them be (its `files_sharing` capabilities).
//!
//! What is hostile here: a share's answer. It is read in bounded fields ([`link_of`]): an id that
//! is a number, a token that is a token, a plain path, a file; what can't be read is taken for
//! more open (no end, download allowed, no password, edit when the permissions are missing). After
//! every change the rights the server kept are compared with those asked ([`looser`]): a link more
//! open than asked is taken off. A link is changed or taken off only after it is read again and
//! seen to be the one made (a link, the same token, the same file). A link's password goes only in
//! the request's form: the log names the request and the status alone.

use quatrelle_model::job::cloud::{
    LINK_LOOSER, LinkId, LinkPolicy, LinkRights, MAX_LINK_NOTE, PasswordChange, SharedLink, looser, valid_date, valid_share_token,
};

use super::*;

/// The shares of the user's files.
const SHARES: &str = "apps/files_sharing/api/v1/shares";
/// A request about a link, as the log names it.
const SHARE_LINK: &str = "share link";
/// The share type of a public link.
const LINK_TYPE: u64 = 3;
/// The permissions that open a link to more than reading: change (2), create (4), delete (8).
/// Sharing (16) doesn't: a server adds it to a link it can read when sharing with other servers
/// is allowed, and the file stays read-only to whoever opens the link.
const OPENING: u64 = 2 | 4 | 8;
/// The attribute that forbids downloads, and the one that allows them again.
const NO_DOWNLOAD: &str = r#"[{"scope":"permissions","key":"download","value":false}]"#;
const DOWNLOAD: &str = r#"[{"scope":"permissions","key":"download","value":true}]"#;
/// The longest `attributes` text read.
const MAX_ATTRIBUTES: usize = 64 << 10;
/// The longest label sent, in characters.
const MAX_LABEL: usize = 255;
/// The most days a link lasts read from the server's settings (a hundred years).
const MAX_DAYS: u32 = 36_500;
/// What is said of a link made, whose answer can't be read, taken off; and not taken off.
const UNREADABLE: &str = "Nextcloud's answer about the link can't be read; it was taken off";
const UNREADABLE_OPEN: &str = "Nextcloud's answer about the link can't be read, and it couldn't be taken off: remove it in Nextcloud";
/// What is said of a link more open than asked that couldn't be taken off.
const LEFT_OPEN: &str = "The server didn't keep the limits asked of this link, and it couldn't be taken off: remove it in Nextcloud";
/// What is said of a share that isn't the link Quatrelle made.
const NOT_OURS: &str = "This isn't the link Quatrelle made";

/// What the server lets public links be, from the `data` of its capabilities answer (the whole of
/// what [`Nextcloud::capabilities`] reads: `{"version": …, "capabilities": {"files_sharing": …}}`):
/// `files_sharing.public.enabled`, `password.{enforced, askForOptionalPassword}`,
/// `expire_date.{enabled, days, enforced}`. A server that says nothing, or turned the share API
/// off (`api_enabled: false`), offers no link. A fuzz target.
pub fn link_policy_of(capabilities: &Value) -> LinkPolicy {
    let Some(sharing) = capabilities.pointer("/capabilities/files_sharing") else {
        return LinkPolicy::default();
    };
    let flag = |at: &str| sharing.pointer(at).and_then(Value::as_bool) == Some(true);
    if sharing.get("api_enabled").and_then(Value::as_bool) == Some(false) || !flag("/public/enabled") {
        return LinkPolicy::default();
    }
    let ends = flag("/public/expire_date/enabled");
    let days =
        sharing.pointer("/public/expire_date/days").and_then(number).filter(|n| *n > 0).map(|n| u32::try_from(n).unwrap_or(MAX_DAYS).min(MAX_DAYS));
    LinkPolicy {
        allowed: true,
        password_enforced: flag("/public/password/enforced"),
        password_asked: flag("/public/password/askForOptionalPassword"),
        expire_days: if ends { days } else { None },
        expire_enforced: ends && flag("/public/expire_date/enforced"),
    }
}

/// A public link from a share as the server writes it (the `data` of its answer, or one of a
/// list): `None` unless it is a link (`share_type` 3) to a file, with an id, a token and a plain
/// path. What can't be read is taken for more open: no end, download allowed, no password, edit
/// when the permissions are missing. A fuzz target.
pub fn link_of(data: &Value) -> Option<SharedLink> {
    let id = number(data.get("id")?)?;
    if number(data.get("share_type")?)? != LINK_TYPE {
        return None;
    }
    let token = data.get("token")?.as_str().filter(|t| valid_share_token(t))?;
    let path = plain_path(data.get("path")?.as_str()?)?;
    if data.get("item_type")?.as_str()? != "file" {
        return None;
    }
    let edit = data.get("permissions").and_then(number).is_none_or(|p| p & OPENING != 0);
    // `YYYY-MM-DD 00:00:00`, or the day alone.
    let expires = data.get("expiration").and_then(Value::as_str).and_then(|e| e.get(..10)).filter(|d| valid_date(d)).map(String::from);
    let protected = data.get("password").and_then(Value::as_str).is_some_and(|p| !p.is_empty());
    let no_download = data.get("attributes").is_some_and(download_forbidden);
    let note = data.get("note").and_then(Value::as_str).unwrap_or_default().chars().take(MAX_LINK_NOTE).collect();
    Some(SharedLink { at: LinkId { id, token: token.into(), path }, rights: LinkRights { edit, no_download, expires, note }, protected })
}

/// Whether a share's `attributes` (a JSON text, or the list itself) forbid downloads: each
/// `{"scope":"permissions","key":"download"}` says `false` in `value` (or `enabled`, before
/// Nextcloud 30), and there is one.
fn download_forbidden(attributes: &Value) -> bool {
    let read;
    let list = match attributes {
        Value::String(text) if text.len() <= MAX_ATTRIBUTES => {
            read = serde_json::from_str::<Value>(text).unwrap_or_default();
            &read
        }
        Value::String(_) => return false,
        list => list,
    };
    let mut said = list
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| a.get("scope").and_then(Value::as_str) == Some("permissions") && a.get("key").and_then(Value::as_str) == Some("download"))
        .map(|a| a.get("value").or_else(|| a.get("enabled")).and_then(Value::as_bool))
        .peekable();
    said.peek().is_some() && said.all(|v| v == Some(false))
}

/// A whole number, written as one or as a text of digits.
fn number(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n.as_u64(),
        Value::String(s) if !s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit()) => s.parse().ok(),
        _ => None,
    }
}

/// `path` of plain segments, with one leading `/`.
fn plain_path(path: &str) -> Option<String> {
    webdav::dav_segments(path).ok().map(|s| format!("/{}", s.join("/")))
}

/// The share in an answer's `data`: itself, or the first of a list (`GET …/shares/<id>`).
fn share_of(data: &Value) -> &Value {
    match data {
        Value::Array(list) => list.first().unwrap_or(&Value::Null),
        share => share,
    }
}

/// The fields that say `rights`: all of them for a change (an end or a note taken away is sent
/// empty), what isn't the default for a new link.
fn rights_fields(rights: &LinkRights, change: bool) -> Result<Vec<(&'static str, String)>, NextcloudError> {
    let mut fields = vec![("permissions", if rights.edit { "3" } else { "1" }.to_string())];
    match &rights.expires {
        Some(day) if !valid_date(day) => return Err(NextcloudError::Failed("This end date can't be used".into())),
        Some(day) => fields.push(("expireDate", day.clone())),
        None if change => fields.push(("expireDate", String::new())),
        None => {}
    }
    if rights.note.chars().count() > MAX_LINK_NOTE {
        return Err(NextcloudError::Failed("This note is too long".into()));
    }
    if change || !rights.note.is_empty() {
        fields.push(("note", rights.note.clone()));
    }
    if rights.no_download {
        fields.push(("attributes", NO_DOWNLOAD.into()));
    } else if change {
        fields.push(("attributes", DOWNLOAD.into()));
    }
    Ok(fields)
}

/// The pairs of `fields`, as a request takes them.
fn pairs<'a>(fields: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
    fields.iter().map(|(k, v)| (*k, v.as_str())).collect()
}

fn not_ours() -> NextcloudError {
    NextcloudError::Failed(NOT_OURS.into())
}

/// Whether the server said the share isn't there (404).
fn gone(e: &NextcloudError) -> bool {
    matches!(e, NextcloudError::Refused { status: 404, .. })
}

impl Nextcloud {
    /// A public link made to the file `path`, called `label`, with `rights` and `password`: as the
    /// server kept it. A link the server made more open than asked is taken off
    /// ([`LINK_LOOSER`]). Links forbidden (403) and a file that can't be shared (404) are said;
    /// a rule of the server (400) in its own words.
    pub fn link_create(&self, path: &str, label: &str, rights: &LinkRights, password: Option<&Secret>) -> Result<SharedLink, NextcloudError> {
        let place = format!("/{}", webdav::dav_segments(path)?.join("/"));
        let label: String = label.chars().take(MAX_LABEL).collect();
        let mut fields = vec![("shareType", "3".to_string()), ("path", place.clone()), ("label", label)];
        fields.extend(rights_fields(rights, false)?);
        // The password is lent to the request as it is, in the secret's own wiped buffer: no copy.
        let mut sent = pairs(&fields);
        if let Some(password) = password {
            sent.push(("password", password.0.as_str()));
        }
        // A folder is never shared, not even for a moment: the file is looked at before the link.
        self.dav_check_file(&place)?;
        let answer = self.ocs_named("POST", SHARES, &sent, WITHIN, SHARE_LINK).map_err(|e| match e {
            NextcloudError::Refused { status: 403, .. } => {
                NextcloudError::Refused { status: 403, message: "This server doesn't allow public links".into() }
            }
            NextcloudError::Refused { status: 404, .. } => {
                NextcloudError::Refused { status: 404, message: "This file can't be shared by a link".into() }
            }
            e => e,
        })?;
        let data = ocs_data(&answer.body)?;
        let share = share_of(&data);
        let Some(got) = link_of(share).filter(|got| got.at.path == place) else {
            return Err(self.unreadable(share, &place));
        };
        if looser(rights, password.is_some(), &got) {
            return Err(self.taken_off(&got.at));
        }
        Ok(got)
    }

    /// The link `link` read again: it must be a link to a file, with the same id, token and path.
    pub fn link_check(&self, link: &LinkId) -> Result<SharedLink, NextcloudError> {
        let place = plain_path(&link.path).ok_or_else(not_ours)?;
        let answer = self.ocs_named("GET", &format!("{SHARES}/{}", link.id), &[], WITHIN, SHARE_LINK)?;
        let data = ocs_data(&answer.body)?;
        let got = link_of(share_of(&data)).ok_or_else(not_ours)?;
        if got.at.id != link.id || got.at.token != link.token || got.at.path != place {
            return Err(not_ours());
        }
        Ok(got)
    }

    /// The link `link`, once checked, given `rights` and its password changed: as the server kept
    /// it (read from the answer, or again). A link the server left more open than asked is taken
    /// off ([`LINK_LOOSER`]).
    pub fn link_set(&self, link: &LinkId, rights: &LinkRights, password: &PasswordChange) -> Result<SharedLink, NextcloudError> {
        let before = self.link_check(link)?;
        let fields = rights_fields(rights, true)?;
        let mut sent = pairs(&fields);
        let protected = match password {
            PasswordChange::Keep => before.protected,
            PasswordChange::Remove => {
                sent.push(("password", ""));
                false
            }
            PasswordChange::Set(secret) => {
                sent.push(("password", secret.0.as_str()));
                true
            }
        };
        let answer = self.ocs_named("PUT", &format!("{SHARES}/{}", link.id), &sent, WITHIN, SHARE_LINK)?;
        let read = ocs_data(&answer.body).ok().and_then(|data| link_of(share_of(&data)));
        let got = match read {
            Some(got) => got,
            None => self.link_check(link)?,
        };
        if got.at != before.at {
            return Err(not_ours());
        }
        if looser(rights, protected, &got) {
            return Err(self.taken_off(&got.at));
        }
        Ok(got)
    }

    /// The link `link` taken off, once checked; one that is gone already is as good.
    pub fn link_delete(&self, link: &LinkId) -> Result<(), NextcloudError> {
        match self.link_check(link) {
            Err(e) if gone(&e) => return Ok(()),
            r => r?,
        };
        match self.ocs_named("DELETE", &format!("{SHARES}/{}", link.id), &[], WITHIN, SHARE_LINK) {
            Ok(_) => Ok(()),
            Err(e) if gone(&e) => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// A link more open than asked, taken off: why it is gone ([`LINK_LOOSER`]), or that it
    /// couldn't be ([`NextcloudError::LinkLeftOpen`], to be taken off again).
    fn taken_off(&self, link: &LinkId) -> NextcloudError {
        match self.link_delete(link) {
            Ok(()) => NextcloudError::Failed(LINK_LOOSER.into()),
            Err(_) => NextcloudError::LinkLeftOpen { link: link.clone(), message: LEFT_OPEN.into() },
        }
    }

    /// What a link made whose answer can't be read comes to: taken off by its id (the answer to
    /// this very request), and said so; or, when that fails, left open and said so, with the link
    /// when its token can be read (it is kept to be taken off again).
    fn unreadable(&self, share: &Value, place: &str) -> NextcloudError {
        let Some(id) = share.get("id").and_then(number) else {
            return NextcloudError::Failed(UNREADABLE_OPEN.into());
        };
        match self.ocs_named("DELETE", &format!("{SHARES}/{id}"), &[], WITHIN, SHARE_LINK) {
            Ok(_) => return NextcloudError::Failed(UNREADABLE.into()),
            Err(e) if gone(&e) => return NextcloudError::Failed(UNREADABLE.into()),
            Err(_) => {}
        }
        match share.get("token").and_then(Value::as_str).filter(|t| valid_share_token(t)) {
            Some(token) => {
                NextcloudError::LinkLeftOpen { link: LinkId { id, token: token.into(), path: place.into() }, message: UNREADABLE_OPEN.into() }
            }
            None => NextcloudError::Failed(UNREADABLE_OPEN.into()),
        }
    }
}
