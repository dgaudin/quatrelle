// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Nextcloud's listing of a folder (`PROPFIND` with `Depth: 1`): a `207 Multi-Status`
//! with the folder itself, then each folder and file in it, their addresses encoded and under the
//! path the server is installed under, with the properties a client asks for.

use super::*;
use crate::http::pct;

/// When an entry was last changed unless a test says otherwise ([`Files::changed`]), as WebDAV
/// writes it.
const MODIFIED: &str = "Fri, 11 Dec 2026 09:30:00 GMT";

impl Data {
    /// The folder at `place` (the root when empty) and what it holds; 404 when it isn't a folder.
    pub(super) fn entries(&self, place: &str) -> (u16, Value) {
        if !place.is_empty() && !self.dav.folders.contains(place) {
            return (404, Value::Null);
        }
        let user = self.user_id.as_deref().unwrap_or(LOGIN);
        let root = format!("{}/remote.php/dav/files/{}", self.under, pct(user));
        let within = |path: &str| path.rsplit_once('/').is_some_and(|(parent, _)| parent == place);
        let mut xml = String::from(
            r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:s="http://sabredav.org/ns" xmlns:oc="http://owncloud.org/ns" xmlns:nc="http://nextcloud.org/ns">"#,
        );
        xml.push_str(&self.entry(&root, place, None, 0));
        let folders = self.dav.folders.iter().filter(|p| within(p)).map(|p| (p, None));
        let files = self.dav.files.iter().filter(|(p, _)| within(p)).map(|(p, content)| (p, Some(content)));
        for (n, (path, content)) in folders.chain(files).enumerate() {
            xml.push_str(&self.entry(&root, path, content.map(String::as_str), n + 1));
        }
        xml.push_str("</d:multistatus>");
        (207, Value::String(xml))
    }

    /// The answer to a `PROPFIND` with `Depth: 0`: the folder or file at `place` alone.
    pub(super) fn itself(&self, place: &str) -> String {
        let user = self.user_id.as_deref().unwrap_or(LOGIN);
        let root = format!("{}/remote.php/dav/files/{}", self.under, pct(user));
        let mut xml = String::from(
            r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:s="http://sabredav.org/ns" xmlns:oc="http://owncloud.org/ns" xmlns:nc="http://nextcloud.org/ns">"#,
        );
        xml.push_str(&self.entry(&root, place, self.dav.files.get(place).map(String::as_str), 0));
        xml.push_str("</d:multistatus>");
        xml
    }

    /// One `<d:response>`: a folder when `content` is `None`.
    pub(super) fn entry(&self, root: &str, path: &str, content: Option<&str>, id: usize) -> String {
        let mut href = root.to_string();
        for segment in path.split('/').filter(|s| !s.is_empty()) {
            href.push('/');
            href.push_str(&pct(segment));
        }
        let perms = self.dav.perms.get(path).map_or("RGDNVW", String::as_str);
        let kind = match content {
            None => {
                href.push('/');
                "<d:resourcetype><d:collection/></d:resourcetype><oc:size>0</oc:size>".to_string()
            }
            Some(content) => {
                let name = path.rsplit('/').next().unwrap_or_default();
                format!(
                    "<d:resourcetype/><d:getcontentlength>{}</d:getcontentlength><d:getcontenttype>{}</d:getcontenttype>",
                    self.dav.raw.get(path).map_or(content.len(), Vec::len),
                    quatrelle_mime::mime_from_name(name)
                )
            }
        };
        let changed = self.dav.changed.get(path).map_or_else(|| MODIFIED.to_string(), |at| crate::fake_graph::http_date(*at));
        format!(
            "<d:response><d:href>{href}</d:href><d:propstat><d:prop>{kind}<d:getlastmodified>{changed}</d:getlastmodified>\
             <oc:fileid>{}</oc:fileid><oc:permissions>{perms}</oc:permissions><oc:favorite>{}</oc:favorite></d:prop>\
             <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
            100 + id,
            u8::from(self.dav.starred.contains(path))
        )
    }
}

/// What the fake lets public links be: its `files_sharing` capabilities, and what it refuses
/// (400) as they say. No link at all by default.
#[derive(Clone, Debug, Default)]
pub struct LinkRules {
    /// Public links can be made (else 403).
    pub allowed: bool,
    /// Every link needs a password.
    pub password_enforced: bool,
    /// A password is offered by default.
    pub password_asked: bool,
    /// The days a link lasts by default, at most with `expire_enforced`.
    pub expire_days: Option<u32>,
    /// Every link ends, within `expire_days`.
    pub expire_enforced: bool,
    /// The server ignores `attributes` (an old one): downloads stay allowed.
    pub ignore_attributes: bool,
}

/// A share of the user's files as the fake keeps it (a public link, or another for the probes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Share {
    pub id: u64,
    /// `3` a public link; `0` a share with a user.
    pub kind: u64,
    pub token: String,
    pub path: String,
    /// It is a folder.
    pub folder: bool,
    pub permissions: u64,
    /// `YYYY-MM-DD`.
    pub expiration: Option<String>,
    /// A digest of its password, never the password.
    pub password: Option<u64>,
    /// As sent (a JSON text).
    pub attributes: Option<String>,
    pub note: String,
    pub label: String,
    /// Taken off.
    pub gone: bool,
}

impl Share {
    /// A public link to the file `path`, numbered `id`, with the token the fake draws for it.
    pub fn link(id: u64, path: &str) -> Share {
        Share {
            id,
            kind: 3,
            token: format!("Lk{id:04}Zq7pW"),
            path: path.into(),
            folder: false,
            // Reading, and sharing on: a real server adds sharing to a link it can read when
            // sharing with other servers is allowed (its default).
            permissions: 17,
            expiration: None,
            password: None,
            attributes: None,
            note: String::new(),
            label: String::new(),
            gone: false,
        }
    }

    /// As the share API writes it (`formatShare`'s names): the password redacted, the end with
    /// its time, the id as a text.
    fn json(&self, base: &str) -> Value {
        json!({
            "id": self.id.to_string(),
            "share_type": self.kind,
            "token": self.token,
            "path": self.path,
            "item_type": if self.folder { "folder" } else { "file" },
            "permissions": self.permissions,
            "expiration": self.expiration.as_ref().map(|d| format!("{d} 00:00:00")),
            "password": self.password.map(|_| "redacted"),
            "attributes": self.attributes,
            "note": self.note,
            "label": self.label,
            "url": format!("{base}/s/{}", self.token),
        })
    }
}

/// The path of the shares, and of one (`…/shares/<id>`).
pub(super) const SHARES: &str = "/ocs/v2.php/apps/files_sharing/api/v1/shares";

/// Today, as days since 1970.
fn today() -> i64 {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default();
    i64::try_from(secs / 86_400).unwrap_or_default()
}

/// The day `YYYY-MM-DD` as days since 1970.
fn day_number(day: &str) -> Option<i64> {
    let mut parts = day.splitn(3, '-').map(str::parse::<u32>);
    let (y, m, d) = (parts.next()?.ok()?, parts.next()?.ok()?, parts.next()?.ok()?);
    quatrelle_model::job::cloud::valid_date(day).then(|| quatrelle_model::dates::days_from_civil(i64::from(y), m, d))
}

impl Data {
    /// The `files_sharing` capabilities [`LinkRules`] say.
    pub(super) fn sharing_caps(&self) -> Value {
        let rules = &self.links;
        if !rules.allowed {
            return json!({"api_enabled": true, "public": {"enabled": false}});
        }
        let mut expire = json!({"enabled": rules.expire_days.is_some()});
        if let Some(days) = rules.expire_days {
            expire["days"] = json!(days);
            expire["enforced"] = json!(rules.expire_enforced);
        }
        json!({"api_enabled": true, "public": {
            "enabled": true,
            "password": {"enforced": rules.password_enforced, "askForOptionalPassword": !rules.password_enforced && rules.password_asked},
            "expire_date": expire,
            "multiple_links": true,
        }})
    }

    /// `POST …/shares` with `shareType=3`: a public link to a file or folder of the user's.
    pub(super) fn link_post(&mut self, sent: &[(String, String)]) -> (u16, Value) {
        let get = |name: &str| sent.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
        if !self.links.allowed {
            return ocs(403, json!({"message": "Public link sharing is disabled by the administrator"}));
        }
        let path = get("path").unwrap_or_default();
        let folder = self.dav.folders.contains(&path);
        if !folder && !self.dav.files.contains_key(&path) {
            return ocs(404, json!({"message": "Wrong path, file/folder does not exist"}));
        }
        if self.dav.perms.get(&path).is_some_and(|p| !p.contains('R')) {
            return ocs(404, json!({"message": "Cannot share this file"}));
        }
        let id = 100 + u64::try_from(self.dav.public.len()).unwrap_or_default();
        let mut share = Share { folder, label: get("label").unwrap_or_default(), ..Share::link(id, &path) };
        if let Err(said) = self.link_apply(&mut share, sent, true) {
            return ocs(400, json!({"message": said}));
        }
        let out = share.json(&self.base);
        self.dav.public.push(share);
        ocs(200, out)
    }

    /// A call to `…/shares/<id>`: `GET` (a list of one), `PUT`, `DELETE`.
    pub(super) fn share_call(&mut self, method: &str, id: &str, body: &[u8]) -> (u16, Value) {
        let Some(at) = self.dav.public.iter().position(|s| s.id.to_string() == id && !s.gone) else {
            return ocs(404, json!({"message": "Wrong share ID, share does not exist"}));
        };
        match method {
            "GET" => ocs(200, json!([self.dav.public[at].json(&self.base)])),
            "PUT" => {
                let sent = talk::form_pairs(body);
                let mut share = self.dav.public[at].clone();
                if let Err(said) = self.link_apply(&mut share, &sent, false) {
                    return ocs(400, json!({"message": said}));
                }
                let out = share.json(&self.base);
                self.dav.public[at] = share;
                ocs(200, out)
            }
            "DELETE" => {
                self.dav.public[at].gone = true;
                ocs(200, json!([]))
            }
            _ => ocs(405, json!({})),
        }
    }

    /// The fields `sent` applied to `share` (`new`: a link being made, the defaults the server
    /// sets), refused as [`LinkRules`] say.
    fn link_apply(&self, share: &mut Share, sent: &[(String, String)], new: bool) -> Result<(), String> {
        let get = |name: &str| sent.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
        let rules = &self.links;
        if let Some(p) = get("permissions") {
            share.permissions = p.parse().map_err(|_| "Wrong permissions".to_string())?;
            if share.kind == 3 && share.permissions & 1 != 0 {
                share.permissions |= 16;
            }
        }
        if let Some(label) = get("label") {
            share.label = label.into();
        }
        if let Some(note) = get("note") {
            share.note = note.into();
        }
        match get("password") {
            Some("") => share.password = None,
            Some(p) if p.chars().count() < 8 => return Err("Password needs to be at least 8 characters long".into()),
            Some(p) => share.password = Some(digest(p)),
            None => {}
        }
        if rules.password_enforced && share.password.is_none() {
            return Err("Passwords are enforced for link and mail shares".into());
        }
        match get("expireDate") {
            Some("") => share.expiration = None,
            Some(day) => share.expiration = Some(day_number(day).map(|_| day.to_string()).ok_or("Invalid date")?),
            None if new && rules.expire_enforced => {
                let days = i64::from(rules.expire_days.unwrap_or(7));
                let (y, m, d) = quatrelle_model::dates::civil_from_days(today() + days);
                share.expiration = Some(format!("{y:04}-{m:02}-{d:02}"));
            }
            None => {}
        }
        if rules.expire_enforced {
            let last = today() + i64::from(rules.expire_days.unwrap_or(7));
            match share.expiration.as_deref().and_then(day_number) {
                None => return Err("Expiration date is enforced".into()),
                Some(day) if day > last => {
                    return Err(format!("Cannot set expiration date more than {} days in the future", rules.expire_days.unwrap_or(7)));
                }
                Some(_) => {}
            }
        }
        if let Some(attributes) = get("attributes").filter(|_| !rules.ignore_attributes) {
            share.attributes = Some(attributes.into());
        }
        Ok(())
    }

    /// Whether the link `id` has the password `password`.
    pub fn link_password_is(&self, id: u64, password: &str) -> bool {
        self.dav.public.iter().any(|s| s.id == id && s.password == Some(digest(password)))
    }
}

impl Data {
    /// The capabilities of a room's settings the server has: those Talk 25 has, but for
    /// [`Chat::features_off`], and the sourdine (Talk 26) when [`Chat::mute`] says it is there.
    pub(super) fn chat_settings_features(&self) -> Vec<&'static str> {
        let all = [
            "favorites",
            "notification-levels",
            "notification-calls",
            "archived-conversations-v2",
            "chat-unread",
            "room-description",
            "clear-history",
            "remind-me-later",
            "pinned-messages",
            "private-reply",
            "talk-polls",
            "voice-message-sharing",
            "conversation-creation-all",
            "circles-support",
            "media-caption",
            "silent-send",
            "scheduled-messages",
            "rich-object-list-media",
            "note-to-self",
            "avatar",
            "read-only-rooms",
            "webinary-lobby",
            "message-expiration",
            "mention-permissions",
            "listable-rooms",
            "conversation-creation-password",
            "chat-permission",
            "threads",
        ];
        let mut features: Vec<&'static str> = all.into_iter().filter(|f| !self.chat.features_off.contains(f)).collect();
        if self.chat.mute && !self.chat.features_off.contains(&"mute-conversations") {
            features.push("mute-conversations");
        }
        features
    }
}
