// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A folder of the user's files listed (`PROPFIND`, `Depth: 1`), and the answer read: an entry is
//! kept when its address, decoded, is a plain path under the user's files and right in the folder
//! listed; at most [`MAX_ENTRIES`], folders first.

use std::collections::BTreeSet;

use quatrelle_model::mailto::percent_decode_bytes;

use super::*;
use crate::dav::multistatus;

/// The longest answer to a listing read: 8 MiB.
pub(super) const MAX_LISTING: usize = 8 << 20;
/// The longest type of a file kept, in bytes.
const MAX_MIME: usize = 255;

/// The properties asked of each entry.
pub(super) const PROPERTIES: &str = "<d:prop><d:resourcetype/><d:getcontentlength/><oc:size/><d:getlastmodified/><d:getcontenttype/>\
                                     <oc:fileid/><oc:permissions/><oc:favorite/></d:prop>";

/// The query of a folder's entries, or of a file.
fn propfind() -> Vec<u8> {
    format!(r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns">{PROPERTIES}</d:propfind>"#)
        .into_bytes()
}

impl Nextcloud {
    /// What the folder `path` of the user's files holds (`/` the root), at most [`MAX_ENTRIES`].
    pub fn dav_list(&self, path: &str) -> Result<Listing, NextcloudError> {
        let folder = folder_of(path);
        let url = if folder == "/" { format!("{}/", self.dav_root()?) } else { format!("{}/", self.dav_url(&folder)?) };
        let root_path = self.dav_root_path()?;
        let mut req = self.dav_request("PROPFIND", &url, MAX_LISTING)?.header("Depth", "1").header("Content-Type", "application/xml; charset=utf-8");
        req.body = propfind().into();
        let r = self.send(&req, "webdav list")?;
        match r.status {
            200 | 207 => Ok(listing_of(&String::from_utf8_lossy(&r.body), &root_path, &folder)),
            _ => Err(webdav::dav_error(&r)),
        }
    }

    /// The path of the user's files as the server's addresses carry it, after the base's own.
    pub(super) fn dav_root_path(&self) -> Result<String, NextcloudError> {
        Url::parse(&self.dav_root()?)
            .ok()
            .and_then(|u| decoded(&u.path))
            .ok_or_else(|| NextcloudError::Failed("This server's address can't be used".into()))
    }
}

impl Nextcloud {
    /// Whether `path` is a file, before a link is made to it (`PROPFIND` of itself alone): a
    /// folder, or an answer that says nothing of it, is refused; a file that isn't there is 404.
    pub(super) fn dav_check_file(&self, path: &str) -> Result<(), NextcloudError> {
        let mut req = self
            .dav_request("PROPFIND", &self.dav_url(path)?, MAX_LISTING)?
            .header("Depth", "0")
            .header("Content-Type", "application/xml; charset=utf-8");
        req.body = propfind().into();
        let r = self.send(&req, "webdav look")?;
        match r.status {
            200 | 207 => {}
            404 => return Err(NextcloudError::Refused { status: 404, message: "This file can't be shared by a link".into() }),
            _ => return Err(webdav::dav_error(&r)),
        }
        let items = multistatus(&String::from_utf8_lossy(&r.body));
        let is_file = !items.is_empty() && items.iter().all(|i| !i.kinds.iter().any(|k| k == "collection"));
        if is_file { Ok(()) } else { Err(NextcloudError::Failed("Only files can be shared by a link, not folders".into())) }
    }
}

/// The entries of the folder `folder` from a PROPFIND answer; `root` is the path of the user's
/// files on the server (`/remote.php/dav/files/<user>`, after the base's own path, if any).
///
/// The answer is hostile: an entry whose address isn't under `root`, isn't a plain path
/// ([`webdav::dav_segments`]) or isn't right in `folder` is left out, as is the folder itself and
/// an entry seen already. A name loses its control and direction characters. Folders come first,
/// then files, each by name whatever the case; past [`MAX_ENTRIES`], [`Listing::more`] says so.
/// A fuzz target.
pub fn listing_of(xml: &str, root: &str, folder: &str) -> Listing {
    let folder = folder_of(folder);
    let mut seen = BTreeSet::new();
    let mut entries: Vec<CloudEntry> = multistatus(xml)
        .into_iter()
        .filter_map(|item| {
            let path = path_of(&item.href, root)?;
            let parent = path.rsplit_once('/').map(|(p, _)| if p.is_empty() { "/" } else { p })?;
            if parent != folder || !seen.insert(path.clone()) {
                return None;
            }
            Some(entry(path, &item))
        })
        .filter(|e| !e.name.is_empty())
        .collect();
    entries.sort_by_cached_key(|e| (!e.folder, e.name.to_lowercase(), e.name.clone()));
    let more = entries.len() > MAX_ENTRIES;
    entries.truncate(MAX_ENTRIES);
    Listing { path: folder, entries, more }
}

/// `path` as a folder of the user's files: `/` for the root, else `/a/b`.
fn folder_of(path: &str) -> String {
    let inner = path.trim_matches('/');
    format!("/{inner}")
}

/// `%XX` undone, when what comes out is UTF-8.
fn decoded(s: &str) -> Option<String> {
    String::from_utf8(percent_decode_bytes(s)).ok()
}

/// The path from the user's root of the resource at `href` (an absolute path, or a full address
/// whose path is taken), when it is under `root` and made of plain segments: `/a/b`.
pub(super) fn path_of(href: &str, root: &str) -> Option<String> {
    let href = match href.split_once("://") {
        Some((_, rest)) => rest.find('/').and_then(|at| rest.get(at..))?,
        None => href,
    };
    let href = href.split(['?', '#']).next().unwrap_or_default();
    let full = decoded(href)?;
    let rest = full.strip_prefix(root)?;
    if !rest.starts_with('/') {
        return None;
    }
    let rest = rest.trim_end_matches('/');
    let segments = webdav::dav_segments(rest).ok()?;
    Some(format!("/{}", segments.join("/")))
}

/// The entry at `path` from what the server said of it.
pub(super) fn entry(path: String, item: &crate::dav::Item) -> CloudEntry {
    let prop = |name: &str| item.props.get(name).map(|v| v.trim());
    let folder = item.kinds.iter().any(|k| k == "collection");
    let size = prop(if folder { "size" } else { "getcontentlength" }).and_then(|v| v.parse::<u64>().ok());
    let modified =
        prop("getlastmodified").and_then(mail_parser::DateTime::parse_rfc822).filter(mail_parser::DateTime::is_valid).map(|d| d.to_timestamp());
    let perms = prop("permissions").unwrap_or_default();
    let mime = prop("getcontenttype").filter(|m| !folder && !m.is_empty() && m.len() <= MAX_MIME && !m.chars().any(char::is_control));
    let name = path.rsplit('/').next().unwrap_or_default().chars().filter(|c| shown(*c)).collect();
    CloudEntry {
        name,
        folder,
        size,
        modified,
        file_id: prop("fileid").and_then(|v| v.parse::<u64>().ok()),
        shareable: perms.contains('R'),
        writable: perms.contains('W'),
        mime: mime.map(str::to_string),
        favorite: prop("favorite") == Some("1"),
        path,
    }
}

/// Whether a name keeps `c`: not a control character, nor one that turns the text's direction
/// (a name could show `fdp.exe` for `exe.pdf`).
fn shown(c: char) -> bool {
    !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}
